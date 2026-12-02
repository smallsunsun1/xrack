use xrack_layout::Point;
use xrack_renderer_femtovg::{Renderer, preview::PreviewScene};
use xrack_runtime::Value;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

#[test]
fn spatial_nodes_draw_and_pick_live_2d_content() -> TestResult {
    use spatial_items_ui::SpatialItemsDemo;
    use xrack_renderer_femtovg::RenderDevice;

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
    use xrack_renderer_femtovg::{RenderDevice, SceneDrawStats};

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
    use std::time::{Duration, Instant};
    use xrack_renderer_femtovg::RenderDevice;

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
        let start = Instant::now();
        let bytes = aot.render(&mut gpu)?;
        let elapsed = start.elapsed();
        assert_eq!(bytes, preview.render(&mut preview_gpu)?);
        Ok((xrack_assets::decode_png(bytes)?, elapsed))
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
    let (behind, cold) = draw(&mut native_view, &mut preview)?;
    let (scene, _, _) = native_view.inspect_frame().ok_or("missing spatial frame")?;
    let view = &scene.children[0];
    let Some(Value::SceneLights(lights)) = view.properties.get("lights") else {
        return Err("missing typed light".into());
    };
    let Some(Value::SceneObjects(model)) = view.properties.get("model") else {
        return Err("missing typed scene".into());
    };
    let lights = lights.resolve(Some(model));
    assert!(matches!(
        lights.first().map(|light| light.source),
        Some(xrack_runtime::scene3d::SceneLightSource::Point { position, .. })
            if position == [-1.0, 0.4, 2.0]
    ));

    if std::env::var_os("XRACK_SPATIAL_BENCHMARK").is_some() {
        let mut idle = Vec::new();
        let mut changing = Vec::new();
        for _ in 0..12 {
            idle.push(draw(&mut native_view, &mut preview)?.1);
        }
        for frame in 0..12 {
            let warm = frame % 2 == 0;
            app.set_warm(warm);
            dynamic.set("warm", Value::Bool(warm))?;
            changing.push(draw(&mut native_view, &mut preview)?.1);
        }
        let median_ms = |mut values: Vec<Duration>| {
            values.sort_unstable();
            values[values.len() / 2].as_secs_f64() * 1000.0
        };
        println!(
            "spatial backend={:?} adapter={} cold_ms={:.2} steady_median_ms={:.2} changing_median_ms={:.2}",
            adapter.backend,
            adapter.name,
            cold.as_secs_f64() * 1000.0,
            median_ms(idle),
            median_ms(changing),
        );
    }
    app.set_glass(1);
    dynamic.set("glass", Value::Int(1))?;
    let (front, _) = draw(&mut native_view, &mut preview)?;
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
    let (turned, _) = draw(&mut native_view, &mut preview)?;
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
    let (capture, _) = draw(&mut native_view, &mut preview)?;
    app.set_glass(-1);
    dynamic.set("glass", Value::Int(-1))?;
    let (capture_rear, _) = draw(&mut native_view, &mut preview)?;
    assert_ne!(at_panel(&capture), at_panel(&capture_rear));

    app.set_extra_panel(false);
    dynamic.set("extra-panel", Value::Bool(false))?;
    app.set_mode(2);
    dynamic.set("mode", Value::Int(2))?;
    let (reflection_rear, _) = draw(&mut native_view, &mut preview)?;
    app.set_glass(1);
    dynamic.set("glass", Value::Int(1))?;
    let (reflection_front, _) = draw(&mut native_view, &mut preview)?;
    assert!(
        pixel(&reflection_front, 120, 80)[1] > pixel(&reflection_rear, 120, 80)[1],
        "front glass must tint the reflected panel"
    );
    Ok(())
}

#[test]
fn declared_models_share_geometry_instancing_and_environment_across_backends() -> TestResult {
    use model3d_features_ui::Model3DFeatures;
    use xrack_renderer_femtovg::RenderDevice;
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
            Some(Value::SceneObjects(model)) => Ok(model),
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
        Some(Value::SceneEnvironment(Some(_)))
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
    use xrack_renderer_femtovg::RenderDevice;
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
        let Some(Value::SceneObjects(model)) = view.properties.get("model") else {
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
    assert_eq!(worlds.map(|world| world.body_by_id("ball")), handles);
    assert_eq!(worlds.map(|world| world.joint_by_id("tether")), joints);

    app.set_show_ball(false);
    dynamic.set("show-ball", Value::Bool(false))?;
    assert_ne!(render(&mut aot, &mut interpreted)?, advanced);
    assert_eq!(worlds.map(|world| world.body_by_id("ball")), [0, 0]);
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
