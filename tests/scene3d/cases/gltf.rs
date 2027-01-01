use crate::*;

#[test]
fn sheen_layers_and_gltf_maps_match_between_aot_and_interpreter() -> TestResult {
    use material_sheen_ui::MaterialSheenDemo;
    const SOURCE: &str = "examples/puzzle3d/material_sheen.xr";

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
    let dynamic = program.create("MaterialSheenDemo")?;
    let generated = MaterialSheenDemo::new();
    let mut app = generated.as_weak().upgrade().ok_or("missing fabric demo")?;
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(xrack_renderer_wgpu::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let (mut gpu, mut preview_gpu) = (
        Renderer::with_device(device.clone())?,
        Renderer::with_device(device)?,
    );
    let mut draw = || -> TestResult<([[u8; 4]; 4], [u64; 3])> {
        let png = aot.render(&mut gpu)?;
        assert!(
            png == interpreted.render(&mut preview_gpu)?,
            "fabric layer backend mismatch"
        );
        let frame = xrack_assets::decode_png(png)?;
        assert_eq!(frame.size, [480, 338]);
        let pixels = frame.rgba.as_chunks::<4>().0;
        Ok((
            [152, 168, 183, 199].map(|x| pixels[480 * 115 + x]),
            [
                gpu.scene_mesh_uploads(),
                gpu.scene_instance_uploads(),
                gpu.scene_draw_stats().scene_image_uploads,
            ],
        ))
    };
    let (lit, _) = draw()?;
    app.set_sheen_enabled(false);
    dynamic.set("sheen-enabled", Value::Bool(false))?;
    let (base, _) = draw()?;
    assert_ne!(base, lit, "direct light should see the fabric lobe");
    app.set_use_light(false);
    dynamic.set("use-light", Value::Bool(false))?;
    app.set_use_probe(true);
    dynamic.set("use-probe", Value::Bool(true))?;
    let (base_probe, _) = draw()?;
    app.set_sheen_enabled(true);
    dynamic.set("sheen-enabled", Value::Bool(true))?;
    let (fabric_probe, _) = draw()?;
    assert_ne!(
        base_probe, fabric_probe,
        "environment light should see the fabric lobe"
    );
    app.set_use_probe(false);
    dynamic.set("use-probe", Value::Bool(false))?;
    app.set_use_light(true);
    dynamic.set("use-light", Value::Bool(true))?;

    app.set_use_maps(true);
    dynamic.set("use-maps", Value::Bool(true))?;
    let (mapped, map_work) = draw()?;
    let [[r, g, b, _], _, [r2, g2, b2, _], [r3, g3, b3, _]] = mapped;
    assert!(
        r > g && r > b && g2 > r2 && g2 > b2 && b3 > r3 && b3 > g3,
        "{mapped:?}"
    );
    app.set_sheen_roughness(0.55);
    dynamic.set("sheen-roughness", Value::Float(0.55))?;
    let (roughness, roughness_work) = draw()?;
    assert_ne!(roughness, mapped);
    assert_eq!(
        map_work, roughness_work,
        "factor updates reuse all scene uploads"
    );
    app.set_sheen_roughness(1.0);
    dynamic.set("sheen-roughness", Value::Float(1.0))?;
    app.set_roughness_channel("g".into());
    dynamic.set("roughness-channel", Value::String("g".into()))?;
    let (green, _) = draw()?;
    assert_ne!(
        green[1], mapped[1],
        "roughness uses alpha by default and can be remapped"
    );
    app.set_roughness_channel("a".into());
    dynamic.set("roughness-channel", Value::String("a".into()))?;

    app.set_clearcoat(0.8);
    dynamic.set("clearcoat", Value::Float(0.8))?;
    app.set_film_strength(0.75);
    dynamic.set("film-strength", Value::Float(0.75))?;
    let (layered, _) = draw()?;
    assert_ne!(layered, mapped);
    app.set_sheen_enabled(false);
    dynamic.set("sheen-enabled", Value::Bool(false))?;
    let (coat_only, _) = draw()?;
    assert_ne!(layered, coat_only);

    app.set_use_gltf(true);
    dynamic.set("use-gltf", Value::Bool(true))?;
    let (imported, _) = draw()?;
    assert_eq!(imported, mapped);
    for preview in [&aot, &interpreted] {
        let Some(xrack_runtime::PropertyRef::SceneObjects(scene)) =
            inspect(preview)?.0.properties.get("model")
        else {
            return Err("missing cloth scene".into());
        };
        let sheen = scene
            .objects()
            .iter()
            .find(|object| object.id == "fabric")
            .and_then(|object| object.mesh.materials().first())
            .and_then(|material| material.pbr.as_ref())
            .and_then(|pbr| pbr.sheen.as_ref())
            .ok_or("missing imported fabric layer")?;
        assert_eq!((sheen.color, sheen.roughness), ([1.0; 3], 1.0));
        assert!(sheen.color_texture.is_some() && sheen.roughness_texture.is_some());
    }
    Ok(())
}

#[test]
fn gltf_cameras_preserve_framing_rays_and_infinite_far_in_both_backends() -> TestResult {
    use xrack_runtime::{Length, Point2D, scene3d::Point3D};

    const NAME: &str = "examples/puzzle3d/imported_cameras.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ImportedCamerasDemo")?;
    let app = imported_cameras_ui::ImportedCamerasDemo::new();
    let projected = app.get_projected();
    // The cold camera-only query runs before either viewport builds geometry.
    assert!(projected.valid && projected.inside);
    assert_eq!(
        dynamic.get("projected")?,
        Value::ProjectedPoint3D(projected)
    );
    let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-3, "{a} != {b}");
    near(projected.point.x.0, 240.0 + 240.0 * 3.0_f64.sqrt() / 6.0);
    near(projected.depth, 6.0);
    let round_trip = app.get_round_trip();
    near(round_trip.x, 2.0);
    near(round_trip.y, 0.0);
    near(round_trip.z, 0.0);
    assert_eq!(dynamic.get("round-trip")?, Value::Point3D(round_trip));
    assert_eq!(app.get_picked(), "subject");
    assert_eq!(dynamic.get("picked")?, Value::String("subject".into()));

    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut render = |camera: &str, time, effects, x| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing camera demo")?;
        let cursor = Point2D::new(Length(x), Length(120.0));
        app.set_selected_camera(camera.into());
        app.set_time(time);
        app.set_effects(effects);
        app.set_cursor(cursor);
        for (property, value) in [
            ("selected-camera", Value::String(camera.into())),
            ("time", Value::Float(time)),
            ("effects", Value::Bool(effects)),
            ("cursor", Value::Point2D(cursor)),
        ] {
            dynamic.set(property, value)?;
        }
        let before = renderer.scene_draw_stats();
        let meshes = renderer.scene_mesh_uploads();
        let png = aot.render(&mut renderer)?.to_vec();
        let after = renderer.scene_draw_stats();
        if app.get_edit_camera() {
            assert_eq!(renderer.scene_mesh_uploads(), meshes);
            assert_eq!(after.instance_upload_bytes, before.instance_upload_bytes);
            assert_eq!(
                after.instance_buffer_allocations,
                before.instance_buffer_allocations
            );
        }
        assert!(png.as_slice() == interpreted.render(&mut renderer)?);
        assert_eq!(dynamic.get("picked")?, Value::String(app.get_picked()));
        assert_eq!(
            dynamic.get("projected")?,
            Value::ProjectedPoint3D(app.get_projected())
        );
        assert_eq!(
            after.depth_of_field_passes - before.depth_of_field_passes,
            if effects { 3 } else { 0 }
        );
        let (view, _) = inspect(&aot)?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(scene)) = view.properties.get("model")
        else {
            return Err("missing camera rig scene".into());
        };
        Ok((
            xrack_assets::decode_png(&png)?,
            scene.clone(),
            app.get_picked(),
            app.get_projected(),
        ))
    };

    let (hero, scene, bar_hit, _) = render("rig/Hero", 0.0, false, 35.0)?;
    let frames = [480.0, 240.0];
    let authored = scene
        .camera("rig/Hero", frames)
        .ok_or("missing perspective camera")?;
    let indexed = scene
        .camera("rig/#1", frames)
        .ok_or("missing indexed camera")?;
    assert!(authored == indexed);
    assert_eq!(authored.content_rect(), [120.0, 0.0, 240.0, 240.0]);
    assert!(scene.camera("rig/Duplicate", frames).is_none());
    assert!(scene.camera("rig/#4", frames).is_some());
    assert!(scene.camera("rig/#5", frames).is_some());
    assert!(bar_hit.is_empty());
    let pixel = |frame: &xrack_assets::Raster, x: usize, y: usize| {
        let start = 4 * (480 * y + x);
        [
            frame.rgba[start],
            frame.rgba[start + 1],
            frame.rgba[start + 2],
        ]
    };
    assert_eq!(pixel(&hero, 35, 120), [0x17, 0x23, 0x33]);
    let (moved, moving_scene, _, dolly) = render("rig/Hero", 2.0, false, 240.0)?;
    assert_ne!(hero.rgba, moved.rgba);
    near(dolly.point.x.0, 240.0 + 120.0 * 3.0_f64.sqrt() * 0.4 / 6.0);
    near(dolly.depth, 6.0);
    let eye = moving_scene
        .camera("rig/Hero", frames)
        .ok_or("missing dolly")?
        .eye_position();
    near(f64::from(eye[0]), 1.6);

    let (_, orthographic, hit, map_marker) = render("rig/Map", 2.0, true, 240.0)?;
    let map = orthographic
        .camera("rig/Map", frames)
        .ok_or("missing ortho")?;
    assert_eq!(map.content_rect(), [0.0, 0.0, 480.0, 240.0]);
    assert_eq!(map.depth_limits(), [0.0, 34.0]);
    assert_eq!(hit, "subject");
    near(map_marker.point.x.0, 480.0);

    let (unbounded, far_scene, far_hit, _) = render("rig/Far", 0.0, true, 301.0)?;
    let far = far_scene
        .camera("rig/Far", frames)
        .ok_or("missing infinite perspective")?;
    assert!(far.depth_limits()[1].is_infinite());
    let distant = far.project(Point3D::new(32.0, 0.0, -155.0));
    assert!(distant.valid && distant.inside);
    assert_eq!(far_hit, "far-item");
    assert!(pixel(&unbounded, 301, 120)[2] > pixel(&unbounded, 301, 120)[0]);
    let (_, bounded, clipped, _) = render("rig/Hero", 0.0, false, 301.0)?;
    let out = bounded
        .camera("rig/Hero", frames)
        .ok_or("missing finite camera")?
        .project(Point3D::new(32.0, 0.0, -155.0));
    assert!(out.valid && !out.inside);
    assert!(clipped.is_empty());
    eprintln!(
        "glTF camera dolly x={}; far target at depth {} with an infinite projection",
        eye[0], distant.depth
    );
    let mut app = weak.upgrade().ok_or("missing editable camera")?;
    app.set_edit_camera(true);
    app.set_edit_fov(120.0);
    dynamic.set("edit-camera", Value::Bool(true))?;
    dynamic.set("edit-fov", Value::Float(120.0))?;
    let (wide, rest, _, marker) = render("rig/Hero", 0.0, false, 35.0)?;
    near(marker.point.x.0, 240.0 + 240.0 / (6.0 * 3.0_f64.sqrt()));
    assert_ne!(&wide.rgba[..480 * 240 * 4], &hero.rgba[..480 * 240 * 4]);
    let wide_camera = rest.camera("rig/Hero", frames).ok_or("missing wide lens")?;
    assert_eq!(wide_camera.content_rect(), [120.0, 0.0, 240.0, 240.0]);
    assert_eq!(wide_camera.eye_position(), authored.eye_position());
    let (_, dolly_scene, _, _) = render("rig/Hero", 2.0, false, 240.0)?;
    assert_eq!(
        dolly_scene
            .camera("rig/Hero", frames)
            .ok_or("missing edited dolly")?
            .eye_position(),
        eye
    );

    app.set_edit_node("#1".into());
    app.set_edit_fov(90.0);
    app.set_edit_axis("horizontal".into());
    app.set_edit_aspect(0.0);
    for (name, property) in [
        ("edit-node", Value::String("#1".into())),
        ("edit-fov", Value::Float(90.0)),
        ("edit-axis", Value::String("horizontal".into())),
        ("edit-aspect", Value::Float(0.0)),
    ] {
        dynamic.set(name, property)?;
    }
    let (_, horizontal, _, marker) = render("rig/Hero", 0.0, false, 240.0)?;
    assert_eq!(
        horizontal
            .camera("rig/#1", frames)
            .ok_or("missing horizontal lens")?
            .content_rect(),
        [0.0, 0.0, 480.0, 240.0]
    );
    near(marker.point.x.0, 320.0);

    app.set_edit_node("/Camera rig/Map".into());
    app.set_edit_width(8.0);
    app.set_edit_height(4.0);
    dynamic.set("edit-node", Value::String("/Camera rig/Map".into()))?;
    dynamic.set("edit-width", Value::Float(8.0))?;
    dynamic.set("edit-height", Value::Float(4.0))?;
    let (_, edited_map, hit, marker) = render("rig/Map", 0.0, false, 240.0)?;
    assert!(
        edited_map
            .camera("rig/Map", frames)
            .ok_or("missing edited map")?
            .is_orthographic()
    );
    assert_eq!(hit, "subject");
    near(marker.point.x.0, 360.0);

    app.set_edit_node("#3".into());
    app.set_edit_fov(-1.0);
    app.set_edit_axis(String::new());
    app.set_edit_near(0.5);
    app.set_edit_far(10.0);
    app.set_edit_reverse(true);
    for (name, property) in [
        ("edit-node", Value::String("#3".into())),
        ("edit-fov", Value::Float(-1.0)),
        ("edit-axis", Value::String(String::new())),
        ("edit-near", Value::Float(0.5)),
        ("edit-far", Value::Float(10.0)),
        ("edit-reverse", Value::Bool(true)),
    ] {
        dynamic.set(name, property)?;
    }
    let (_, clipped_scene, hit, _) = render("rig/Far", 0.0, false, 301.0)?;
    let clipped = clipped_scene
        .camera("rig/Far", frames)
        .ok_or("missing clipped lens")?;
    assert_eq!(clipped.depth_limits(), [0.5, 10.0]);
    assert!(clipped.reverse_depth());
    assert!(!clipped.project(Point3D::new(32.0, 0.0, -155.0)).inside);
    assert!(hit.is_empty());

    app.set_edit_far(0.0);
    dynamic.set("edit-far", Value::Float(0.0))?;
    let (_, infinite, hit, _) = render("rig/Far", 0.0, false, 301.0)?;
    assert!(
        infinite
            .camera("rig/Far", frames)
            .ok_or("missing infinite lens")?
            .depth_limits()[1]
            .is_infinite()
    );
    assert_eq!(hit, "far-item");

    app.set_edit_enabled(false);
    dynamic.set("edit-enabled", Value::Bool(false))?;
    let (_, disabled, hit, marker) = render("rig/Far", 0.0, false, 301.0)?;
    assert!(disabled.camera("rig/Far", frames).is_none());
    assert!(disabled.camera("rig/Hero", frames).is_some());
    assert!(!marker.valid && hit.is_empty());

    app.set_edit_node("Hero".into());
    app.set_edit_enabled(true);
    app.set_edit_near(10.0);
    app.set_edit_far(4.0);
    app.set_edit_reverse(false);
    for (name, property) in [
        ("edit-node", Value::String("Hero".into())),
        ("edit-enabled", Value::Bool(true)),
        ("edit-near", Value::Float(10.0)),
        ("edit-far", Value::Float(4.0)),
        ("edit-reverse", Value::Bool(false)),
    ] {
        dynamic.set(name, property)?;
    }
    let (_, invalid, _, _) = render("rig/Hero", 0.0, false, 240.0)?;
    assert!(invalid.camera("rig/Hero", frames) == Some(authored));

    app.set_edit_near(0.5);
    app.set_edit_far(10.0);
    app.set_runtime_load(true);
    dynamic.set("edit-near", Value::Float(0.5))?;
    dynamic.set("edit-far", Value::Float(10.0))?;
    dynamic.set("runtime-load", Value::Bool(true))?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let (_, loaded, _, _) = render("rig/Hero", 2.0, false, 240.0)?;
        let camera = loaded
            .camera("rig/Hero", frames)
            .ok_or("runtime camera missing")?;
        assert_eq!(camera.depth_limits(), [0.5, 10.0]);
        assert_eq!(camera.eye_position(), eye);
        if app.get_asset_ready() && dynamic.get("asset-ready")? == Value::Bool(true) {
            break;
        }
        if std::time::Instant::now() >= deadline {
            return Err("runtime camera rig did not load".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    Ok(())
}

#[test]
fn gltf_lights_follow_animated_nodes_and_use_the_same_buffers_in_both_backends() -> TestResult {
    use xrack_runtime::scene3d::{SceneLight, SceneLightSource};

    const NAME: &str = "examples/puzzle3d/punctual_lights.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, inputs) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    assert!(
        inputs
            .iter()
            .any(|input| input.ends_with("punctual-rig.gltf"))
    );
    let generated = punctual_lights_ui::PunctualLightsDemo::new();
    let weak = generated.as_weak();
    let dynamic = program.create("PunctualLightsDemo")?;
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;

    #[derive(Clone, Copy)]
    struct View {
        time: f64,
        camera_x: f64,
        rig_yaw: f64,
        visible: bool,
        imported: bool,
        manual: bool,
        shadows: bool,
    }
    let base = View {
        time: 0.0,
        camera_x: 0.0,
        rig_yaw: 0.0,
        visible: true,
        imported: true,
        manual: false,
        shadows: false,
    };
    let mut render = |view: View| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing lights demo")?;
        app.set_time(view.time);
        app.set_camera_x(view.camera_x);
        app.set_rig_yaw(view.rig_yaw);
        app.set_rig_visible(view.visible);
        app.set_imported(view.imported);
        app.set_manual(view.manual);
        app.set_shadows(view.shadows);
        for (name, value) in [
            ("time", Value::Float(view.time)),
            ("camera-x", Value::Float(view.camera_x)),
            ("rig-yaw", Value::Float(view.rig_yaw)),
            ("rig-visible", Value::Bool(view.visible)),
            ("imported", Value::Bool(view.imported)),
            ("manual", Value::Bool(view.manual)),
            ("shadows", Value::Bool(view.shadows)),
        ] {
            dynamic.set(name, value)?;
        }
        let before = renderer.scene_draw_stats();
        let meshes = renderer.scene_mesh_uploads();
        let png = aot.render(&mut renderer)?.to_vec();
        let after = renderer.scene_draw_stats();
        assert_eq!(
            after.color_instances - before.color_instances,
            2,
            "lights-only asset creates no geometry"
        );
        assert_eq!(
            after.color_draws - before.color_draws,
            1,
            "boxes share one batch"
        );
        if app.get_edit_light() {
            assert_eq!(renderer.scene_mesh_uploads(), meshes);
            assert_eq!(after.instance_upload_bytes, before.instance_upload_bytes);
            assert_eq!(
                after.instance_buffer_allocations,
                before.instance_buffer_allocations
            );
        }
        assert!(png.as_slice() == interpreted.render(&mut renderer)?);
        let read = |preview: &PreviewScene| -> TestResult<Option<std::sync::Arc<[SceneLight]>>> {
            let (node, _) = inspect(preview)?;
            let Some(xrack_runtime::PropertyRef::SceneObjects(scene)) =
                node.properties.get("model")
            else {
                return Err("missing scene model".into());
            };
            Ok(scene.imported_lights())
        };
        let lights = read(&aot)?;
        assert_eq!(lights, read(&interpreted)?);
        Ok((
            xrack_assets::decode_png(&png)?,
            lights,
            renderer.scene_draw_stats().light_buffer_uploads,
            renderer.scene_shadow_passes(),
        ))
    };

    let (start, lights, uploads, _) = render(base)?;
    let lights = lights.ok_or("expected imported lights")?;
    assert_eq!(lights.len(), 3);
    let near = |a: f32, b: f32| assert!((a - b).abs() <= 1e-5, "{a} != {b}");
    let SceneLightSource::Point {
        position,
        inverse_range_squared,
    } = lights[0].source
    else {
        return Err("expected point light".into());
    };
    for (a, b) in position.into_iter().zip([-2.86, 0.27, 2.625]) {
        near(a, b);
    }
    near(inverse_range_squared, 0.04);
    for (a, b) in lights[0].radiance.into_iter().zip([21.6, 1.2, 0.48]) {
        near(a, b);
    }
    let SceneLightSource::Spot {
        toward_light,
        inverse_range_squared,
        outer_cos,
        ..
    } = lights[1].source
    else {
        return Err("expected spot light".into());
    };
    near(toward_light[0], 20.0f32.to_radians().sin());
    near(toward_light[2], 20.0f32.to_radians().cos());
    near(inverse_range_squared, 0.0625);
    near(outer_cos, 30.0f32.to_radians().cos());
    let SceneLightSource::Directional { toward_light } = lights[2].source else {
        return Err("expected directional fill".into());
    };
    near(toward_light[0], (-12.0f32).to_radians().sin());
    near(toward_light[2], 12.0f32.to_radians().cos());

    let (_, shifted_lights, shifted_uploads, _) = render(View {
        camera_x: 0.22,
        ..base
    })?;
    assert_eq!(shifted_lights.as_deref(), Some(lights.as_ref()));
    assert_eq!(
        shifted_uploads, uploads,
        "camera movement reuses the light buffer"
    );
    let (end, animated, animated_uploads, _) = render(View { time: 2.0, ..base })?;
    let animated = animated.ok_or("expected animated lights")?;
    let SceneLightSource::Point { position, .. } = animated[0].source else {
        return Err("missing moving point".into());
    };
    near(position[0], 2.99);
    let SceneLightSource::Spot { toward_light, .. } = animated[1].source else {
        return Err("missing sweeping cone".into());
    };
    near(toward_light[0], -20.0f32.to_radians().sin());
    assert!(animated_uploads > uploads);

    let (_, turned, _, _) = render(View {
        rig_yaw: 30.0,
        ..base
    })?;
    let turned = turned.ok_or("expected reoriented lights")?;
    let SceneLightSource::Spot { toward_light, .. } = turned[1].source else {
        return Err("missing reoriented spot".into());
    };
    near(toward_light[0], 50.0f32.to_radians().sin());

    let (off, _, _, _) = render(View {
        imported: false,
        ..base
    })?;
    let (hidden, absent, _, _) = render(View {
        visible: false,
        ..base
    })?;
    assert!(absent.is_none());
    let view_bytes = 460 * 222 * 4;
    assert_eq!(&off.rgba[..view_bytes], &hidden.rgba[..view_bytes]);
    let (mixed, _, _, _) = render(View {
        manual: true,
        ..base
    })?;
    let (_, _, _, shadows) = render(View {
        shadows: true,
        ..base
    })?;
    assert!(shadows > 0);
    let sample = |frame: &xrack_assets::Raster, x: usize, y: usize| {
        let start = 4 * (460 * y + x);
        [
            frame.rgba[start],
            frame.rgba[start + 1],
            frame.rgba[start + 2],
        ]
    };
    let start_red = [sample(&start, 120, 111)[0], sample(&start, 348, 111)[0]];
    let end_red = [sample(&end, 120, 111)[0], sample(&end, 348, 111)[0]];
    assert!(start_red[0] > start_red[1].saturating_add(40));
    assert!(end_red[1] > end_red[0].saturating_add(40));
    assert!(sample(&mixed, 120, 111)[1] > sample(&start, 120, 111)[1].saturating_add(15));
    assert_eq!(sample(&off, 120, 111), [0; 3]);
    eprintln!(
        "imported animated point red [left, right] {start_red:?} → {end_red:?}; {shadows} shadow maps"
    );
    let mut app = weak.upgrade().ok_or("missing light overrides demo")?;
    let (original, _, initial_uploads, _) = render(base)?;
    app.set_edit_light(true);
    app.set_light_level(0.5);
    app.set_light_tint(xrack_runtime::Color(0x00ff00ff));
    app.set_light_shadow(false);
    for (name, value) in [
        ("edit-light", Value::Bool(true)),
        ("light-level", Value::Float(0.5)),
        ("light-tint", Value::Color(xrack_runtime::Color(0x00ff00ff))),
        ("light-shadow", Value::Bool(false)),
    ] {
        dynamic.set(name, value)?;
    }
    let (edited, tinted, new_uploads, _) = render(base)?;
    let tinted = tinted.ok_or("missing edited lights")?;
    assert_eq!(tinted[0].source, lights[0].source);
    assert_eq!(tinted[0].radiance, [0.0, lights[0].radiance[1] * 0.5, 0.0]);
    assert!(!tinted[0].casts_shadow);
    assert_eq!(&tinted[1..], &lights[1..]);
    assert_ne!(&edited.rgba[..view_bytes], &original.rgba[..view_bytes]);
    assert!(new_uploads > initial_uploads);

    // The numeric selector addresses the source node, independently of the
    // other punctual lights and the original animated placement.
    app.set_light_node("#2".into());
    app.set_light_enabled(false);
    dynamic.set("light-node", Value::String("#2".into()))?;
    dynamic.set("light-enabled", Value::Bool(false))?;
    let (_, muted, _, _) = render(base)?;
    assert_eq!(muted.as_deref(), Some(&[lights[0], lights[2]][..]));
    let (_, muted_animation, _, _) = render(View { time: 2.0, ..base })?;
    assert_ne!(
        muted_animation.ok_or("missing animated muted lights")?[0].source,
        lights[0].source
    );

    app.set_light_node("/Nonuniform parent/Moving light".into());
    dynamic.set(
        "light-node",
        Value::String("/Nonuniform parent/Moving light".into()),
    )?;
    let (_, path, _, _) = render(base)?;
    assert_eq!(path.as_deref(), Some(&lights[1..]));

    app.set_light_node("Nonuniform parent".into());
    dynamic.set("light-node", Value::String("Nonuniform parent".into()))?;
    assert_eq!(render(base)?.1.as_deref(), Some(lights.as_ref()));

    // A runtime-loaded asset uses the same selector and produces the same lights.
    app.set_light_node("#1".into());
    app.set_runtime_load(true);
    dynamic.set("light-node", Value::String("#1".into()))?;
    dynamic.set("runtime-load", true.into())?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        // The two background imports can complete on different frames, but
        // both scenes continue to use the equivalent embedded asset meanwhile.
        assert_eq!(render(base)?.1.as_deref(), Some(&lights[1..]));
        if app.get_asset_ready() && dynamic.get("asset-ready")? == Value::Bool(true) {
            break;
        }
        if std::time::Instant::now() >= deadline {
            return Err("runtime light rig did not load".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(render(base)?.1.as_deref(), Some(&lights[1..]));
    Ok(())
}

#[test]
fn gltf_uv_transforms_keep_masked_picking_and_normal_lighting_in_sync() -> TestResult {
    use xrack_runtime::scene3d::Point3D;

    const NAME: &str = "examples/puzzle3d/uv_atlas.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let compiled = xrack_compiler::compile_preview(&source, NAME, Default::default())?;
    assert_eq!(
        compiled
            .rust
            .to_string()
            .matches("MeshImage :: from_packed")
            .count(),
        2
    );
    let dynamic = program.create("UvAtlasDemo")?;
    let app = uv_atlas_ui::UvAtlasDemo::new();
    let weak = app.as_weak();
    let mut generated = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut render = |yaw, shadows, screen| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing atlas demo")?;
        app.set_light_yaw(yaw);
        app.set_shadows(shadows);
        app.set_shadow_screen(screen);
        dynamic.set("light-yaw", Value::Float(yaw))?;
        dynamic.set("shadows", Value::Bool(shadows))?;
        dynamic.set("shadow-screen", Value::Bool(screen))?;
        let png = generated.render(&mut renderer)?.to_vec();
        assert!(png.as_slice() == interpreted.render(&mut renderer)?);
        let (view, _) = inspect(&generated)?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(scene)) = view.properties.get("model")
        else {
            return Err("missing UV scene".into());
        };
        let camera = scene
            .camera("eye", [400., 230.])
            .ok_or("missing atlas camera")?;
        Ok((xrack_assets::decode_png(&png)?, camera))
    };
    let (lit_left, camera) = render(-40.0, false, false)?;
    let (lit_right, _) = render(40.0, false, false)?;
    let (shadowed, _) = render(-40.0, true, false)?;
    let sample = |image: &xrack_assets::Raster, point: Point3D| {
        let pixel = camera.project(point).point;
        let index = 4 * (pixel.y.0 as usize * 400 + pixel.x.0 as usize);
        [
            image.rgba[index],
            image.rgba[index + 1],
            image.rgba[index + 2],
        ]
    };
    let background = [0x17, 0x23, 0x33];
    let red = [237, 58, 51];
    let green = [50, 207, 105];
    let blue = [52, 108, 242];
    let quadrants = [[-0.5, 0.5], [0.5, 0.5], [-0.5, -0.5], [0.5, -0.5]];
    for (center, expected) in [
        (-1.35, [red, green, blue, background]),
        (1.35, [background, green, blue, red]),
    ] {
        for ([dx, dy], color) in quadrants.into_iter().zip(expected) {
            let point = Point3D::new(center + dx, 1.2 + dy, 0.0);
            assert_eq!(sample(&lit_left, point), color);
            assert_eq!(sample(&shadowed, point), color);
            let cursor = camera.project(point).point;
            let mut app = weak.upgrade().ok_or("missing atlas demo")?;
            app.set_pointer(cursor);
            dynamic.set("pointer", Value::Point2D(cursor))?;
            let hit = if color == background { "" } else { "atlas" };
            assert_eq!(app.get_picked(), hit);
            assert_eq!(dynamic.get("picked")?, Value::String(hit.into()));
        }
    }

    let matte_left = Point3D::new(-1.35, -1.2, 0.0);
    let matte_right = Point3D::new(1.35, -1.2, 0.0);
    let brightness = [
        [
            sample(&lit_left, matte_left)[0],
            sample(&lit_left, matte_right)[0],
        ],
        [
            sample(&lit_right, matte_left)[0],
            sample(&lit_right, matte_right)[0],
        ],
    ];
    eprintln!("mirrored normal map under opposing lights: {brightness:?}");
    assert!(brightness[0][0].abs_diff(brightness[0][1]) > 25);
    assert_ne!(
        brightness[0][0] > brightness[0][1],
        brightness[1][0] > brightness[1][1]
    );
    let (lit_screen, _) = render(-40.0, false, true)?;
    let (cast_screen, _) = render(-40.0, true, true)?;
    assert!(renderer.scene_shadow_passes() > 0);
    let projected_x = 0.85 + 2.0 * 40.0_f64.to_radians().tan();
    let behind_hole = Point3D::new(projected_x, 1.7, -2.0);
    let behind_blue = Point3D::new(projected_x, 0.7, -2.0);
    let lit = [
        sample(&lit_screen, behind_hole)[0],
        sample(&lit_screen, behind_blue)[0],
    ];
    let cast = [
        sample(&cast_screen, behind_hole)[0],
        sample(&cast_screen, behind_blue)[0],
    ];
    eprintln!("receiver after transformed cutout shadow: {lit:?} → {cast:?}");
    assert!(lit[0].abs_diff(cast[0]) <= 2);
    assert!(lit[1].saturating_sub(cast[1]) > 40);
    Ok(())
}

#[test]
fn gltf_mipmaps_smooth_minified_textures_without_warm_uploads() -> TestResult {
    use xrack_runtime::scene3d::{Point3D, TextureColorSpace, TextureFilter};

    const NAME: &str = "examples/puzzle3d/texture_mips.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, inputs) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    assert!(
        inputs
            .iter()
            .any(|input| input.ends_with("minification-grid.png"))
    );
    let compiled = xrack_compiler::compile_preview(&source, NAME, Default::default())?;
    assert_eq!(
        compiled
            .rust
            .to_string()
            .matches("MeshImage :: from_packed")
            .count(),
        1
    );
    let dynamic = program.create("TextureMipmapDemo")?;
    let app = texture_mips_ui::TextureMipmapDemo::new();
    let weak = app.as_weak();
    let mut generated = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut initial_uploads = None;
    for (distance, yaw) in [(18.0, 0.0), (22.0, 20.0), (25.0, -25.0)] {
        let mut app = weak.upgrade().ok_or("missing generated mipmap demo")?;
        app.set_distance(distance);
        app.set_yaw(yaw);
        dynamic.set("distance", Value::Float(distance))?;
        dynamic.set("yaw", Value::Float(yaw))?;
        let before = renderer.scene_draw_stats();
        let png = generated.render(&mut renderer)?.to_vec();
        let after = renderer.scene_draw_stats();
        assert_eq!(after.color_draws - before.color_draws, 2);
        assert_eq!(after.supersample_resolves, before.supersample_resolves);
        assert!(png.as_slice() == interpreted.render(&mut renderer)?);
        let uploaded = renderer.scene_draw_stats().material_mip_levels_uploaded;
        assert_eq!(uploaded, *initial_uploads.get_or_insert(uploaded));
        assert_eq!(uploaded, 12, "one six-level upload for each backend");

        let camera = SceneCamera::new(yaw, 0.0, distance, [400.0, 200.0]).ok_or("camera")?;
        let frame = xrack_assets::decode_png(&png)?;
        let spread = |x| {
            let center = camera.project(Point3D::new(x, 0.0, 0.0)).point.x.0 as usize;
            let rows = (93..107).flat_map(|y| (center - 7..center + 7).map(move |x| (x, y)));
            rows.map(|(x, y)| frame.rgba[4 * (400 * y + x)])
                .fold((255u8, 0u8), |(min, max), value| {
                    (min.min(value), max.max(value))
                })
        };
        let nearest = spread(-2.05);
        let trilinear = spread(2.05);
        eprintln!(
            "texture minification at {distance}/{yaw}: nearest {nearest:?}, mipmapped {trilinear:?}"
        );
        assert!(nearest.0 < 20 && nearest.1 > 230);
        assert!(trilinear.0 >= 183 && trilinear.1 <= 192);
    }
    for scene in [&generated, &interpreted] {
        let (node, _) = inspect(scene)?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(objects)) = node.properties.get("model")
        else {
            return Err("missing mipmap test objects".into());
        };
        let materials = objects[0].mesh.materials();
        let texture = |index: usize| {
            materials[index]
                .base_texture
                .as_ref()
                .ok_or("missing card texture")
        };
        let source = texture(0)?;
        let mipped = texture(1)?;
        assert_eq!(source.sampling.mip_filter, None);
        assert_eq!(mipped.sampling.mip_filter, Some(TextureFilter::Linear));
        assert!(std::sync::Arc::ptr_eq(&source.image, &mipped.image));
        assert_eq!(
            mipped
                .image
                .prepared_mips(TextureColorSpace::Srgb)
                .map(<[u8]>::len),
            Some(10_668)
        );
        assert!(
            mipped
                .image
                .prepared_mips(TextureColorSpace::Linear)
                .is_none()
        );
    }
    Ok(())
}

#[test]
fn quantized_gltf_matches_float_geometry_skinning_and_uv_morphs() -> TestResult {
    use quantized_mesh_ui::QuantizedMeshDemo;

    const SOURCE: &str = "examples/puzzle3d/quantized_mesh.xr";
    let source = std::fs::read_to_string(SOURCE)?;
    let prepared = xrack_compiler::prepare_preview(&source, SOURCE, Default::default())?;
    let (program, inputs) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        SOURCE,
        None,
    )?;
    for file in ["models/quantized-cards.gltf", "models/float-cards.gltf"] {
        assert!(inputs.iter().any(|path| path.ends_with(file)));
    }
    let app = QuantizedMeshDemo::new();
    let weak = app.as_weak();
    let dynamic = program.create("QuantizedMeshDemo")?;
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(xrack_renderer_wgpu::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut app = weak.upgrade().ok_or("missing quantization demo")?;
    let mut draw = |app: &mut QuantizedMeshDemo, quantized: bool, weight: f64| -> TestResult<_> {
        app.set_quantized(quantized);
        app.set_weight(weight);
        dynamic.set("quantized", Value::Bool(quantized))?;
        dynamic.set("weight", Value::Float(weight))?;
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(
            png == interpreted.render(&mut preview_gpu)?,
            "quantized={quantized}, weight={weight}"
        );
        let hit = app.get_picked();
        assert_eq!(Value::Hit3D(hit.clone()), dynamic.get("picked")?);
        assert!(hit.valid && hit.object_id == "cards", "{hit:?}");
        Ok((png, hit))
    };

    let mut before = None;
    for weight in [0.0, 1.0] {
        let (quantized, quantized_hit) = draw(&mut app, true, weight)?;
        let (float, float_hit) = draw(&mut app, false, weight)?;
        assert!(
            quantized == float,
            "quantized and float renderings differ at weight={weight}"
        );
        assert_eq!(quantized_hit.position, float_hit.position);
        assert!((quantized_hit.u / 128.0 - float_hit.u).abs() < 1e-6);
        let expected = if weight == 0.0 {
            0.5
        } else {
            0.5 + 0.25 * (5.0 / 13.0)
        };
        assert!(
            (float_hit.u - expected).abs() < 1e-6,
            "expected morphed UV={expected}, hit={float_hit:?}"
        );
        assert!(before.as_ref().is_none_or(|old| *old != float));
        before = Some(float);
    }
    Ok(())
}

#[test]
fn gltf_point_line_shading_uses_the_available_normal_frame_in_both_backends() -> TestResult {
    use point_line_lighting_ui::PointLineLightingDemo;
    use xrack_runtime::scene3d::{MeshLighting, MeshTopology};

    const SOURCE: &str = "examples/puzzle3d/point_line_lighting.xr";
    let source = std::fs::read_to_string(SOURCE)?;
    let prepared = xrack_compiler::prepare_preview(&source, SOURCE, Default::default())?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        SOURCE,
        None,
    )?;
    let app = PointLineLightingDemo::new();
    let weak = app.as_weak();
    let dynamic = program.create("PointLineLightingDemo")?;
    let mut generated = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(xrack_renderer_wgpu::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut app = weak
        .upgrade()
        .ok_or("missing point and line lighting demo")?;
    let mut draw = || -> TestResult<_> {
        let png = generated.render(&mut gpu)?.to_vec();
        assert_eq!(png, interpreted.render(&mut preview_gpu)?);
        let image = xrack_assets::decode_png(&png)?;
        assert_eq!(image.size, [160, 120]);
        let pixels = image.rgba.as_chunks::<4>().0;
        let colors = [[36, 9], [80, 30], [80, 60], [80, 90]].map(|[x, y]| {
            ((y - 2)..=(y + 2))
                .flat_map(|row| (x - 2..=x + 2).map(move |column| [column, row]))
                .map(|[column, row]| pixels[row * image.size[0] as usize + column])
                .max_by_key(|pixel| pixel[0])
                .unwrap_or_default()
        });
        Ok(colors)
    };
    let dark = draw()?;
    app.set_light_on(true);
    dynamic.set("light-on", Value::Bool(true))?;
    let lit = draw()?;
    assert_eq!(
        dark[0], dark[1],
        "point and line use the same base and emission"
    );
    assert_eq!(
        &dark[..2],
        &lit[..2],
        "unlit point and line ignore the scene light"
    );
    for (actual, expected) in dark[0][..3].iter().copied().zip([124_u8, 118, 111]) {
        assert!(
            actual.abs_diff(expected) <= 3,
            "linear base × COLOR_0 + textured emission: {dark:?}"
        );
    }
    assert_eq!(dark[2], dark[3]);
    assert!(
        lit[2][0] > dark[2][0] + 35,
        "vertex normal responds to light: dark={dark:?}, lit={lit:?}"
    );
    let normal_response = lit[2][0].abs_diff(dark[2][0]);
    let mapped_response = lit[3][0].abs_diff(dark[3][0]);
    assert!(
        3 * u16::from(mapped_response) < u16::from(normal_response),
        "the normal texture turns the line away from the +Z light: dark={dark:?}, lit={lit:?}"
    );

    app.set_side_light(true);
    dynamic.set("side-light", Value::Bool(true))?;
    let side = draw()?;
    assert_eq!(&side[..2], &dark[..2]);
    assert!(
        side[3][0] > side[2][0] + 35,
        "the tangent-mapped line responds to the +X light: {side:?}"
    );

    for scene in [&generated, &interpreted] {
        let (view, _) = inspect(scene)?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model")
        else {
            return Err("missing point and line scene".into());
        };
        let mesh = &model
            .iter()
            .find(|object| object.id == "asset")
            .ok_or("missing glTF asset")?
            .mesh;
        assert_eq!(mesh.material_slots().len(), 1);
        assert_eq!(
            mesh.parts()
                .iter()
                .map(|part| (part.topology, part.lighting, part.material))
                .collect::<Vec<_>>(),
            [
                (MeshTopology::Points, MeshLighting::BaseAndEmission, 0),
                (MeshTopology::Lines, MeshLighting::BaseAndEmission, 0),
                (MeshTopology::Lines, MeshLighting::VertexNormal, 0),
                (MeshTopology::Lines, MeshLighting::Material, 0),
            ]
        );
        assert_eq!(mesh.tangents()[..6], [[0; 4]; 6]);
        assert_eq!(mesh.tangents()[6..], [[32767, 0, 0, 32767]; 2]);
    }
    Ok(())
}

#[test]
fn mixed_gltf_primitives_render_in_both_backends_and_keep_triangle_queries() -> TestResult {
    use primitive_modes_ui::PrimitiveModesDemo;
    use xrack_runtime::scene3d::MeshTopology;

    const SOURCE: &str = "examples/puzzle3d/primitive_modes.xr";
    let source = std::fs::read_to_string(SOURCE)?;
    let prepared = xrack_compiler::prepare_preview(&source, SOURCE, Default::default())?;
    let (program, inputs) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        SOURCE,
        None,
    )?;
    assert!(
        inputs
            .iter()
            .any(|path| path.ends_with("models/primitive-modes.gltf"))
    );
    let app = PrimitiveModesDemo::new();
    let weak = app.as_weak();
    let dynamic = program.create("PrimitiveModesDemo")?;
    let mut generated = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut aot_gpu, mut interpreter_gpu) = (renderer()?, renderer()?);

    let fill = generated.render(&mut aot_gpu)?.to_vec();
    assert_eq!(fill, interpreted.render(&mut interpreter_gpu)?);
    for scene in [&generated, &interpreted] {
        let (view, _) = inspect(scene)?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(objects)) = view.properties.get("model")
        else {
            return Err("missing mixed glTF scene".into());
        };
        let mesh = &objects
            .iter()
            .find(|object| object.id == "mixed")
            .ok_or("missing mixed mesh")?
            .mesh;
        assert_eq!(
            mesh.parts()
                .iter()
                .map(|part| (part.topology, part.vertices.clone()))
                .collect::<Vec<_>>(),
            [
                (MeshTopology::Points, 0..2),
                (MeshTopology::Triangles, 2..5),
                (MeshTopology::Lines, 5..83),
            ]
        );
        let vertices = mesh.vertices();
        assert_eq!(vertices[0].position, [-1.2, 1.22, 0.0]);
        assert_eq!(vertices[1].position, [-1.6, 1.22, 0.0]);
        let point = |index: usize| vertices[index].position;
        assert_eq!(
            [
                point(73),
                point(74),
                point(75),
                point(76),
                point(77),
                point(78)
            ],
            [
                [0.75, 0.35, 0.0],
                [1.6, 1.15, 0.0],
                [1.6, 1.15, 0.0],
                [1.6, 0.35, 0.0],
                [1.6, 0.35, 0.0],
                [0.75, 0.35, 0.0],
            ]
        );
        assert_eq!(point(80), point(81));
        assert!(
            mesh.draw_indices().is_some(),
            "mixed geometry retains compact GPU indices"
        );
    }
    let mut app = weak.upgrade().ok_or("missing generated scene")?;
    let triangle = app.get_triangle();
    assert!(triangle.valid && triangle.object_id == "mixed");
    assert!(!app.get_line().valid);
    assert_eq!(dynamic.get("triangle")?, Value::Hit3D(triangle));
    assert_eq!(dynamic.get("line")?, Value::Hit3D(app.get_line()));

    let coverage = |image: &xrack_assets::Raster| {
        let mut counts = [0; 3];
        for pixel in image.rgba.chunks_exact(4) {
            let [r, g, b, _] = pixel else {
                continue;
            };
            counts[0] += usize::from(*r > 220 && *b > 220 && *g < 40);
            counts[1] += usize::from(*r > 220 && *g < 40 && *b < 40);
            counts[2] += usize::from(*g > 220 && *r < 40 && *b < 40);
        }
        counts
    };
    let [points, triangle, lines] = coverage(&xrack_assets::decode_png(&fill)?);
    assert_eq!(points, 2);
    assert!(
        triangle > 500 && lines > 100,
        "triangle={triangle}, lines={lines}"
    );
    app.set_wireframe(true);
    dynamic.set("wireframe", Value::Bool(true))?;
    let wire = generated.render(&mut aot_gpu)?.to_vec();
    assert_eq!(wire, interpreted.render(&mut interpreter_gpu)?);
    let [wire_points, wire_triangle, wire_lines] = coverage(&xrack_assets::decode_png(&wire)?);
    assert_eq!((wire_points, wire_lines), (points, lines));
    assert!(
        wire_triangle > 0 && wire_triangle * 2 < triangle,
        "wire triangle={wire_triangle}"
    );

    app.set_temporal(true);
    dynamic.set("temporal", Value::Bool(true))?;
    let _ = generated.render(&mut aot_gpu)?;
    let _ = interpreted.render(&mut interpreter_gpu)?;
    let before = aot_gpu.scene_draw_stats().motion_vector_draws;
    app.set_offset(0.15);
    dynamic.set("offset", Value::Float(0.15))?;
    let moved = generated.render(&mut aot_gpu)?;
    assert_eq!(moved, interpreted.render(&mut interpreter_gpu)?);
    assert!(aot_gpu.scene_draw_stats().motion_vector_draws >= before + 3);
    Ok(())
}

#[test]
fn motion_vectors_track_gltf_skin_and_morph_poses() -> TestResult {
    use scene3d_model_ui::{MorphScene, SkinnedScene};
    use xrack_layout::Interaction;

    const NAME: &str = "tests/scene3d/scene3d_model.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("../scene3d_model.xr"),
        NAME,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let mut gpu = renderer()?;
    let mut preview_gpu = renderer()?;
    let input = Interaction::default();

    fn configure_view(node: &mut Node, wireframe: bool) -> bool {
        if node.kind == ItemKind::SceneView3D {
            node.write_input("temporal-aa", true);
            node.write_input("temporal-aa-mode", "motion-vectors");
            node.write_input("debug-wireframe", wireframe);
            return true;
        }
        node.children_mut()
            .iter_mut()
            .any(|child| configure_view(child, wireframe))
    }
    let mut draw = |scope,
                    mut aot: Node,
                    mut interpreted: Node,
                    (history, wireframe),
                    [width, height]: [u32; 2]|
     -> TestResult<_> {
        assert!(configure_view(&mut aot, wireframe));
        assert!(configure_view(&mut interpreted, wireframe));
        gpu.set_scene_observation(scope, false);
        preview_gpu.set_scene_observation(scope, false);
        let before = gpu.scene_draw_stats();
        let rendered = gpu.snapshot(&aot, width, height, 1.0, &input)?;
        let dynamic = preview_gpu.snapshot(&interpreted, width, height, 1.0, &input)?;
        assert!(rendered.rgba == dynamic.rgba);
        let after = gpu.scene_draw_stats();
        assert!(after.motion_vector_draws > before.motion_vector_draws);
        assert_eq!(
            after.temporal_reprojections - before.temporal_reprojections,
            u64::from(history)
        );
        Ok(rendered.rgba)
    };

    let mut skinned = SkinnedScene::new();
    let dynamic_skin = program.create("SkinnedScene")?;
    let rest = draw(
        1,
        skinned.render(),
        dynamic_skin.render(),
        (false, false),
        [200, 200],
    )?;
    skinned.set_time(1.0);
    dynamic_skin.set("time", Value::Float(1.0))?;
    let posed = draw(
        1,
        skinned.render(),
        dynamic_skin.render(),
        (true, false),
        [200, 200],
    )?;
    assert!(rest != posed);

    let mut morph = MorphScene::new();
    let dynamic_morph = program.create("MorphScene")?;
    morph.set_clip("Morph".into());
    dynamic_morph.set("clip", Value::String("Morph".into()))?;
    let rest = draw(
        2,
        morph.render(),
        dynamic_morph.render(),
        (false, false),
        [200, 200],
    )?;
    morph.set_time(0.5);
    dynamic_morph.set("time", Value::Float(0.5))?;
    let posed = draw(
        2,
        morph.render(),
        dynamic_morph.render(),
        (true, false),
        [200, 200],
    )?;
    assert!(rest != posed);

    const LOD: &str = "examples/puzzle3d/lod.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(LOD)?, LOD, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, LOD, None)?;
    let mut combined = lod_ui::LodDemo::new();
    let dynamic = program.create("LodDemo")?;
    combined.set_automatic(true);
    combined.set_deformation(true);
    dynamic.set("automatic", Value::Bool(true))?;
    dynamic.set("deformation", Value::Bool(true))?;
    combined.set_shadows(true);
    dynamic.set("shadows", Value::Bool(true))?;
    let rest = draw(
        3,
        combined.render(),
        dynamic.render(),
        (false, false),
        [480, 280],
    )?;
    combined.set_time(0.65);
    dynamic.set("time", Value::Float(0.65))?;
    let moved = draw(
        3,
        combined.render(),
        dynamic.render(),
        (true, false),
        [480, 280],
    )?;
    assert!(rest != moved);

    combined.set_full_detail(true);
    dynamic.set("full-detail", Value::Bool(true))?;
    let wire = draw(
        5,
        combined.render(),
        dynamic.render(),
        (false, true),
        [480, 280],
    )?;
    combined.set_time(0.0);
    dynamic.set("time", Value::Float(0.0))?;
    let wire_rest = draw(
        5,
        combined.render(),
        dynamic.render(),
        (true, true),
        [480, 280],
    )?;
    assert!(
        wire != wire_rest,
        "animated edges follow the same skin and morph pose"
    );

    const GLASS: &str = "examples/puzzle3d/transmission.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(GLASS)?,
        GLASS,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, GLASS, None)?;
    let mut glass = transmission_ui::TransmissionDemo::new();
    let dynamic = program.create("TransmissionDemo")?;
    glass.set_overlay(true);
    glass.set_optical_overlay(true);
    dynamic.set("overlay", Value::Bool(true))?;
    dynamic.set("optical-overlay", Value::Bool(true))?;
    let _ = draw(
        4,
        glass.render(),
        dynamic.render(),
        (false, false),
        [480, 294],
    )?;
    let _ = draw(
        4,
        glass.render(),
        dynamic.render(),
        (true, false),
        [480, 294],
    )?;
    Ok(())
}

#[test]
fn gltf_material_variants_keep_rendering_and_picking_in_sync() -> TestResult {
    use material_variants_ui::MaterialVariantsDemo;

    const NAME: &str = "examples/puzzle3d/material_variants.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("MaterialVariantsDemo")?;
    let app = MaterialVariantsDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreter = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut preview_gpu) = (renderer()?, renderer()?);
    struct Frame {
        pixels: [[u8; 4]; 3],
        pick: String,
        counters: [u64; 3],
    }
    let mut render = |variant: &str, recolor: bool| -> TestResult<Frame> {
        let mut app = weak.upgrade().ok_or("missing material variant demo")?;
        app.set_variant(variant.into());
        app.set_recolor(recolor);
        dynamic.set("variant", Value::String(variant.into()))?;
        dynamic.set("recolor", Value::Bool(recolor))?;
        let png = aot.render(&mut gpu)?.to_vec();
        assert_eq!(png, interpreter.render(&mut preview_gpu)?, "{variant}");
        let pick = app.get_shell_hit();
        assert_eq!(dynamic.get("shell-hit")?, Value::String(pick.clone()));
        let counters = |renderer: &Renderer| {
            [
                renderer.scene_mesh_uploads(),
                renderer.scene_instance_uploads(),
                renderer.scene_shadow_passes(),
            ]
        };
        assert_eq!(counters(&gpu), counters(&preview_gpu));
        let raster = xrack_assets::decode_png(&png)?;
        let pixels = raster.rgba.as_chunks::<4>().0;
        Ok(Frame {
            pixels: [183, 317, 451].map(|x| pixels[162 * 634 + x]),
            pick,
            counters: counters(&gpu),
        })
    };

    let default = render("", false)?;
    assert_eq!(default.pick, "model");
    assert!(default.counters[2] > 0);
    for selector in ["unknown", "Unmapped", "#4", "#100"] {
        assert_eq!(
            render(selector, false)?.pixels,
            default.pixels,
            "{selector}"
        );
    }
    let copper = render("Copper", false)?;
    assert_ne!(copper.pixels[0], default.pixels[0]);
    assert_eq!(copper.pixels[1..], default.pixels[1..]);
    assert_eq!(copper.counters, default.counters);
    assert_eq!(render("#0", false)?.pixels, copper.pixels);

    let recolored = render("#0", true)?;
    assert_ne!(recolored.pixels[0], copper.pixels[0]);
    assert_eq!(recolored.pixels[1..], copper.pixels[1..]);
    assert_eq!(recolored.counters, copper.counters);

    let cutout = render("Cutout", false)?;
    assert_eq!(cutout.pick, "wall");
    assert_eq!(cutout.pixels[1..], copper.pixels[1..]);
    assert_eq!(cutout.counters[..2], copper.counters[..2]);
    assert!(cutout.counters[2] > copper.counters[2]);

    let uv0 = render("UV0", false)?;
    let uv1 = render("UV1", false)?;
    assert_eq!(uv0.pick, "model");
    assert_eq!(uv1.pick, "model");
    assert!(uv0.pixels[0][1] > uv0.pixels[0][2]);
    assert!(uv1.pixels[0][2] > uv1.pixels[0][1]);
    assert_eq!(uv0.pixels[1..], uv1.pixels[1..]);
    assert_eq!(
        uv0.counters[0], cutout.counters[0],
        "the source mesh retains TEXCOORD_0"
    );
    assert_eq!(
        uv1.counters[0], uv0.counters[0],
        "changing the base UV slot preserves the vertex streams"
    );
    assert_eq!(render("UV0", false)?.counters[0], uv1.counters[0]);
    Ok(())
}

#[test]
fn gltf_gpu_instancing_shares_meshes_and_keeps_animation_picking_and_culling_in_sync() -> TestResult
{
    use gpu_instancing_ui::GpuInstancingDemo;

    const NAME: &str = "examples/puzzle3d/gpu_instancing.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("GpuInstancingDemo")?;
    let generated = GpuInstancingDemo::new();
    let weak = generated.as_weak();
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut preview_gpu) = (renderer()?, renderer()?);
    let mut render = |time, blue| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing GPU instancing demo")?;
        app.set_time(time);
        app.set_blue(blue);
        dynamic.set("time", Value::Float(time))?;
        dynamic.set("blue", Value::Bool(blue))?;
        let before = gpu.scene_draw_stats();
        let png = aot.render(&mut gpu)?.to_vec();
        let after = gpu.scene_draw_stats();
        assert_eq!(png.as_slice(), interpreted.render(&mut preview_gpu)?);
        let expected = if time == 0.0 { "triangles" } else { "" };
        assert_eq!(app.get_left_hit(), expected);
        assert_eq!(dynamic.get("left-hit")?, Value::String(expected.into()));
        let [node, instance] = if time == 0.0 { [1, 0] } else { [-1, -1] };
        assert_eq!(app.get_left_node(), node);
        assert_eq!(app.get_left_instance(), instance);
        assert_eq!(dynamic.get("left-node")?, Value::Int(node));
        assert_eq!(dynamic.get("left-instance")?, Value::Int(instance));
        assert!(
            app.get_base_hit().is_empty(),
            "the source mesh has no extra draw"
        );
        assert_eq!(dynamic.get("base-hit")?, Value::String(String::new()));
        let (view, _) = inspect(&aot)?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model")
        else {
            return Err("missing instanced model".into());
        };
        assert_eq!(model.len(), 33);
        assert_eq!(model[0].imported_placement(), Some((1, Some(0))));
        assert_eq!(model[31].imported_placement(), Some((1, Some(31))));
        assert_eq!(model[32].imported_placement(), Some((2, None)));
        let position = |index: usize| model[index].transform_rows().map(|row| row[3]);
        assert_eq!(position(0), [-2.0 + time as f32, 0.0, 0.0]);
        assert_eq!(position(32), [1.0 + time as f32, 1.0, 0.0]);
        let rot = model[1].transform_rows();
        assert!(rot[0][0].abs() < 0.001 && (rot[0][1] + 2.0).abs() < 0.001);
        assert_eq!(
            model[3].transform_rows()[1][1],
            2.0,
            "sparse instance scale"
        );
        let (Mesh3D::Imported(first), Mesh3D::Imported(next)) = (&model[0].mesh, &model[1].mesh)
        else {
            return Err("missing imported triangle mesh".into());
        };
        assert!(
            std::sync::Arc::ptr_eq(first, next),
            "instances share the styled mesh"
        );
        assert_eq!(model[0].mesh.vertices().len(), 3);

        let draws = after.color_draws - before.color_draws;
        assert!(
            (1..=2).contains(&draws),
            "shared mesh batched into {draws} draws"
        );
        assert_eq!(after.color_instances - before.color_instances, 4);
        assert_eq!(after.culled_instances - before.culled_instances, 29);
        Ok((png, gpu.scene_mesh_uploads()))
    };

    let (original, uploads) = render(0.0, false)?;
    let (moved, moved_uploads) = render(1.0, false)?;
    assert_ne!(original, moved);
    assert_eq!(uploads, moved_uploads);
    let (blue, blue_uploads) = render(1.0, true)?;
    assert_ne!(moved, blue);
    assert_eq!(moved_uploads, blue_uploads);
    let mut app = weak.upgrade().ok_or("missing GPU instancing demo")?;
    app.set_time(0.0);
    app.set_cull(false);
    dynamic.set("time", 0.0_f64.into())?;
    dynamic.set("cull", false.into())?;
    let png = aot.render(&mut gpu)?.to_vec();
    assert_eq!(png, interpreted.render(&mut preview_gpu)?);
    let resident = gpu.scene_draw_stats();
    for (start, count, visible) in [
        (1, 2, 1_u32..3),
        (30, -1, 30..32),
        (1, 0, 1..1),
        (i64::MAX, -1, 32..32),
        (0, 2, 0..2),
        (0, -1, 0..32),
    ] {
        app.set_start_index(start);
        app.set_count_limit(count);
        dynamic.set("start-index", start.into())?;
        dynamic.set("count-limit", count.into())?;
        let before = gpu.scene_draw_stats();
        let png = aot.render(&mut gpu)?.to_vec();
        assert_eq!(png, interpreted.render(&mut preview_gpu)?);
        let (view, _) = inspect(&aot)?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model")
        else {
            return Err("missing glTF instance range".into());
        };
        assert_eq!(model.len(), visible.len() + 1);
        let slots: Vec<_> = model[..visible.len()]
            .iter()
            .map(|object| object.imported_placement())
            .collect();
        assert_eq!(
            slots,
            visible
                .clone()
                .map(|index| Some((1, Some(index))))
                .collect::<Vec<_>>()
        );
        assert_eq!(model[visible.len()].imported_placement(), Some((2, None)));
        let hit = if visible.contains(&0) {
            "triangles"
        } else {
            ""
        };
        assert_eq!(app.get_left_hit(), hit);
        assert_eq!(dynamic.get("left-hit")?, Value::String(hit.into()));
        let after = gpu.scene_draw_stats();
        assert_eq!(
            after.color_instances - before.color_instances,
            (visible.len() + 1) as u64
        );
        assert_eq!(
            after.instance_upload_bytes, resident.instance_upload_bytes,
            "start {start}, count {count}, previous uploads {}",
            before.instance_upload_bytes
        );
        assert_eq!(
            after.instance_buffer_allocations,
            resident.instance_buffer_allocations
        );
    }
    Ok(())
}

#[test]
fn gltf_instance_channels_survive_culling_and_apply_row_overrides() -> TestResult {
    use gltf_instance_data_ui::GltfInstanceDataDemo;
    use xrack_runtime::{Color, Length, Point2D, Point3D, Vector3D};

    const NAME: &str = "examples/puzzle3d/gltf_instance_data.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("GltfInstanceDataDemo")?;
    let generated = GltfInstanceDataDemo::new();
    let weak = generated.as_weak();
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut preview_gpu) = (renderer()?, renderer()?);
    let mut frame = |shift, tinted, query_x, indexed| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing glTF instance data demo")?;
        let point = Point2D::new(Length(query_x), Length(130.0));
        app.set_shift(shift);
        app.set_tinted(tinted);
        app.set_indexed(indexed);
        app.set_pointer(point);
        for (name, value) in [
            ("shift", Value::Float(shift)),
            ("tinted", Value::Bool(tinted)),
            ("indexed", Value::Bool(indexed)),
            ("pointer", Value::Point2D(point)),
        ] {
            dynamic.set(name, value)?;
        }
        let before = gpu.scene_draw_stats();
        let image = aot.render(&mut gpu)?.to_vec();
        assert_eq!(image, interpreted.render(&mut preview_gpu)?);
        let after = gpu.scene_draw_stats();
        assert_eq!(after.color_draws - before.color_draws, 2);
        assert_eq!(after.color_instances - before.color_instances, 8);
        assert_eq!(after.culled_instances - before.culled_instances, 2);

        let hit = app.get_result();
        assert_eq!(dynamic.get("result")?, Value::Hit3D(hit.clone()));
        let selected = app.get_selected();
        for (property, instance) in [
            ("selected", selected.clone()),
            ("primary-placement", app.get_primary_placement()),
            ("orbit-placement", app.get_orbit_placement()),
        ] {
            assert_eq!(dynamic.get(property)?, Value::Instance3D(instance.clone()));
            assert_eq!(instance, selected);
        }
        assert_eq!(selected.valid, hit.valid);
        if selected.valid {
            assert_eq!(
                (
                    &*selected.object_id,
                    selected.row_index,
                    selected.mesh_node_index,
                    selected.instance_index
                ),
                ("tiles", 1, 0, 2)
            );
            assert_eq!(selected.origin, Point3D::new(shift, 0.0, 0.0));
            assert_eq!(selected.axis_x, Vector3D::new(1.0, 0.0, 0.0));
            assert_eq!(selected.axis_y, Vector3D::new(0.0, 1.0, 0.0));
            assert_eq!(selected.axis_z, Vector3D::new(0.0, 0.0, 1.0));
            assert_eq!(selected.color, Color(0x00ff00ff));
            assert_eq!(
                [
                    selected.data_x,
                    selected.data_y,
                    selected.data_z,
                    selected.data_w
                ],
                [0.5, 1.0, 0.25, f64::from(0.8f32)]
            );
        } else {
            assert_eq!(selected.instance_index, -1);
        }
        let (view, _) = inspect(&aot)?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model")
        else {
            return Err("missing glTF instance data model".into());
        };
        assert_eq!(model.len(), 5);
        let offscreen =
            model.instance_camera("eye", Point2D::new(Length(348.0), Length(260.0)), [1, 0, 1]);
        assert!(offscreen.valid, "unchanged by viewport culling");
        assert_eq!(offscreen.data_x, 8.0);
        assert_eq!(model[0].imported_placement(), Some((0, Some(0))));
        assert_eq!(model[2].imported_placement(), Some((0, Some(2))));
        assert_eq!(model[0].instance_data(), [0.0, 0.25, -0.5, 0.0]);
        assert_eq!(model[1].instance_data(), [8.0, 0.0, 0.0, 0.0]);
        assert_eq!(model[2].instance_data(), [0.5, 1.0, 0.25, 0.8]);
        assert_eq!(model[4].color.0 as u8, 0);
        assert_eq!(model[2].color, Color(0x00ff00ff));
        let red = if tinted { 0x5d0000ff } else { 0xbc0000ff };
        assert_eq!(model[0].color, Color(red));
        let (Mesh3D::Imported(first), Mesh3D::Imported(last)) = (&model[0].mesh, &model[4].mesh)
        else {
            return Err("missing instanced geometry".into());
        };
        assert!(std::sync::Arc::ptr_eq(first, last));
        Ok((
            xrack_assets::decode_png(&image)?,
            hit,
            gpu.scene_mesh_uploads(),
            selected,
        ))
    };
    let pixel = |image: &xrack_assets::Raster, x, y| -> [u8; 3] {
        let offset = 4 * (y * image.size[0] as usize + x);
        std::array::from_fn(|channel| image.rgba[offset + channel])
    };

    let (original, hit, uploads, frozen) = frame(0.0, false, 174.0, false)?;
    assert_eq!(
        (hit.row_index, hit.mesh_node_index, hit.instance_index),
        (1, 0, 2)
    );
    let background = pixel(&original, 25, 65);
    assert_eq!(pixel(&original, 66, 166), [188, 0, 0]);
    assert_eq!(pixel(&original, 414, 166), [188, 0, 0]);
    assert_eq!(pixel(&original, 186, 166), background);
    assert_eq!(pixel(&original, 186, 134), [0, 225, 0]);
    assert_eq!(pixel(&original, 534, 166), [0, 255, 0]);
    assert_eq!(pixel(&original, 306, 166), [0, 0, 188]);
    assert_eq!(pixel(&original, 654, 166), [0, 0, 255]);
    assert_eq!(pixel(&original, 246, 166), background);

    let (_, masked, _, _) = frame(0.0, false, 234.0, false)?;
    assert!(!masked.valid, "zero imported alpha fails the visible mask");
    let (shifted, moved, reused, current) = frame(1.0, true, 214.0, false)?;
    assert_eq!(moved.instance_index, 2);
    assert_eq!(uploads, reused);
    assert_eq!(frozen.origin.x, 0.0);
    assert_eq!(current.origin.x, 1.0);
    assert_eq!(pixel(&shifted, 106, 166), [93, 0, 0]);
    assert_eq!(pixel(&shifted, 226, 134), [0, 225, 0]);
    let (indexed, hit, _, _) = frame(0.0, false, 174.0, true)?;
    assert_eq!(hit.instance_index, 2);
    assert_eq!(pixel(&indexed, 186, 106), [188, 0, 0]);
    assert_eq!(pixel(&indexed, 306, 118), [225, 0, 255]);
    let [red, green, blue] = pixel(&indexed, 66, 214);
    assert_eq!([red, blue], [0, 0]);
    assert!(
        green > 220,
        "vertex input needs the instance's world translation"
    );
    assert_eq!(pixel(&indexed, 66, 166), background);
    Ok(())
}

#[test]
fn picking_preserves_and_requeries_distinct_gltf_instance_addresses() -> TestResult {
    use instance_picking_ui::InstancePickingDemo;
    use xrack_runtime::{Hit3D, Point2D};

    const NAME: &str = "examples/puzzle3d/instance_picking.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("InstancePickingDemo")?;
    let generated = InstancePickingDemo::new();
    let weak = generated.as_weak();
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut preview_gpu) = (renderer()?, renderer()?);
    #[derive(Clone, Copy)]
    struct State {
        address: [i64; 3],
        mask: i64,
        near: f64,
        distance_limit: f64,
        covered: bool,
        pickable: bool,
        x: f64,
    }
    let default = State {
        address: [1, 2, 1],
        mask: 3,
        near: 0.1,
        distance_limit: -1.0,
        covered: false,
        pickable: true,
        x: 320.0,
    };
    let mut render = |state: State| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing instance picking demo")?;
        let [row, node, instance] = state.address;
        let pointer = Point2D::new(xrack_runtime::Length(state.x), xrack_runtime::Length(160.0));
        app.set_target_row(row);
        app.set_target_node(node);
        app.set_target_instance(instance);
        app.set_mask(state.mask);
        app.set_near(state.near);
        app.set_distance_limit(state.distance_limit);
        app.set_covered(state.covered);
        app.set_pickable(state.pickable);
        app.set_pointer(pointer);
        for (key, value) in [
            ("target-row", Value::Int(row)),
            ("target-node", Value::Int(node)),
            ("target-instance", Value::Int(instance)),
            ("mask", Value::Int(state.mask)),
            ("near", Value::Float(state.near)),
            ("distance-limit", Value::Float(state.distance_limit)),
            ("covered", Value::Bool(state.covered)),
            ("pickable", Value::Bool(state.pickable)),
            ("pointer", Value::Point2D(pointer)),
        ] {
            dynamic.set(key, value)?;
        }
        let png = aot.render(&mut gpu)?.to_vec();
        assert_eq!(png, interpreted.render(&mut preview_gpu)?);
        let lists = [app.get_hits(), app.get_ray_hits(), app.get_selected_hits()];
        for (name, list) in ["hits", "ray-hits", "selected-hits"]
            .into_iter()
            .zip(&lists)
        {
            let Value::Hit3DList(other) = dynamic.get(name)? else {
                return Err(format!("missing interpreted list {name}").into());
            };
            assert_eq!(list, &other.snapshot());
        }
        let exact = [
            app.get_exact(),
            app.get_world_exact(),
            app.get_orbit_exact(),
        ];
        for (name, hit) in ["exact", "world-exact", "orbit-exact"]
            .into_iter()
            .zip(&exact)
        {
            assert_eq!(dynamic.get(name)?, Value::Hit3D(hit.clone()));
        }
        let nearest = app.get_nearest();
        assert_eq!(lists[0].first().cloned().unwrap_or_default(), nearest);
        assert_eq!(dynamic.get("nearest")?, Value::Hit3D(nearest));
        Ok((lists, exact))
    };
    let address = |hit: &Hit3D| [hit.row_index, hit.mesh_node_index, hit.instance_index];
    let addresses = |hits: &[Hit3D]| hits.iter().map(address).collect::<Vec<_>>();
    let expected = [[1, 2, 0], [1, 2, 1], [1, 0, 0], [1, 4, -1]];
    let (hits, exact) = render(default)?;
    for list in &hits {
        assert_eq!(addresses(list), expected);
        assert!(
            list.windows(2)
                .all(|pair| pair[0].distance < pair[1].distance)
        );
    }
    assert_eq!(exact[0], hits[0][1]);
    assert_eq!(exact[1], hits[1][1]);
    assert!(
        exact
            .iter()
            .all(|hit| hit.valid && address(hit) == default.address)
    );

    let (hits, exact) = render(State {
        distance_limit: 8.0,
        ..default
    })?;
    assert_eq!(addresses(&hits[0]), expected[..1]);
    assert_eq!(addresses(&hits[2]), expected[..1]);
    assert_eq!(addresses(&hits[1]), expected);
    assert!(!exact[0].valid && exact[1].valid && !exact[2].valid);
    let (hits, _) = render(State {
        distance_limit: 8.0,
        address: [1, 2, 2],
        x: 528.0,
        ..default
    })?;
    assert!(hits[0].is_empty(), "distance includes the lateral offset");

    let rear = [1, 0, 0];
    let (hits, exact) = render(State {
        address: rear,
        covered: true,
        ..default
    })?;
    assert_eq!(hits[0][0].object_id, "cover");
    assert_eq!(addresses(&hits[0][1..]), expected);
    assert_eq!(addresses(&hits[2]), expected);
    assert!(exact.iter().all(|hit| hit.valid && address(hit) == rear));

    let (hits, exact) = render(State {
        address: [1, 2, 0],
        near: 7.5,
        ..default
    })?;
    assert_eq!(addresses(&hits[0]), expected[1..]);
    assert_eq!(addresses(&hits[2]), expected[1..]);
    assert_eq!(addresses(&hits[1]), expected);
    assert!(!exact[0].valid);
    assert!(exact[1].valid && exact[2].valid);

    let (side, exact) = render(State {
        address: [1, 2, 2],
        x: 528.0,
        ..default
    })?;
    assert_eq!(addresses(&side[0]), [[1, 2, 2]]);
    assert_eq!(address(&exact[0]), [1, 2, 2]);
    assert!(
        !exact[1].valid,
        "the centered world ray misses the side instance"
    );
    assert!(render(State { x: -1.0, ..default })?.0[0].is_empty());

    for [row, node, index] in [
        [1, -1, 0],
        [1, 4, 0],
        [1, 2, 1i64 << 32],
        [0, 2, 0],
        [1, 2, 2],
    ] {
        let (_, misses) = render(State {
            address: [row, node, index],
            ..default
        })?;
        assert!(misses.iter().all(|hit| !hit.valid));
    }
    for state in [
        State { mask: 0, ..default },
        State { mask: 1, ..default },
        State {
            pickable: false,
            ..default
        },
    ] {
        let (hits, exact) = render(state)?;
        assert!(hits.iter().all(Vec::is_empty));
        assert!(exact.iter().all(|hit| !hit.valid));
    }
    Ok(())
}
