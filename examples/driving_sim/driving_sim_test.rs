use driving_sim_ui::DrivingSimulator;
use xrack_layout::{LayoutNode, Point};
use xrack_renderer_wgpu::{
    RenderDevice, Renderer,
    preview::{PointerContact, PreviewScene},
};
use xrack_runtime::{
    ItemKind, Node, Point3D, PointerButton, PointerEvent, Value, scene3d::SceneModel,
};

fn item<'a>(
    node: &'a Node,
    layout: &'a LayoutNode,
    id: &str,
) -> Option<(&'a Node, &'a LayoutNode)> {
    if node.element_id() == Some(id) {
        return Some((node, layout));
    }
    layout
        .children_in_paint_order(node)
        .find_map(|(_, node, layout)| item(node, layout, id))
}

fn click(scenes: &mut [PreviewScene; 2], id: &str) -> Result<(), String> {
    for scene in scenes {
        let (root, layout, _) = scene.inspect_frame().ok_or("missing cockpit frame")?;
        let (_, layout) = item(root, layout, id).ok_or_else(|| format!("missing control {id}"))?;
        let rect = layout.bounds;
        scene.click(Point {
            x: rect.x + rect.width * 0.5,
            y: rect.y + rect.height * 0.5,
        });
    }
    Ok(())
}

fn key(scenes: &mut [PreviewScene; 2], renderers: &mut [Renderer; 2], name: &str) -> [bool; 2] {
    let event = xrack_runtime::KeyEvent {
        key: name.into(),
        modifiers: xrack_runtime::KeyModifiers {
            control: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut handled = [false; 2];
    for ((scene, renderer), result) in scenes.iter_mut().zip(renderers).zip(&mut handled) {
        *result = scene.keyboard(renderer, &event, true);
        scene.keyboard(renderer, &event, false);
    }
    handled
}

fn check_text(scenes: &[PreviewScene; 2], id: &str, expected: &str) -> Result<(), String> {
    for scene in scenes {
        let (root, layout, _) = scene.inspect_frame().ok_or("missing cockpit frame")?;
        let (node, _) = item(root, layout, id).ok_or_else(|| format!("missing text {id}"))?;
        assert_eq!(node.text("text"), Some(expected));
    }
    Ok(())
}

fn viewport_scene(scene: &PreviewScene) -> Result<(&SceneModel, &LayoutNode), String> {
    let (root, layout, _) = scene.inspect_frame().ok_or("missing cockpit frame")?;
    let (viewport, layout) = item(root, layout, "viewport").ok_or("missing viewport")?;
    let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = viewport.properties.get("model")
    else {
        return Err("missing prepared driving scene".into());
    };
    Ok((model, layout))
}

fn vehicle_point(scene: &PreviewScene, id: &str, camera: &str) -> Result<Point, String> {
    let (model, layout) = viewport_scene(scene)?;
    let rect = layout.bounds;
    let camera = model
        .camera(camera, [f64::from(rect.width), f64::from(rect.height)])
        .ok_or("missing test camera")?;
    let world = model
        .map_position(id, "", Point3D::new(0.0, 1.4, 0.0))
        .ok_or_else(|| format!("missing vehicle {id}"))?;
    let anchor = camera.project(world);
    assert!(anchor.inside);
    Ok(Point {
        x: rect.x + anchor.point.x.0 as f32,
        y: rect.y + anchor.point.y.0 as f32,
    })
}

#[test]
fn dense_vehicle_clipping_switches_pipelines_without_stale_pixels()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::Vector3D;

    let mut app = DrivingSimulator::new();
    app.invoke_set_scenario(1);
    app.invoke_set_density(192);
    let cockpit = app.render();
    let mut viewport = replay_scene::scene_viewport(&cockpit, "viewport")
        .ok_or("missing vehicle viewport")?
        .clone();
    replay_scene::configure_common_lighting(&mut viewport);
    for property in ["x", "y", "background", "clip"] {
        viewport.remove_input(property);
    }
    viewport.write_input("cache-rendering", false);
    let mut window = Node::new(ItemKind::Window, None);
    window.push_child(viewport);

    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderer = Renderer::with_device(device)?;
    let mut render = |normal: Option<f64>| -> Result<Vec<u8>, String> {
        let target_node = &mut window.children_mut()[0];
        if let Some(x) = normal {
            target_node.write_input("section-normal", Vector3D::new(x, 0., 0.));
        } else {
            target_node.remove_input("section-normal");
        }
        Ok(renderer
            .snapshot(&window, 1174, 550, 1., &Default::default())?
            .rgba)
    };

    // Reuse the camera, geometry and renderer. A cached unsectioned pipeline
    // would draw both lanes even when the plane should remove half the scene.
    let full = render(None)?;
    let east = render(Some(1.))?;
    let west = render(Some(-1.))?;
    let restored = render(None)?;
    assert!(
        full == restored,
        "removing the plane must restore every pixel"
    );
    let mut changed = [0; 2];
    for (i, pixel) in full.chunks_exact(4).enumerate() {
        let range = 4 * i..4 * i + 4;
        let a = &east[range.clone()];
        let b = &west[range];
        if a != b {
            assert!(pixel == a || pixel == b, "unexpected clipped pixel {i}");
            changed[usize::from(pixel == a)] += 1;
        }
    }
    assert!(
        changed.into_iter().all(|n| n > 1000),
        "missing half: {changed:?}"
    );
    Ok(())
}

#[test]
fn driving_simulator_matches_aot_and_interpreter() -> Result<(), Box<dyn std::error::Error>> {
    const SOURCE: &str = "examples/driving_sim/driving_sim.xr";
    let prepared = xrack_compiler::prepare_preview(
        include_str!("driving_sim.xr"),
        SOURCE,
        Default::default(),
    )?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        SOURCE,
        None,
    )?;
    let instance = program.create("DrivingSimulator")?;
    let compiled = DrivingSimulator::new();
    let weak = compiled.as_weak();
    let mut scenes = [
        PreviewScene::new(Box::new(compiled)),
        PreviewScene::new(Box::new(instance.clone())),
    ];
    let mut app = weak
        .upgrade()
        .ok_or("driving simulator instance was dropped")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderers = [
        Renderer::with_device(device.clone())?,
        Renderer::with_device(device)?,
    ];

    let draw = |[aot, dynamic]: &mut [PreviewScene; 2],
                [aot_gpu, dynamic_gpu]: &mut [Renderer; 2]|
     -> Result<Vec<u8>, String> {
        let image = aot.render(aot_gpu)?.to_vec();
        assert_eq!(image, dynamic.render(dynamic_gpu)?);
        Ok(image)
    };
    draw(&mut scenes, &mut renderers)?;
    let uploads = renderers[0].scene_mesh_uploads();
    let stats = renderers[0].scene_draw_stats();
    assert!(stats.color_draws > 0);
    assert!(uploads > 0);
    // Retained control strips enter the cache after the first idle frame.
    let chase = draw(&mut scenes, &mut renderers)?;
    assert_eq!(draw(&mut scenes, &mut renderers)?, chase);
    assert_eq!(key(&mut scenes, &mut renderers, "k"), [false; 2]);
    assert!(!app.get_running());
    assert_eq!(
        renderers[0].scene_draw_stats().viewport_renders,
        stats.viewport_renders
    );

    app.set_reported_speed(103);
    instance.set("reported-speed", Value::Int(103))?;
    assert_eq!(app.get_speed(), 103);
    assert_eq!(instance.get("speed"), Ok(Value::Int(103)));
    assert_ne!(draw(&mut scenes, &mut renderers)?, chase);
    assert_eq!(
        renderers[0].scene_draw_stats().viewport_renders,
        stats.viewport_renders
    );
    app.set_reported_speed(-1);
    instance.set("reported-speed", Value::Int(-1))?;
    // Compare the restored instrument once its idle raster is admitted.
    draw(&mut scenes, &mut renderers)?;
    assert_eq!(draw(&mut scenes, &mut renderers)?, chase);

    check_text(&scenes, "target-range", "Ahead 17 m")?;
    click(&mut scenes, "display-button")?;
    assert!(draw(&mut scenes, &mut renderers)? != chase);
    let dusk = renderers[0].scene_draw_stats();
    assert_eq!(dusk.color_draws, stats.color_draws);
    assert_eq!(
        dusk.display_input_cache_hits,
        stats.display_input_cache_hits + 1
    );
    assert_eq!(dusk.hdr_resolves, stats.hdr_resolves + 1);
    click(&mut scenes, "display-button")?;
    draw(&mut scenes, &mut renderers)?;
    for scene in &scenes {
        let (root, layout, _) = scene.inspect_frame().ok_or("missing cockpit frame")?;
        let (viewport, _) = item(root, layout, "viewport").ok_or("missing viewport")?;
        assert_eq!(viewport.float("scene-exposure"), Some(1.0));
    }
    assert_eq!(
        renderers[0].scene_draw_stats().viewport_renders,
        stats.viewport_renders
    );

    click(&mut scenes, "top-tab")?;
    let top = draw(&mut scenes, &mut renderers)?;
    assert_eq!(app.get_camera_name(), "top");
    assert_eq!(instance.get("camera-name"), Ok(Value::String("top".into())));
    assert_ne!(top, chase);

    let contact = PointerContact {
        id: 1,
        primary: true,
        event: PointerEvent {
            button: PointerButton::Primary,
            ..Default::default()
        },
    };
    let target = vehicle_point(&scenes[0], "right", "top")?;
    for scene in &mut scenes {
        scene.press_contact(contact, target, false);
        scene.finish_contact(contact, target, true, false);
    }
    draw(&mut scenes, &mut renderers)?;
    assert_eq!(app.get_selected(), "right");
    assert_eq!(instance.get("selected"), Ok(Value::String("right".into())));

    click(&mut scenes, "free-tab")?;
    let free = draw(&mut scenes, &mut renderers)?;
    assert_eq!(app.get_camera_name(), "free");
    assert_ne!(free, top);
    let start = Point { x: 427.0, y: 411.0 };
    let end = Point { x: 550.0, y: 429.0 };
    for scene in &mut scenes {
        scene.press_contact(contact, start, false);
        scene.move_contact(contact, end);
        scene.finish_contact(contact, end, false, false);
    }
    assert_ne!(free, draw(&mut scenes, &mut renderers)?);
    assert_ne!(app.get_orbit_azimuth(), -0.36);
    assert_eq!(app.get_selected(), "right");
    assert_eq!(renderers[0].scene_mesh_uploads(), uploads);
    for scene in &mut scenes {
        scene.wheel(start, Point { x: 0.0, y: 120.0 }, false);
    }
    draw(&mut scenes, &mut renderers)?;
    assert_ne!(app.get_orbit_distance(), 28.0);
    click(&mut scenes, "camera-reset")?;
    draw(&mut scenes, &mut renderers)?;
    assert_eq!(app.get_orbit_azimuth(), -0.36);
    assert_eq!(app.get_orbit_distance(), 28.0);

    click(&mut scenes, "reset-button")?;
    draw(&mut scenes, &mut renderers)?;
    click(&mut scenes, "lane-button")?;
    draw(&mut scenes, &mut renderers)?;
    check_text(&scenes, "lane-status", "Lane change requested")?;
    assert_eq!(app.get_lane_state(), "requested");
    assert_eq!(
        instance.get("lane-state"),
        Ok(Value::from("requested".to_owned()))
    );
    app.invoke_advance();
    instance.invoke("advance", &[])?;
    let lane_change = draw(&mut scenes, &mut renderers)?;
    assert!(app.get_running());
    assert!(app.get_changing_lane());
    assert_eq!(app.get_target_lane(), -1);
    assert_ne!(lane_change, chase);

    for _ in 1..80 {
        app.invoke_advance();
        instance.invoke("advance", &[])?;
    }
    let moved = draw(&mut scenes, &mut renderers)?;
    assert_eq!(app.get_ego_x(), -3.56);
    assert!(!app.get_changing_lane());
    check_text(&scenes, "lane-status", "Lane changed")?;
    assert_eq!(app.get_remaining(), 1160);
    assert_ne!(moved, lane_change);
    assert_eq!(renderers[0].scene_mesh_uploads(), uploads);

    click(&mut scenes, "play-button")?;
    draw(&mut scenes, &mut renderers)?;
    assert!(!app.get_running());
    assert_eq!(app.get_assist_state(), "active");
    assert_eq!(
        instance.get("assist-state"),
        Ok(Value::from("active".to_owned()))
    );
    app.invoke_advance();
    instance.invoke("advance", &[])?;
    assert_eq!(app.get_ticks(), 80);

    click(&mut scenes, "manual-mode")?;
    assert_ne!(moved, draw(&mut scenes, &mut renderers)?);
    assert_eq!(app.get_mode(), 0);
    click(&mut scenes, "lane-button")?;
    draw(&mut scenes, &mut renderers)?;
    assert_eq!(app.get_target_lane(), -1);
    click(&mut scenes, "reset-button")?;
    draw(&mut scenes, &mut renderers)?;
    assert_eq!(app.get_ticks(), 0);
    assert_eq!(app.get_camera_name(), "chase");
    assert_eq!(app.get_selected(), "lead");

    click(&mut scenes, "top-tab")?;
    draw(&mut scenes, &mut renderers)?;
    click(&mut scenes, "play-button")?;
    let assert_traffic = |app: &DrivingSimulator, scenes: &[PreviewScene; 2], present: bool| {
        let count = if present { 4 } else { 3 };
        assert_eq!(app.get_tracked_vehicle_count(), count);
        assert_eq!(instance.get("tracked-vehicle-count"), Ok(Value::Int(count)));
        for scene in scenes {
            let (model, _) = viewport_scene(scene)?;
            assert_eq!(
                model.objects().iter().any(|object| object.id == "passing"),
                present
            );
        }
        Ok::<(), String>(())
    };

    for _ in 0..39 {
        app.invoke_advance();
        instance.invoke("advance", &[])?;
    }
    draw(&mut scenes, &mut renderers)?;
    assert_traffic(&app, &scenes, false)?;

    app.invoke_advance();
    instance.invoke("advance", &[])?;
    draw(&mut scenes, &mut renderers)?;
    assert_traffic(&app, &scenes, true)?;
    let entry = vehicle_point(&scenes[0], "passing", "top")?;
    for scene in &mut scenes {
        scene.press_contact(contact, entry, false);
        scene.finish_contact(contact, entry, true, false);
    }
    draw(&mut scenes, &mut renderers)?;
    assert_eq!(app.get_selected(), "passing");
    assert_eq!(
        instance.get("selected"),
        Ok(Value::String("passing".into()))
    );

    check_text(&scenes, "target-range", "Behind 2 m")?;

    for _ in 40..111 {
        app.invoke_advance();
        instance.invoke("advance", &[])?;
    }
    draw(&mut scenes, &mut renderers)?;
    assert_traffic(&app, &scenes, true)?;
    check_text(&scenes, "target-range", "Ahead 16 m")?;
    let exit = vehicle_point(&scenes[0], "passing", "top")?;
    assert_ne!(exit, entry);

    app.invoke_advance();
    instance.invoke("advance", &[])?;
    draw(&mut scenes, &mut renderers)?;
    assert_traffic(&app, &scenes, false)?;
    assert_eq!(app.get_selected(), "");
    assert_eq!(instance.get("selected"), Ok(Value::String("".into())));
    for scene in &mut scenes {
        scene.press_contact(contact, exit, false);
        scene.finish_contact(contact, exit, true, false);
    }
    assert_ne!(app.get_selected(), "passing");
    assert_ne!(
        instance.get("selected"),
        Ok(Value::String("passing".into()))
    );

    for _ in 112..200 {
        app.invoke_advance();
        instance.invoke("advance", &[])?;
    }
    draw(&mut scenes, &mut renderers)?;
    assert_traffic(&app, &scenes, true)?;
    assert_eq!(renderers[0].scene_mesh_uploads(), uploads);

    click(&mut scenes, "reset-button")?;
    draw(&mut scenes, &mut renderers)?;
    assert_traffic(&app, &scenes, false)?;
    assert_eq!(app.get_ticks(), 0);
    assert_eq!(app.get_selected(), "lead");
    assert_eq!(instance.get("selected"), Ok(Value::String("lead".into())));

    // A close car delays a requested lane change until the simulated gap opens.
    click(&mut scenes, "play-button")?;
    for _ in 0..40 {
        app.invoke_advance();
        instance.invoke("advance", &[])?;
    }
    draw(&mut scenes, &mut renderers)?;
    click(&mut scenes, "lane-button")?;
    draw(&mut scenes, &mut renderers)?;
    check_text(&scenes, "lane-status", "Waiting for left vehicle")?;
    assert_eq!(app.get_target_lane(), 0);
    assert_eq!(instance.get("target-lane"), Ok(Value::Int(0)));

    click(&mut scenes, "lane-button")?;
    draw(&mut scenes, &mut renderers)?;
    check_text(&scenes, "lane-status", "Stay in lane")?;
    click(&mut scenes, "lane-button")?;
    draw(&mut scenes, &mut renderers)?;
    click(&mut scenes, "lane-mode")?;
    draw(&mut scenes, &mut renderers)?;
    check_text(&scenes, "lane-status", "Stay in lane")?;

    click(&mut scenes, "pilot-mode")?;
    draw(&mut scenes, &mut renderers)?;
    click(&mut scenes, "lane-button")?;
    for _ in 40..83 {
        app.invoke_advance();
        instance.invoke("advance", &[])?;
    }
    draw(&mut scenes, &mut renderers)?;
    check_text(&scenes, "lane-status", "Waiting for left vehicle")?;
    assert_eq!(app.get_target_lane(), 0);
    app.invoke_advance();
    instance.invoke("advance", &[])?;
    draw(&mut scenes, &mut renderers)?;
    check_text(&scenes, "lane-status", "Lane change")?;
    assert_eq!(app.get_target_lane(), -1);
    assert_eq!(instance.get("target-lane"), Ok(Value::Int(-1)));

    let step = |app: &mut DrivingSimulator, ticks: usize| -> Result<(), String> {
        for _ in 0..ticks {
            app.invoke_advance();
            instance
                .invoke("advance", &[])
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    };
    step(&mut app, 6)?;
    draw(&mut scenes, &mut renderers)?;
    let lane_position = app.get_ego_x();
    assert!((-3.56..0.0).contains(&lane_position));
    click(&mut scenes, "markings-button")?;
    draw(&mut scenes, &mut renderers)?;
    check_text(&scenes, "assist-status", "Take over · Lane markings lost")?;
    check_text(
        &scenes,
        "lane-status",
        "Lane change canceled · Lane markings lost",
    )?;
    assert_eq!(
        instance.get("assist-state"),
        Ok(Value::from("takeover".to_owned()))
    );
    step(&mut app, 10)?;
    draw(&mut scenes, &mut renderers)?;
    assert_eq!(app.get_ego_x(), lane_position);
    assert_eq!(instance.get("ego-x"), Ok(Value::Float(lane_position)));
    click(&mut scenes, "markings-button")?;
    draw(&mut scenes, &mut renderers)?;
    assert_eq!(app.get_assist_state(), "takeover");
    click(&mut scenes, "lane-button")?;
    draw(&mut scenes, &mut renderers)?;
    check_text(&scenes, "assist-status", "Manual drive")?;
    assert_eq!(app.get_mode(), 0);

    click(&mut scenes, "city-tab")?;
    let city = draw(&mut scenes, &mut renderers)?;
    assert_eq!(app.get_scenario(), 1);
    assert_eq!(app.get_camera_name(), "city-chase");
    check_text(&scenes, "city-signal", "Red light · Wait")?;
    check_text(
        &scenes,
        "city-replay-chapter",
        "Event replay · Approaching junction",
    )?;
    check_text(&scenes, "city-replay-frame", "0.00 s / 8.95 s")?;
    check_text(&scenes, "city-playback-rate", "Rate 1×")?;
    for scene in &scenes {
        let (root, layout, _) = scene.inspect_frame().ok_or("missing review frame")?;
        for (id, description) in [
            ("left-lane-glyph", "Turn left"),
            ("straight-lane-glyph", "Suggested lane, Straight"),
            ("right-lane-glyph", "Turn right"),
        ] {
            let (glyph, layout) = item(root, layout, id).ok_or("missing lane direction glyph")?;
            assert_eq!(glyph.kind, ItemKind::Path);
            assert_eq!(glyph.text("accessible-name"), Some(description));
            assert!(glyph.text("commands").is_some_and(|path| !path.is_empty()));
            assert_eq!([layout.bounds.width, layout.bounds.height], [24.0, 24.0]);
        }
    }
    assert_eq!(key(&mut scenes, &mut renderers, "j"), [false; 2]);
    assert_eq!(key(&mut scenes, &mut renderers, "l"), [true; 2]);
    assert_eq!(app.get_ticks(), 24);
    assert_eq!(instance.get("ticks"), Ok(Value::Int(24)));
    draw(&mut scenes, &mut renderers)?;
    assert_eq!(key(&mut scenes, &mut renderers, "j"), [true; 2]);
    assert_eq!(app.get_ticks(), 0);
    assert_eq!(instance.get("ticks"), Ok(Value::Int(0)));
    draw(&mut scenes, &mut renderers)?;
    for expected in [true, false] {
        assert_eq!(key(&mut scenes, &mut renderers, "k"), [true; 2]);
        assert_eq!(app.get_running(), expected);
        assert_eq!(instance.get("running"), Ok(Value::Bool(expected)));
    }
    for (label, delay) in [("Rate 0.5×", 100), ("Rate 2×", 25), ("Rate 1×", 50)] {
        click(&mut scenes, "city-playback-rate")?;
        draw(&mut scenes, &mut renderers)?;
        check_text(&scenes, "city-playback-rate", label)?;
        assert!(!app.get_running());
        assert_eq!(app.get_ticks(), 0);

        app.set_running(true);
        instance.set("running", Value::Bool(true))?;
        draw(&mut scenes, &mut renderers)?;
        for scene in &scenes {
            let (root, _, _) = scene.inspect_frame().ok_or("missing city frame")?;
            let now = std::time::Instant::now();
            let mut queue = xrack_runtime::TimerQueue::default();
            queue.sync(now, &root.timers());
            assert_eq!(
                queue.deadline(),
                Some(now + std::time::Duration::from_millis(delay))
            );
        }
        app.set_running(false);
        instance.set("running", Value::Bool(false))?;
        draw(&mut scenes, &mut renderers)?;
    }
    for scene in &scenes {
        let (root, layout, _) = scene.inspect_frame().ok_or("missing city frame")?;
        assert!(
            !item(root, layout, "city-previous-event")
                .ok_or("missing previous event button")?
                .1
                .enabled
        );
    }
    let city_position = |scene: &PreviewScene, id: &str| -> Result<Point3D, String> {
        let (model, _) = viewport_scene(scene)?;
        model
            .map_position(id, "", Point3D::default())
            .ok_or_else(|| format!("missing actor {id}"))
    };
    // Hosts can seek by setting the clock directly, including a frame that
    // was never prepared by a playback callback.
    app.set_ticks(17);
    instance.set("ticks", Value::Int(17))?;
    draw(&mut scenes, &mut renderers)?;
    let east = city_position(&scenes[0], "city-east-1")?;
    assert!((east.x - (-29.0 + 17.0 * 0.77)).abs() < 0.001);
    assert_eq!(city_position(&scenes[1], "city-east-1")?, east);

    app.invoke_seek_city(17);
    instance.invoke("seek-city", &[Value::Int(17)])?;
    let cached_frame = draw(&mut scenes, &mut renderers)?;
    app.set_ticks(18);
    instance.set("ticks", Value::Int(18))?;
    draw(&mut scenes, &mut renderers)?;
    app.invoke_seek_city(17);
    instance.invoke("seek-city", &[Value::Int(17)])?;
    assert_eq!(draw(&mut scenes, &mut renderers)?, cached_frame);

    // A frame cached with the old orbit camera must use the new pose after
    // an edit even though its traffic tick still matches.
    let free_eye = |scene: &PreviewScene| -> Result<[f32; 3], String> {
        viewport_scene(scene)?
            .0
            .camera("free", [1174.0, 550.0])
            .map(|camera| camera.eye_position())
            .ok_or_else(|| "missing free camera".into())
    };
    let old_eye = free_eye(&scenes[0])?;
    app.set_orbit_azimuth(-0.06);
    instance.set("orbit-azimuth", Value::Float(-0.06))?;
    draw(&mut scenes, &mut renderers)?;
    let moved_eye = free_eye(&scenes[0])?;
    assert_ne!(moved_eye, old_eye);
    assert_eq!(free_eye(&scenes[1])?, moved_eye);
    assert_eq!(city_position(&scenes[0], "city-east-1")?, east);
    app.set_orbit_azimuth(-0.36);
    instance.set("orbit-azimuth", Value::Float(-0.36))?;
    app.invoke_seek_city(0);
    instance.invoke("seek-city", &[Value::Int(0)])?;
    draw(&mut scenes, &mut renderers)?;
    assert_eq!(free_eye(&scenes[0])?, old_eye);
    assert_eq!(free_eye(&scenes[1])?, old_eye);

    let pedestrian = city_position(&scenes[0], "city-person")?;
    let cyclist = city_position(&scenes[0], "city-cyclist")?;
    let count = viewport_scene(&scenes[0])?.0.objects().len();
    assert!(count >= 35, "intersection has only {count} objects");
    click(&mut scenes, "play-button")?;
    step(&mut app, 65)?;
    assert!(draw(&mut scenes, &mut renderers)? != city);
    check_text(&scenes, "city-signal", "Red light · Wait")?;
    let stopped = city_position(&scenes[0], "city-ego")?;
    assert!((stopped.z + 0.52).abs() < 0.001);
    let crossing_actors = ["city-east-1", "city-west-1", "city-person"];
    let crossing_positions = |scene: &PreviewScene| {
        crossing_actors
            .into_iter()
            .map(|id| city_position(scene, id))
            .collect::<Result<Vec<_>, _>>()
    };
    let before_green = crossing_positions(&scenes[0])?;
    step(&mut app, 1)?;
    draw(&mut scenes, &mut renderers)?;
    check_text(&scenes, "city-signal", "Green light · Cross junction")?;
    let green = crossing_positions(&scenes[0])?;
    assert_ne!(before_green, green);
    step(&mut app, 6)?;
    draw(&mut scenes, &mut renderers)?;
    for scene in &scenes {
        assert_eq!(crossing_positions(scene)?, green);
    }
    assert!(city_position(&scenes[0], "city-ego")?.z < stopped.z);
    assert!(city_position(&scenes[0], "city-person")?.x > pedestrian.x);
    assert!(city_position(&scenes[0], "city-cyclist")?.z < cyclist.z);

    click(&mut scenes, "city-event-button")?;
    draw(&mut scenes, &mut renderers)?;
    assert_eq!(app.get_ticks(), 78);
    assert!(!app.get_running());
    check_text(&scenes, "city-target-status", "C-01 · Cut into lane")?;
    let adjacent = city_position(&scenes[0], "city-neighbor")?;
    let uploads_before_reacquisition = renderers[0].scene_mesh_uploads();

    app.invoke_seek_city(103);
    instance.invoke("seek-city", &[Value::Int(103)])?;
    draw(&mut scenes, &mut renderers)?;
    let last_observed_range = app.get_city_target_range();
    let last_observed = viewport_scene(&scenes[0])?
        .0
        .map_position("city-neighbor", "", Point3D::new(0.0, 1.9, 0.0))
        .ok_or("missing last observed vehicle position")?;
    click(&mut scenes, "city-marker-occlusion")?;
    draw(&mut scenes, &mut renderers)?;
    assert_eq!(app.get_ticks(), 104);
    check_text(
        &scenes,
        "city-target-status",
        "C-01 · Occlusion · Keep identity",
    )?;
    check_text(&scenes, "city-target-distance", "Distance unavailable")?;
    check_text(
        &scenes,
        "city-last-observed-range",
        &format!("Last seen ahead {last_observed_range} m"),
    )?;
    check_text(&scenes, "city-observation-age", "0.05 s ago")?;
    check_text(&scenes, "city-last-seen-caption", "C-01 · Last position")?;
    for scene in &scenes {
        let (root, layout, _) = scene.inspect_frame().ok_or("missing review frame")?;
        let (slider, slider_layout) =
            item(root, layout, "city-timeline").ok_or("missing city timeline")?;
        let (_, band) =
            item(root, layout, "city-occluded-interval").ok_or("missing occlusion interval")?;
        let rail = xrack_layout::SliderGeometry::with_layout_direction(
            slider_layout.bounds,
            slider,
            slider_layout.layout_direction,
        );
        let duration = app.get_replay_end() as f64;
        let start = rail.position(104.0 / duration).x;
        let end = rail.position(122.0 / duration).x;
        assert!((band.bounds.x - start).abs() < 0.001);
        assert!((band.bounds.x + band.bounds.width - end).abs() < 0.001);
    }
    assert_eq!(app.get_selected(), "city-neighbor");
    assert_eq!(
        instance.get("selected"),
        Ok(Value::String("city-neighbor".into()))
    );
    for scene in &scenes {
        let (model, viewport) = viewport_scene(scene)?;
        assert!(
            model
                .map_position("city-neighbor", "", Point3D::default())
                .is_none()
        );
        let camera = model
            .camera("city-chase", [1174.0, 550.0])
            .ok_or("missing city camera")?;
        let projected = camera.project(last_observed);
        assert!(projected.inside);
        let (root, layout, _) = scene.inspect_frame().ok_or("missing cockpit frame")?;
        let tag = item(root, layout, "city-last-seen-tag")
            .ok_or("missing last observation marker")?
            .1
            .bounds;
        let x = viewport.bounds.x + projected.point.x.0 as f32;
        let y = viewport.bounds.y + projected.point.y.0 as f32;
        assert!((tag.x + tag.width * 0.5 - x).abs() < 0.01);
        assert!((tag.y + 28.0 - y).abs() < 0.01);
    }

    // The marker layer must not consume pointer input over the slider.
    for scene in &mut scenes {
        let (root, layout, _) = scene.inspect_frame().ok_or("missing review frame")?;
        let bounds = item(root, layout, "city-occluded-interval")
            .ok_or("missing occlusion interval")?
            .1
            .bounds;
        let point = Point {
            x: bounds.x + bounds.width * 0.5,
            y: bounds.y + bounds.height * 0.5,
        };
        scene.press_contact(contact, point, false);
        scene.finish_contact(contact, point, false, false);
    }
    draw(&mut scenes, &mut renderers)?;
    assert_eq!(app.get_ticks(), 113);
    assert_eq!(instance.get("ticks"), Ok(Value::Int(113)));
    check_text(
        &scenes,
        "city-target-status",
        "C-01 · Occlusion · Keep identity",
    )?;
    check_text(&scenes, "city-observation-age", "0.50 s ago")?;
    check_text(
        &scenes,
        "city-last-observed-range",
        &format!("Last seen ahead {last_observed_range} m"),
    )?;
    assert_eq!(app.get_city_report_age_ticks(), 10);
    assert_eq!(instance.get("city-report-age-ticks"), Ok(Value::Int(10)));

    click(&mut scenes, "city-marker-reacquired")?;
    let reacquired = draw(&mut scenes, &mut renderers)?;
    assert_eq!(app.get_ticks(), 122);
    assert_eq!(app.get_city_report_age_ticks(), 0);
    assert_eq!(instance.get("city-report-age-ticks"), Ok(Value::Int(0)));
    assert_eq!(app.get_city_observed_range(), app.get_city_target_range());
    assert_eq!(
        instance.get("city-observed-range")?,
        instance.get("city-target-range")?
    );
    check_text(&scenes, "city-target-status", "C-01 · Recapture")?;
    for scene in &scenes {
        let (root, layout, _) = scene.inspect_frame().ok_or("missing cockpit frame")?;
        assert!(item(root, layout, "city-last-seen-tag").is_none());
        assert!(item(root, layout, "city-observation-history").is_none());
    }
    assert!(city_position(&scenes[0], "city-neighbor")?.x < adjacent.x);
    assert_eq!(
        renderers[0].scene_mesh_uploads(),
        uploads_before_reacquisition
    );

    // Scrub backwards with the real slider in both execution modes.
    for scene in &mut scenes {
        let (root, layout, _) = scene.inspect_frame().ok_or("missing review frame")?;
        let bounds = item(root, layout, "city-timeline")
            .ok_or("missing city timeline")?
            .1
            .bounds;
        let start = Point {
            x: bounds.x + bounds.width * 0.68,
            y: bounds.y + bounds.height * 0.5,
        };
        let end = Point {
            x: bounds.x + bounds.width * 0.29,
            y: start.y,
        };
        scene.press_contact(contact, start, false);
        scene.move_contact(contact, end);
        scene.finish_contact(contact, end, false, false);
    }
    draw(&mut scenes, &mut renderers)?;
    assert!((48..=57).contains(&app.get_ticks()));
    assert_eq!(instance.get("ticks"), Ok(Value::Int(app.get_ticks())));
    assert!(!app.get_running());
    check_text(&scenes, "city-target-status", "C-01 · Track right")?;
    check_text(&scenes, "city-replay-chapter", "Event replay · Park")?;
    for scene in &scenes {
        let rewound = crossing_positions(scene)?;
        assert!(rewound[0].x < before_green[0].x);
        assert!(rewound[1].x > before_green[1].x);
        assert!(rewound[2].x < before_green[2].x);
        let (root, layout, _) = scene.inspect_frame().ok_or("missing city frame")?;
        let (_, stop) = item(root, layout, "city-marker-stop").ok_or("missing stop marker")?;
        let (_, indicator) =
            item(root, layout, "city-marker-indicator").ok_or("missing current stage indicator")?;
        assert_eq!(
            indicator.bounds.x + indicator.bounds.width / 2.0,
            stop.bounds.x + stop.bounds.width / 2.0
        );
    }
    click(&mut scenes, "city-marker-reacquired")?;
    // Let the instrument settle after changing from the stopped speed.
    draw(&mut scenes, &mut renderers)?;
    assert_eq!(draw(&mut scenes, &mut renderers)?, reacquired);
    check_text(
        &scenes,
        "city-replay-chapter",
        "Event replay · Capture again",
    )?;
    app.set_running(true);
    instance.set("running", Value::Bool(true))?;
    click(&mut scenes, "city-previous-event")?;
    draw(&mut scenes, &mut renderers)?;
    check_text(&scenes, "city-replay-chapter", "Event replay · Occlusion")?;
    check_text(&scenes, "city-observation-age", "0.05 s ago")?;
    assert!(!app.get_running());
    assert_eq!(instance.get("ticks"), Ok(Value::Int(app.get_ticks())));
    click(&mut scenes, "city-event-button")?;
    draw(&mut scenes, &mut renderers)?;
    check_text(
        &scenes,
        "city-replay-chapter",
        "Event replay · Capture again",
    )?;
    assert_eq!(instance.get("ticks"), Ok(Value::Int(app.get_ticks())));

    click(&mut scenes, "top-tab")?;
    app.set_selected("city-lead".into());
    instance.set("selected", Value::String("city-lead".into()))?;
    draw(&mut scenes, &mut renderers)?;
    for scene in &mut scenes {
        let target = vehicle_point(scene, "city-neighbor", "city-top")?;
        scene.press_contact(contact, target, false);
        scene.finish_contact(contact, target, true, false);
    }
    draw(&mut scenes, &mut renderers)?;
    assert_eq!(app.get_selected(), "city-neighbor");
    assert_eq!(
        instance.get("selected"),
        Ok(Value::String("city-neighbor".into()))
    );

    click(&mut scenes, "city-marker-end")?;
    draw(&mut scenes, &mut renderers)?;
    assert_eq!(app.get_ticks(), 179);
    assert!(app.get_replay_ended());
    assert!(!app.get_running());
    let completed = city_position(&scenes[0], "city-ego")?;
    step(&mut app, 4)?;
    draw(&mut scenes, &mut renderers)?;
    assert_eq!(city_position(&scenes[0], "city-ego")?, completed);
    click(&mut scenes, "city-event-button")?;
    draw(&mut scenes, &mut renderers)?;
    assert_eq!(app.get_ticks(), 0);
    click(&mut scenes, "step-button")?;
    draw(&mut scenes, &mut renderers)?;
    assert_eq!(app.get_ticks(), 1);
    assert_eq!(instance.get("ticks"), Ok(Value::Int(1)));
    assert!(!app.get_running());

    let color_draws = renderers[0].scene_draw_stats().color_draws;
    click(&mut scenes, "density-button")?;
    draw(&mut scenes, &mut renderers)?;
    assert!(
        renderers[0].scene_draw_stats().color_draws - color_draws < 48,
        "the disjoint vehicle tables should batch transparent parts"
    );
    assert_eq!(app.get_density(), 48);
    assert_eq!(app.get_camera_name(), "dense-eye");
    assert_eq!(viewport_scene(&scenes[0])?.0.objects().len(), 51);
    assert_eq!(viewport_scene(&scenes[1])?.0.objects().len(), 51);

    click(&mut scenes, "parking-tab")?;
    let parked_scene = draw(&mut scenes, &mut renderers)?;
    assert_eq!(app.get_scenario(), 2);
    assert_eq!(app.get_camera_name(), "park-rear");
    assert_eq!(app.get_gear(), "R");
    for scene in &scenes {
        let (root, layout, _) = scene.inspect_frame().ok_or("missing cockpit frame")?;
        let (rear, rear_layout) = item(root, layout, "viewport").ok_or("missing rear viewport")?;
        let (top, top_layout) = item(root, layout, "parking-top").ok_or("missing top viewport")?;
        let (
            Some(xrack_runtime::PropertyRef::SceneObjects(rear_model)),
            Some(xrack_runtime::PropertyRef::SceneObjects(top_model)),
        ) = (rear.properties.get("model"), top.properties.get("model"))
        else {
            return Err("parking viewports did not receive a model".into());
        };
        assert!(std::sync::Arc::ptr_eq(rear_model, top_model));
        assert_eq!(rear_layout.bounds.width, 587.0);
        assert_eq!(top_layout.bounds.width, 587.0);
        let (meter, _) = item(root, layout, "parking-rear-meter").ok_or("missing rear meter")?;
        assert_eq!(meter.color("color"), Some(xrack_runtime::Color(0x328a68ff)));
        assert_eq!(meter.number("progress"), Some(1.0));
        for id in ["parking-left-meter", "parking-right-meter"] {
            assert!(item(root, layout, id).is_some(), "missing {id}");
        }
    }
    click(&mut scenes, "park-view-button")?;
    assert!(draw(&mut scenes, &mut renderers)? != parked_scene);
    for scene in &scenes {
        let (root, layout, _) = scene.inspect_frame().ok_or("missing cockpit frame")?;
        assert!(item(root, layout, "parking-top").is_none());
        assert_eq!(viewport_scene(scene)?.1.bounds.width, 1174.0);
    }
    click(&mut scenes, "park-view-button")?;
    draw(&mut scenes, &mut renderers)?;
    let uploads = renderers[0].scene_mesh_uploads();
    click(&mut scenes, "play-button")?;
    step(&mut app, 54)?;
    draw(&mut scenes, &mut renderers)?;
    let started_curve = city_position(&scenes[0], "park-ego")?;
    assert!(started_curve.x > -2.0 && started_curve.x < 0.0);
    step(&mut app, 18)?;
    draw(&mut scenes, &mut renderers)?;
    check_text(
        &scenes,
        "parking-status",
        "Pedestrian crossing · Pause reverse",
    )?;
    assert_eq!(city_position(&scenes[0], "park-ego")?, started_curve);
    step(&mut app, 1)?;
    draw(&mut scenes, &mut renderers)?;
    assert!(city_position(&scenes[0], "park-ego")?.z > started_curve.z);
    step(&mut app, 71)?;
    assert!(draw(&mut scenes, &mut renderers)? != parked_scene);
    assert_eq!(app.get_gear(), "P");
    assert_eq!(instance.get("gear"), Ok(Value::from("P".to_owned())));
    assert!(!app.get_running());
    assert_eq!(renderers[0].scene_mesh_uploads(), uploads);
    check_text(&scenes, "parking-distance", "Rear distance 0.9 m")?;
    for scene in &scenes {
        let (root, layout, _) = scene.inspect_frame().ok_or("missing cockpit frame")?;
        let (meter, _) = item(root, layout, "parking-rear-meter").ok_or("missing rear meter")?;
        assert_eq!(meter.color("color"), Some(xrack_runtime::Color(0xbd5b49ff)));
        assert!(
            meter
                .number("progress")
                .is_some_and(|progress| (0.05..0.25).contains(&progress))
        );
    }
    click(&mut scenes, "reset-button")?;
    draw(&mut scenes, &mut renderers)?;
    assert_eq!(app.get_scenario(), 2);
    assert_eq!(app.get_gear(), "R");
    click(&mut scenes, "road-tab")?;
    draw(&mut scenes, &mut renderers)?;
    assert_eq!(app.get_scenario(), 0);
    assert_eq!(app.get_camera_name(), "chase");

    assert_eq!(app.get_assist_state(), "available");
    click(&mut scenes, "markings-button")?;
    draw(&mut scenes, &mut renderers)?;
    assert_eq!(app.get_assist_state(), "unavailable");
    check_text(&scenes, "assist-status", "Assist unavailable")?;
    click(&mut scenes, "markings-button")?;
    draw(&mut scenes, &mut renderers)?;
    assert_eq!(app.get_assist_state(), "available");
    Ok(())
}

mod recording;

#[test]
fn recorded_playback_and_reload_share_track_identity() -> Result<(), Box<dyn std::error::Error>> {
    use std::path::Path;
    use xrack_interpreter::{Program, ReloadableInstance};
    const SOURCE: &str = "examples/driving_sim/driving_sim.xr";
    let text = include_str!("driving_sim.xr");
    let build = |text: &str| -> Result<Program, Box<dyn std::error::Error>> {
        let preview = xrack_compiler::prepare_preview(text, SOURCE, Default::default())?;
        Ok(Program::from_module_with_file_resources(&preview.module, SOURCE, None)?.0)
    };
    let recording =
        recording::Recording::open(Path::new("examples/driving_sim/recording_sample.json"))?;
    let mut app = DrivingSimulator::new();
    let live = ReloadableInstance::new(build(text)?.create("DrivingSimulator")?);
    let frames = recording.prepare(&app.get_replay_assets())?;
    app.set_recording(recording::aot_frames(
        recording.prepare(&app.get_replay_assets())?,
    ));
    live.current()
        .set("recording", recording::interpreter_frames(frames))?;
    app.set_selected("track-C01".into());
    live.current()
        .set("selected", Value::from("track-C01".to_owned()))?;

    let scene = |node: &Node| -> Result<std::sync::Arc<SceneModel>, String> {
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = node
            .children
            .iter()
            .flat_map(|panel| &panel.children)
            .find(|node| node.element_id() == Some("viewport"))
            .and_then(|node| node.properties.get("model"))
        else {
            return Err("Missing recorded viewport".into());
        };
        Ok(model.clone())
    };
    for (tick, visible) in [
        (0, true),
        (3, true),
        (5, true),
        (15, true),
        (30, false),
        (40, true),
        (3, true),
    ] {
        app.invoke_seek_recording(tick);
        live.current()
            .invoke("seek-recording", &[Value::Int(tick)])?;
        assert_eq!(
            Value::Int(app.get_recorded_time_ms()),
            live.current().get("recorded-time-ms")?
        );
        assert_eq!(Value::Int(app.get_speed()), live.current().get("speed")?);
        let aot = scene(&app.render())?;
        let interpreted = scene(live.current().try_render()?.as_ref())?;
        let position =
            |scene: &SceneModel| scene.map_position("track-C01", "", Point3D::new(0.0, 0.0, 0.0));
        assert_eq!(position(&aot), position(&interpreted));
        assert_eq!(position(&aot).is_some(), visible);
        assert_eq!(
            live.current().get("selected")?,
            Value::from("track-C01".to_owned())
        );
        if tick == 3 {
            let map = position(&aot).ok_or("Missing interpolated track")?;
            assert!((map.x - (3.56 + (3.2 - 3.56) * 0.60)).abs() < 0.0001);
        }
        if tick == 15 {
            assert_eq!(
                position(&aot).ok_or("Missing held track")?.x as f32,
                2.6_f32
            );
        }
    }
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let adapter = device.adapter_info();
    if std::env::var_os("XRACK_SPATIAL_REQUIRE_HARDWARE").is_some_and(|value| value == "1") {
        assert!(
            matches!(
                adapter.device_type,
                wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::DiscreteGpu
            ),
            "Pilot recording requires a hardware adapter, got {adapter:?}",
        );
    }
    println!("Recorded Pilot adapter: {adapter:?}");
    let mut aot_renderer = Renderer::with_device(device.clone())?;
    let mut interpreter_renderer = Renderer::with_device(device)?;
    let mut aot_preview = PreviewScene::new(Box::new(app));
    let mut interpreter_preview = PreviewScene::new(Box::new(live.clone()));
    assert_eq!(
        aot_preview.render_animated(&mut aot_renderer)?,
        interpreter_preview.render_animated(&mut interpreter_renderer)?,
    );

    let edited = text.replace("height: 736px;", "height: 740px;");
    live.reload(&build(&edited)?)?;
    assert_eq!(live.current().get("recorded-time-ms")?, Value::Int(150));
    assert_eq!(
        live.current().get("selected")?,
        Value::from("track-C01".to_owned())
    );
    assert!(
        scene(live.current().try_render()?.as_ref())?
            .named_row("track-C01")
            .is_some()
    );
    Ok(())
}
