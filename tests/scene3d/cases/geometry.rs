use crate::*;

#[test]
fn authored_morph_surface_updates_sampling_coverage_and_binormals_in_both_backends() -> TestResult {
    use authored_mesh_ui::MorphSurfaceDemo;

    const NAME: &str = "examples/puzzle3d/authored_mesh.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("MorphSurfaceDemo")?;
    let app = MorphSurfaceDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;

    let mut frame = |weights: [f64; 5], pattern, debug: &str| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing surface morph demo")?;
        let [primary, secondary, tint, erase, bend] = weights;
        app.set_primary(primary);
        app.set_secondary(secondary);
        app.set_tint(tint);
        app.set_erase(erase);
        app.set_bend(bend);
        app.set_pattern(pattern);
        app.set_debug(debug.to_owned());
        for (name, weight) in ["primary", "secondary", "tint", "erase", "bend"]
            .into_iter()
            .zip(weights)
        {
            dynamic.set(name, Value::Float(weight))?;
        }
        dynamic.set("pattern", Value::Bool(pattern))?;
        dynamic.set("debug", Value::String(debug.to_owned()))?;
        let png = aot.render(&mut renderer)?.to_vec();
        assert_eq!(
            png.as_slice(),
            interpreted.render(&mut renderer)?,
            "{weights:?}, {pattern}, {debug}"
        );
        let hit = app.get_hit();
        assert_eq!(dynamic.get("hit")?, Value::Hit3D(hit.clone()));
        let raster = xrack_assets::decode_png(&png)?;
        let length = raster.size[0] as usize * 240 * 4;
        Ok((
            raster.rgba[..length].to_vec(),
            hit,
            renderer.scene_mesh_uploads(),
        ))
    };

    let rest = frame([0.0; 5], true, "none")?;
    assert!(rest.1.valid);
    let uv0 = frame([1.0, 0.0, 0.0, 0.0, 0.0], true, "none")?;
    let uv1 = frame([0.0, 1.0, 0.0, 0.0, 0.0], true, "none")?;
    assert!((uv0.1.u - rest.1.u - 0.0625).abs() < 1e-6);
    assert_eq!(uv1.1.u, rest.1.u);
    assert_ne!(uv0.0, rest.0);
    assert_ne!(uv1.0, rest.0);

    let base_color = frame([0.0; 5], false, "base-color")?;
    let tinted = frame([0.0, 0.0, 1.0, 0.0, 0.0], false, "base-color")?;
    assert_eq!(tinted.1, base_color.1);
    assert_ne!(tinted.0, base_color.0);
    let transparent = frame([0.0, 0.0, 0.0, 1.0, 0.0], false, "base-color")?;
    assert!(!transparent.1.valid);
    assert_ne!(transparent.0, base_color.0);
    let center = (120 * 460 + 230) * 4;
    let [red, green, _, _] = transparent.0[center..center + 4] else {
        return Err("missing viewport center".into());
    };
    assert!(
        u16::from(green) > u16::from(red) * 2,
        "the mask no longer occludes the green backing plane"
    );

    let base_frame = frame([0.0; 5], false, "binormals")?;
    let bent_frame = frame([0.0, 0.0, 0.0, 0.0, 1.0], false, "binormals")?;
    assert_eq!(base_frame.1, bent_frame.1);
    assert_ne!(base_frame.0, bent_frame.0);
    let both = frame([1.0, 1.0, 0.0, 0.0, 1.0], true, "binormals")?;
    assert!(both.1.valid);
    assert_eq!(rest.2, both.2);

    let restored = frame([0.0; 5], true, "none")?;
    assert_eq!(restored.0, rest.0);
    assert_eq!(restored.2, rest.2);
    weak.upgrade()
        .ok_or("missing surface morph demo")?
        .set_wireframe(true);
    dynamic.set("wireframe", Value::Bool(true))?;
    let wires = frame([0.0, 0.0, 0.0, 0.0, 1.0], false, "binormals")?;
    assert!(wires.1.valid);
    assert_ne!(wires.0, bent_frame.0);

    // Keep nonzero weights on both frames so the motion pass reads two wide tables.
    let mut app = weak.upgrade().ok_or("missing surface morph demo")?;
    app.set_wireframe(false);
    app.set_debug("none".into());
    dynamic.set("wireframe", Value::Bool(false))?;
    dynamic.set("debug", Value::String("none".into()))?;
    let mut preview_gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    renderer.set_scene_observation(10, false);
    preview_gpu.set_scene_observation(10, false);
    for erase in [0.25, 1.0] {
        app.set_erase(erase);
        dynamic.set("erase", Value::Float(erase))?;
        let mut native = app.render();
        let mut live = dynamic.render();
        for node in [&mut native, &mut live] {
            let view = node
                .children_mut()
                .iter_mut()
                .find(|child| child.kind == ItemKind::SceneView3D)
                .ok_or("missing surface morph viewport")?;
            view.write_input("temporal-aa", true);
            view.write_input("temporal-aa-mode", "motion-vectors");
        }
        let draws = renderer.scene_draw_stats().motion_vector_draws;
        let input = xrack_layout::Interaction::default();
        let aot_pixels = renderer.snapshot(&native, 460, 324, 1.0, &input)?.rgba;
        let preview_pixels = preview_gpu.snapshot(&live, 460, 324, 1.0, &input)?.rgba;
        assert!(aot_pixels == preview_pixels);
        assert!(renderer.scene_draw_stats().motion_vector_draws > draws);
        if erase == 1.0 {
            assert!(u16::from(aot_pixels[center + 1]) > 2 * u16::from(aot_pixels[center]));
        }
    }
    Ok(())
}

#[test]
fn extruded_text_uses_embedded_outlines_and_shares_meshes_in_both_backends() -> TestResult {
    use text_geometry_ui::TextGeometryDemo;
    use xrack_runtime::{Color, Length};

    const NAME: &str = "examples/puzzle3d/text_geometry.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("TextGeometryDemo")?;
    let app = TextGeometryDemo::new();
    let weak = app.as_weak();
    let mut generated = PreviewScene::new(Box::new(app));
    let mut live = PreviewScene::new(Box::new(dynamic.clone()));
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;

    let mut frame = || -> TestResult<_> {
        let app = weak.upgrade().ok_or("missing extruded text demo")?;
        let png = generated.render(&mut gpu)?.to_vec();
        assert_eq!(png.as_slice(), live.render(&mut gpu)?);
        let world = app.get_world();
        let mesh = world
            .iter()
            .find(|object| object.id == "letters")
            .map(|object| object.mesh.clone());
        let hit = app.get_face_hit();
        let hole = app.get_counter_hit();
        let side = app.get_side_hit();
        for (name, sampled) in [
            ("face-hit", &hit),
            ("counter-hit", &hole),
            ("side-hit", &side),
        ] {
            assert_eq!(dynamic.get(name)?, Value::Hit3D(sampled.clone()));
        }
        Ok((png, mesh, hit, hole, side, gpu.scene_mesh_uploads()))
    };
    let mut app = weak.upgrade().ok_or("missing extruded text demo")?;
    let rest = frame()?;
    let rest_mesh = rest.1.ok_or("missing raised text")?;
    let slots: Vec<_> = rest_mesh
        .material_slots()
        .iter()
        .map(|slot| slot.name.as_deref())
        .collect();
    assert_eq!(slots, [Some("front"), Some("back"), Some("side")]);
    assert_eq!(rest.2.object_id, "letters");
    assert!((rest.2.position.z - 0.38).abs() < 1e-6);
    assert!(
        !rest.3.valid,
        "the ray through the counter of O stays clear"
    );
    assert!(rest.4.valid && rest.4.normal.x > 0.85);

    app.set_angle(46.0);
    dynamic.set("angle", Value::Float(46.0))?;
    let turned = frame()?;
    assert_ne!(rest.0, turned.0);
    assert_eq!(rest.5, turned.5);
    app.set_angle(0.0);
    dynamic.set("angle", Value::Float(0.0))?;
    app.set_tint(Color(0xfac67eff));
    dynamic.set("tint", Value::Color(Color(0xfac67eff)))?;
    let tinted = frame()?;
    assert_ne!(rest.0, tinted.0);
    assert_eq!(rest.5, tinted.5);

    app.set_depth(0.12);
    dynamic.set("depth", Value::Float(0.12))?;
    let shallower = frame()?;
    assert!(shallower.2.valid && !shallower.4.valid);
    assert!((shallower.2.position.z - 0.12).abs() < 1e-6);
    let shallow_mesh = shallower.1.ok_or("missing shallow text")?;
    assert_eq!(shallow_mesh.vertices().len(), rest_mesh.vertices().len());
    assert!(
        shallow_mesh
            .vertices()
            .iter()
            .zip(rest_mesh.vertices())
            .all(|(a, b)| a.uv == b.uv
                && a.normal == b.normal
                && a.position[..2] == b.position[..2])
    );

    app.set_depth(0.0);
    dynamic.set("depth", Value::Float(0.0))?;
    let flat = frame()?;
    let flat_mesh = flat.1.ok_or("missing flat text")?;
    assert_eq!(flat_mesh.material_slots().len(), 1);
    assert_eq!(flat_mesh.material_slots()[0].name.as_deref(), Some("front"));
    assert!(!flat.4.valid);
    app.set_depth(0.12);
    dynamic.set("depth", Value::Float(0.12))?;

    app.set_detail(Length(128.0));
    dynamic.set("detail", Value::Length(Length(128.0)))?;
    let detailed = frame()?;
    assert!(
        detailed.1.ok_or("missing detailed text")?.vertices().len() > shallow_mesh.vertices().len()
    );

    app.set_letters("XR".into());
    dynamic.set("letters", Value::String("XR".into()))?;
    let changed = frame()?;
    assert_ne!(detailed.0, changed.0);
    assert!(changed.1.is_some());
    app.set_letters(String::new());
    dynamic.set("letters", Value::String(String::new()))?;
    let empty = frame()?;
    assert!(empty.1.is_none());
    assert!(!empty.2.valid && !empty.3.valid && !empty.4.valid);
    Ok(())
}

#[test]
fn async_text_geometry_publishes_the_latest_request_in_both_backends() -> TestResult {
    use std::time::{Duration, Instant};
    use text_geometry_ui::TextGeometryDemo;

    const NAME: &str = "examples/puzzle3d/text_geometry.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("TextGeometryDemo")?;
    let mut app = TextGeometryDemo::new();
    app.set_async_geometry(true);
    dynamic.set("async-geometry", Value::Bool(true))?;
    let obsolete = "O".repeat(80);
    app.set_letters(obsolete.clone());
    dynamic.set("letters", Value::String(obsolete))?;
    app.set_depth(0.657);
    dynamic.set("depth", Value::Float(0.657))?;
    assert_eq!(app.get_geometry_state(), "loading");
    assert_eq!(
        dynamic.get("geometry-state")?,
        Value::String("loading".into())
    );
    assert!(app.get_world().objects().is_empty());

    app.set_letters("O XR".into());
    dynamic.set("letters", Value::String("O XR".into()))?;
    app.set_depth(0.427);
    dynamic.set("depth", Value::Float(0.427))?;
    assert_eq!(app.get_geometry_state(), "loading");
    assert_eq!(
        dynamic.get("geometry-state")?,
        Value::String("loading".into())
    );
    let weak = app.as_weak();
    let mut generated = PreviewScene::new(Box::new(app));
    let mut live = PreviewScene::new(Box::new(dynamic.clone()));
    assert!(generated.next_frame_delay().is_some());
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;

    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        generated.render(&mut gpu)?;
        live.render(&mut gpu)?;
        let app = weak.upgrade().ok_or("missing async text demo")?;
        let aot = app.get_geometry_state();
        let interpreted = dynamic.get("geometry-state")?;
        assert_ne!(aot, "error", "{}", app.get_geometry_error_text());
        assert_ne!(
            interpreted,
            Value::String("error".into()),
            "{:?}",
            dynamic.get("geometry-error-text")?
        );
        if aot == "ready" && interpreted == Value::String("ready".into()) {
            let world = app.get_world();
            let mesh = &world.objects()[0].mesh;
            let max_z = mesh
                .vertices()
                .iter()
                .map(|vertex| vertex.position[2])
                .fold(0.0, f32::max);
            assert!(
                (max_z - 0.427).abs() < 1e-6,
                "the obsolete depth must stay out of the scene"
            );
            assert_eq!(app.get_geometry_error_text(), "");
            break;
        }
        if Instant::now() >= deadline {
            return Err("async text did not become ready".into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let ready = generated.render(&mut gpu)?.to_vec();
    assert_eq!(ready.as_slice(), live.render(&mut gpu)?);

    let mut app = weak.upgrade().ok_or("missing async text demo")?;
    // The same cached result is rendered by the synchronous path.
    app.set_async_geometry(false);
    let async_image = xrack_assets::decode_png(&ready)?;
    let sync_image = xrack_assets::decode_png(generated.render(&mut gpu)?)?;
    let viewport_bytes = async_image.size[0] as usize * 240 * 4;
    assert_eq!(
        async_image.rgba[..viewport_bytes],
        sync_image.rgba[..viewport_bytes]
    );
    app.set_async_geometry(true);
    app.set_depth(-1.0);
    dynamic.set("depth", Value::Float(-1.0))?;
    assert_eq!(app.get_geometry_state(), "error");
    assert_eq!(
        dynamic.get("geometry-state")?,
        Value::String("error".into())
    );
    assert_eq!(
        dynamic.get("geometry-error-text")?,
        Value::String(app.get_geometry_error_text())
    );
    assert!(!app.get_geometry_error_text().is_empty());
    app.set_depth(0.427);
    dynamic.set("depth", Value::Float(0.427))?;
    app.set_letters(String::new());
    dynamic.set("letters", Value::String(String::new()))?;
    assert_eq!(app.get_geometry_state(), "empty");
    assert_eq!(
        dynamic.get("geometry-state")?,
        Value::String("empty".into())
    );
    assert!(app.get_world().objects().is_empty());
    Ok(())
}

#[test]
fn capture_augmentation_preserves_model_shading_and_is_demand_driven() -> TestResult {
    use capture_augment_ui::CaptureAugmentDemo;

    const PATH: &str = "examples/puzzle3d/capture_augment.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(PATH)?, PATH, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, PATH, None)?;
    let dynamic = program.create("CaptureAugmentDemo")?;
    let app = CaptureAugmentDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut interpreter_gpu) = (renderer()?, renderer()?);
    let mut frame = || -> TestResult<([[u8; 4]; 3], [u64; 4])> {
        let png = aot.render(&mut gpu)?;
        assert!(png == interpreted.render(&mut interpreter_gpu)?);
        let image = xrack_assets::decode_png(png)?;
        let samples = [109, 141, 149].map(|x| {
            let offset = (250 * 50 + x) * 4;
            std::array::from_fn(|channel| image.rgba[offset + channel])
        });
        let counts = |gpu: &Renderer| {
            let stats = gpu.scene_draw_stats();
            [
                stats.scene_capture_passes,
                stats.scene_capture_mrt_passes,
                stats.scene_capture_bytes_allocated,
                stats.custom_material_pipeline_builds,
            ]
        };
        let work = counts(&gpu);
        assert_eq!(work, counts(&interpreter_gpu));
        Ok((samples, work))
    };

    let (original, work) = frame()?;
    assert_eq!(
        original,
        [[137, 188, 0, 255], [137, 0, 0, 255], [137, 0, 0, 255]]
    );
    assert_eq!(work[..2], [1, 1]);
    let mut app = weak.upgrade().ok_or("missing capture augment demo")?;
    app.set_augment(true);
    dynamic.set("augment", true.into())?;
    let (augmented, linked) = frame()?;
    assert_eq!(
        augmented,
        [original[0], [137, 165, 71, 255], [137, 165, 71, 255]]
    );
    assert_eq!(linked, [2, 2, work[2], work[3] + 1]);
    assert_eq!(frame()?.1, linked);

    app.set_gain(0.75);
    dynamic.set("gain", 0.75.into())?;
    let (adjusted, parameter_work) = frame()?;
    assert_eq!(
        adjusted,
        [original[0], [165, 165, 71, 255], [165, 165, 71, 255]]
    );
    assert_eq!(
        parameter_work,
        [linked[0] + 1, linked[1] + 1, linked[2], linked[3]]
    );
    assert_eq!(frame()?.1, parameter_work);

    app.set_compare(true);
    dynamic.set("compare", true.into())?;
    let (two, distinct) = frame()?;
    let comparison = [99, 165, 71, 255];
    assert_eq!(two, [original[0], adjusted[1], comparison]);
    assert_eq!(distinct[0], parameter_work[0] + 1);
    assert_eq!(distinct[1], parameter_work[1]);

    app.set_gain(0.25);
    dynamic.set("gain", 0.25.into())?;
    let (shared, unified) = frame()?;
    assert_eq!(shared, [original[0], comparison, comparison]);
    assert_eq!(
        unified,
        [distinct[0] + 1, distinct[1] + 1, distinct[2], distinct[3]]
    );
    assert_eq!(frame()?.1, unified);

    app.set_compare(false);
    dynamic.set("compare", false.into())?;
    app.set_read_data(false);
    dynamic.set("read-data", false.into())?;
    let (color, color_work) = frame()?;
    assert_eq!(color, [original[0]; 3]);
    app.set_gain(0.5);
    dynamic.set("gain", 0.5.into())?;
    assert_eq!(frame()?, (color, color_work));
    app.set_augment(false);
    dynamic.set("augment", false.into())?;
    assert_eq!(frame()?, (color, color_work));

    app.set_read_data(true);
    app.set_augment(true);
    app.set_model_shader(false);
    for (field, value) in [
        ("read-data", true),
        ("augment", true),
        ("model-shader", false),
    ] {
        dynamic.set(field, value.into())?;
    }
    let (built_in, built_in_work) = frame()?;
    assert_eq!(
        built_in,
        [
            [255, 255, 255, 255],
            [188, 255, 71, 255],
            [188, 255, 71, 255]
        ]
    );
    assert_eq!(built_in_work[1], color_work[1] + 1);
    assert_eq!(frame()?.1, built_in_work);
    Ok(())
}

#[test]
fn builtin_shapes_share_picking_sweeps_slots_particles_and_gpu_buffers() -> TestResult {
    use primitive_meshes_ui::PrimitiveMeshesDemo;
    use xrack_runtime::Hit3D;

    const NAME: &str = "examples/puzzle3d/primitive_meshes.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("PrimitiveMeshesDemo")?;
    let app = PrimitiveMeshesDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut other) = (renderer()?, renderer()?);
    let check_hit = |name, hit: Hit3D, id: &str| -> TestResult<Hit3D> {
        assert!(hit.valid, "{name}");
        assert_eq!(hit.object_id, id, "{name}");
        assert_eq!(dynamic.get(name)?, Value::Hit3D(hit.clone()), "{name}");
        Ok(hit)
    };
    let near = |actual: f64, expected: f64| {
        assert!((actual - expected).abs() < 1e-3, "{actual} != {expected}");
    };
    {
        let app = weak.upgrade().ok_or("missing primitives demo")?;
        let rectangle = check_hit("rectangle-hit", app.get_rectangle_hit(), "rectangle")?;
        near(rectangle.position.z, 0.30);
        near(rectangle.u, 0.5);
        near(rectangle.v, 0.5);
        let side = check_hit("cylinder-hit", app.get_cylinder_hit(), "cylinder")?;
        near(side.position.z, 0.98);
        let cap = check_hit("cap-hit", app.get_cap_hit(), "cylinder")?;
        near(cap.position.y, 1.27);
        near(cap.normal.y, 1.0);
        near(cap.u, 0.5);
        near(cap.v, 0.5);
        let cone = check_hit("cone-hit", app.get_cone_hit(), "cone")?;
        near(cone.position.z, 0.22 + 0.98 * (1.0 - 1.14 / 2.43));
        let sweep = check_hit("sweep", app.get_sweep(), "cylinder")?;
        near(sweep.distance, 0.13);
        for (name, shape, hit) in [
            ("inside-cylinder", "cylinder", app.get_inside_cylinder()),
            ("inside-cone", "cone", app.get_inside_cone()),
        ] {
            near(check_hit(name, hit, shape)?.distance, 0.0);
        }
        near(
            check_hit("sweep-rectangle", app.get_sweep_rectangle(), "rectangle")?.distance,
            1.0,
        );
    }
    let mirrored = |aot: &mut PreviewScene,
                    interpreted: &mut PreviewScene,
                    gpu: &mut Renderer,
                    other: &mut Renderer|
     -> TestResult<Vec<u8>> {
        let png = aot.render(gpu)?.to_vec();
        assert_eq!(png, interpreted.render(other)?);
        Ok(xrack_assets::decode_png(&png)?.rgba[..650 * 328 * 4].to_vec())
    };
    let first = mirrored(&mut aot, &mut interpreted, &mut gpu, &mut other)?;
    let mesh_uploads = gpu.scene_mesh_uploads();
    let instance_uploads = gpu.scene_instance_uploads();
    let shadow_passes = gpu.scene_shadow_passes();
    weak.upgrade()
        .ok_or("missing primitives demo")?
        .set_warm_cap(false);
    dynamic.set("warm-cap", Value::Bool(false))?;
    let recolored = mirrored(&mut aot, &mut interpreted, &mut gpu, &mut other)?;
    assert_ne!(first, recolored);
    assert_eq!(
        [
            gpu.scene_mesh_uploads(),
            gpu.scene_instance_uploads(),
            gpu.scene_shadow_passes()
        ],
        [mesh_uploads, instance_uploads, shadow_passes]
    );

    let mut app = weak.upgrade().ok_or("missing primitives demo")?;
    app.set_cutout(true);
    dynamic.set("cutout", Value::Bool(true))?;
    check_hit("rectangle-hit", app.get_rectangle_hit(), "wall")?;
    near(
        check_hit("sweep-rectangle", app.get_sweep_rectangle(), "rectangle")?.distance,
        1.0,
    );
    let masked = mirrored(&mut aot, &mut interpreted, &mut gpu, &mut other)?;
    assert_ne!(masked, recolored);

    let before = gpu.scene_draw_stats();
    app.set_particles(true);
    dynamic.set("particles", Value::Bool(true))?;
    let particles = mirrored(&mut aot, &mut interpreted, &mut gpu, &mut other)?;
    assert_ne!(particles, masked);
    let after = gpu.scene_draw_stats();
    assert_eq!(
        after.particle_model_instances - before.particle_model_instances,
        24
    );
    assert!(after.particle_model_draws > before.particle_model_draws);
    assert!(after.particle_mesh_uploads > before.particle_mesh_uploads);
    assert_eq!(gpu.scene_mesh_uploads(), mesh_uploads);
    Ok(())
}

#[test]
fn sphere_slide_preserves_tangent_motion_and_stops_at_a_two_wall_corner() -> TestResult {
    use sphere_slide_ui::SphereSlideDemo;
    use xrack_runtime::scene3d::Point3D;

    const NAME: &str = "examples/puzzle3d/sphere_slide.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("SphereSlideDemo")?;
    let app = SphereSlideDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreter = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut other_gpu) = (renderer()?, renderer()?);
    let render = |aot: &mut PreviewScene,
                  interpreter: &mut PreviewScene,
                  gpu: &mut Renderer,
                  other_gpu: &mut Renderer|
     -> TestResult<Vec<u8>> {
        let png = aot.render(gpu)?.to_vec();
        assert!(png.as_slice() == interpreter.render(other_gpu)?);
        Ok(xrack_assets::decode_png(&png)?.rgba[..610 * 350 * 4].to_vec())
    };
    let mut app = weak.upgrade().ok_or("missing sphere slide demo")?;
    let check = |app: &SphereSlideDemo| -> TestResult<Point3D> {
        let end = app.get_endpoint();
        assert_eq!(Value::Point3D(end), dynamic.get("endpoint")?);
        Ok(end)
    };
    let corner = check(&app)?;
    assert!(
        (corner.x + 0.58).abs() < 1e-4 && corner.x <= -0.58,
        "{corner:?}"
    );
    assert!(
        (corner.z - 0.78).abs() < 1e-4 && corner.z <= 0.78,
        "{corner:?}"
    );
    assert_eq!(app.get_first_contact().object_id, "long-wall");
    let corner_image = render(&mut aot, &mut interpreter, &mut gpu, &mut other_gpu)?;
    let uploads = gpu.scene_mesh_uploads();
    app.set_corner(false);
    dynamic.set("corner", Value::Bool(false))?;
    let wall = check(&app)?;
    assert!((wall.x + 0.58).abs() < 1e-4 && wall.x <= -0.58);
    assert!((wall.z - 1.7).abs() < 1e-10, "{wall:?}");
    assert!(corner_image != render(&mut aot, &mut interpreter, &mut gpu, &mut other_gpu)?);
    assert_eq!(gpu.scene_mesh_uploads(), uploads);

    app.set_mask(0);
    dynamic.set("mask", Value::Int(0))?;
    let free = check(&app)?;
    assert!((free.x - 2.4).abs() < 1e-10 && (free.z - 1.7).abs() < 1e-10);

    app.set_mask(1);
    let shallow_penetration = Point3D::new(-0.56, 0.55, 0.0);
    app.set_center(shallow_penetration);
    app.set_drive_x(-0.8);
    app.set_drive_z(0.0);
    dynamic.set("mask", Value::Int(1))?;
    dynamic.set("center", Value::Point3D(shallow_penetration))?;
    dynamic.set("drive-x", Value::Float(-0.8))?;
    dynamic.set("drive-z", Value::Float(0.0))?;
    assert!((check(&app)?.x + 1.36).abs() < 1e-10);

    let inside = Point3D::new(0.0, 0.55, 0.0);
    app.set_center(inside);
    dynamic.set("center", Value::Point3D(inside))?;
    assert_eq!(check(&app)?, inside);
    Ok(())
}

#[test]
fn sphere_queries_stop_at_edges_and_match_the_interpreter_on_heightfields() -> TestResult {
    use sphere_cast_ui::SphereCastDemo;

    const NAME: &str = "examples/puzzle3d/sphere_cast.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("SphereCastDemo")?;
    let app = SphereCastDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreter = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut other_gpu) = (renderer()?, renderer()?);
    let render = |aot: &mut PreviewScene,
                  interpreter: &mut PreviewScene,
                  gpu: &mut Renderer,
                  other_gpu: &mut Renderer|
     -> TestResult<Vec<u8>> {
        let png = aot.render(gpu)?.to_vec();
        assert!(png.as_slice() == interpreter.render(other_gpu)?);
        Ok(xrack_assets::decode_png(&png)?.rgba[..604 * 354 * 4].to_vec())
    };
    let mut app = weak.upgrade().ok_or("missing sweep demo")?;
    let check = |generated: &SphereCastDemo| -> TestResult {
        assert_eq!(
            Value::Hit3D(generated.get_contact()),
            dynamic.get("contact")?
        );
        assert_eq!(
            Value::Hit3D(generated.get_point_ray()),
            dynamic.get("point-ray")?
        );
        assert_eq!(
            Value::Hit3D(generated.get_terrain_hit()),
            dynamic.get("terrain-hit")?
        );
        let Value::Hit3DList(rows) = dynamic.get("overlap")? else {
            return Err("missing overlap list".into());
        };
        let aot_rows = generated.get_overlap();
        assert_eq!(aot_rows.len(), rows.len());
        for index in 0..rows.len() {
            assert_eq!(aot_rows.get(index).cloned(), rows.row(index));
        }
        Ok(())
    };

    check(&app)?;
    let edge = app.get_contact();
    assert_eq!(edge.object_id, "wall");
    assert_eq!(edge.row_index, 0);
    assert!(!app.get_point_ray().valid);
    let expected = 2.8 - 0.21_f64.sqrt();
    assert!((edge.distance - expected).abs() < 1e-6, "{edge:?}");
    assert!((edge.position.x + 0.2).abs() < 1e-6);
    assert!((edge.position.z - 0.7).abs() < 1e-6);
    assert!((edge.normal.z - 0.4).abs() < 1e-6);
    let terrain = app.get_terrain_hit();
    assert_eq!(terrain.object_id, "terrain");
    assert_eq!(terrain.row_index, 2);
    assert!(terrain.normal.y > 0.5);
    assert!((4.0 - terrain.distance - terrain.position.y - 0.3 * terrain.normal.y).abs() < 1e-6);
    let rows = app.get_overlap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows.first().ok_or("wall overlap")?.object_id, "wall");
    assert_eq!(rows.get(1).ok_or("gate overlap")?.object_id, "gate");
    let blocked = render(&mut aot, &mut interpreter, &mut gpu, &mut other_gpu)?;
    let meshes = gpu.scene_mesh_uploads();

    app.set_radius(0.1);
    dynamic.set("radius", Value::Float(0.1))?;
    check(&app)?;
    assert!(!app.get_contact().valid);
    let passed = render(&mut aot, &mut interpreter, &mut gpu, &mut other_gpu)?;
    assert!(blocked != passed);
    assert_eq!(meshes, gpu.scene_mesh_uploads());

    app.set_proxy(true);
    dynamic.set("proxy", Value::Bool(true))?;
    check(&app)?;
    let hull = app.get_contact();
    assert_eq!(hull.object_id, "wall");
    assert_eq!(hull.row_index, 0);
    assert!((hull.distance - 2.2).abs() < 1e-6, "{hull:?}");
    assert!(!app.get_point_ray().valid);
    let with_proxy = render(&mut aot, &mut interpreter, &mut gpu, &mut other_gpu)?;
    assert!(with_proxy != passed);
    assert_eq!(meshes, gpu.scene_mesh_uploads());

    app.invoke_resize_proxy(2.0);
    dynamic.invoke("resize-proxy", &[Value::Float(2.0)])?;
    check(&app)?;
    assert!((app.get_contact().distance - 2.0).abs() < 1e-6);
    let resized = render(&mut aot, &mut interpreter, &mut gpu, &mut other_gpu)?;
    assert!(with_proxy != resized);
    assert_eq!(meshes, gpu.scene_mesh_uploads());

    app.set_capsule_proxy(true);
    app.set_lane(0.84);
    dynamic.set("capsule-proxy", Value::Bool(true))?;
    dynamic.set("lane", Value::Float(0.84))?;
    check(&app)?;
    let capsule = app.get_contact();
    assert_eq!(capsule.object_id, "wall");
    assert!((capsule.distance - 2.2).abs() < 1e-6, "{capsule:?}");
    assert!(!app.get_point_ray().valid);
    assert!(resized != render(&mut aot, &mut interpreter, &mut gpu, &mut other_gpu)?);
    assert_eq!(meshes, gpu.scene_mesh_uploads());

    app.set_proxy(false);
    dynamic.set("proxy", Value::Bool(false))?;
    app.set_lane(0.2);
    app.set_radius(0.5);
    app.set_blocking(false);
    dynamic.set("lane", Value::Float(0.2))?;
    dynamic.set("radius", Value::Float(0.5))?;
    dynamic.set("blocking", Value::Bool(false))?;
    check(&app)?;
    assert!(!app.get_contact().valid);
    assert_eq!(app.get_point_ray().object_id, "wall");
    assert_eq!(app.get_overlap().len(), 1);

    app.set_mask(2);
    app.set_lane(0.9);
    dynamic.set("mask", Value::Int(2))?;
    dynamic.set("lane", Value::Float(0.9))?;
    check(&app)?;
    assert_eq!(app.get_contact().object_id, "gate");
    assert!((app.get_contact().distance - 3.775).abs() < 1e-6);
    app.set_requested(1.0);
    dynamic.set("requested", Value::Float(1.0))?;
    check(&app)?;
    assert!(!app.get_contact().valid);
    Ok(())
}

#[test]
fn line_width_updates_clipped_and_deformed_endpoints_in_both_backends() -> TestResult {
    use wide_lines_ui::WideLinesDemo;

    const SOURCE: &str = "examples/puzzle3d/wide_lines.xr";
    let source = std::fs::read_to_string(SOURCE)?;
    let prepared = xrack_compiler::prepare_preview(&source, SOURCE, Default::default())?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        SOURCE,
        None,
    )?;
    let app = WideLinesDemo::new();
    let weak = app.as_weak();
    let dynamic = program.create("WideLinesDemo")?;
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(xrack_renderer_wgpu::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut app = weak.upgrade().ok_or("missing line width demo")?;
    let mut draw = || -> TestResult<_> {
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(
            png == interpreted.render(&mut preview_gpu)?,
            "wide line pixels differ"
        );
        let raster = xrack_assets::decode_png(&png)?;
        assert_eq!(raster.size, [160, 120]);
        let pixels = raster.rgba.as_chunks::<4>().0;
        let width = (22..39)
            .filter(|&y| {
                let [red, green, _, _] = pixels[y * 160 + 80];
                red > 140 && u16::from(red) > u16::from(green) + 35
            })
            .count();
        let point_coverage = pixels[..17 * 160]
            .iter()
            .filter(|&&[red, green, _, _]| red > 140 && u16::from(red) > u16::from(green) + 35)
            .count();
        let line_at = |x: usize| {
            let rows: Vec<_> = (65..120)
                .filter(|&y| {
                    let [r, g, _, _] = pixels[y * 160 + x];
                    r < 75 && g > 200
                })
                .collect();
            (!rows.is_empty()).then(|| rows.iter().sum::<usize>() as f64 / rows.len() as f64)
        };
        let stats = gpu.scene_draw_stats();
        Ok((
            width,
            point_coverage,
            line_at(55),
            line_at(105),
            stats.mesh_vertex_bytes_uploaded,
            stats.material_depth_prepass_draws,
            stats.motion_vector_draws,
            gpu.scene_shadow_passes(),
        ))
    };

    let base = draw()?;
    assert_eq!((base.0, base.1), (1, 50), "{base:?}");
    app.set_size(5.0);
    dynamic.set("size", Value::Float(5.0))?;
    let medium = draw()?;
    assert_eq!((medium.0, medium.1), (5, 50), "{medium:?}");
    assert!(medium.4 > base.4);
    app.set_size(11.0);
    dynamic.set("size", Value::Float(11.0))?;
    let large = draw()?;
    assert_eq!((large.0, large.1), (11, 50), "{large:?}");
    assert_eq!(large.4, medium.4, "line width reuses the expanded buffer");
    assert!(
        (large.2.ok_or("missing left line end")? - large.3.ok_or("missing right line end")?).abs()
            < 1.0
    );

    app.set_effects(true);
    dynamic.set("effects", Value::Bool(true))?;
    let effects = draw()?;
    assert!(
        effects.5 > 0 && effects.6 > 0 && effects.7 > 0,
        "{effects:?}"
    );
    app.set_blend(1.0);
    dynamic.set("blend", Value::Float(1.0))?;
    let animated = draw()?;
    let left = animated.2.ok_or("missing skinned end")?;
    let right = animated.3.ok_or("missing morphed end")?;
    assert!(
        left < 98.0 && right < 87.0 && left > right + 6.0,
        "{animated:?}"
    );
    assert_eq!(animated.4, effects.4, "poses do not rebuild the endpoints");

    app.set_effects(false);
    app.set_blend(0.0);
    app.set_end_depth(5.0);
    dynamic.set("effects", Value::Bool(false))?;
    dynamic.set("blend", Value::Float(0.0))?;
    dynamic.set("end-depth", Value::Float(5.0))?;
    let clipped = draw()?;
    assert!(clipped.2.is_some() && clipped.3.is_none(), "{clipped:?}");
    Ok(())
}

#[test]
fn point_size_changes_coverage_and_shares_geometry_in_both_backends() -> TestResult {
    use wide_points_ui::WidePointsDemo;

    const SOURCE: &str = "examples/puzzle3d/wide_points.xr";
    let source = std::fs::read_to_string(SOURCE)?;
    let prepared = xrack_compiler::prepare_preview(&source, SOURCE, Default::default())?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        SOURCE,
        None,
    )?;
    let app = WidePointsDemo::new();
    let weak = app.as_weak();
    let dynamic = program.create("WidePointsDemo")?;
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(xrack_renderer_wgpu::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut app = weak.upgrade().ok_or("missing point size demo")?;
    let mut draw = || -> TestResult<_> {
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(
            png == interpreted.render(&mut preview_gpu)?,
            "point raster images differ"
        );
        let raster = xrack_assets::decode_png(&png)?;
        assert_eq!(raster.size, [160, 120]);
        let mut top = 0usize;
        let mut lower_sum = 0usize;
        let mut lower_count = 0usize;
        for (index, &[r, g, _, _]) in raster.rgba.as_chunks::<4>().0.iter().enumerate() {
            if index / 160 < 23 && r > 140 && u16::from(r) > u16::from(g) + 35 {
                top += 1;
            }
            if index / 160 > 92 && g > 200 && r < 75 {
                lower_sum += index % 160;
                lower_count += 1;
            }
        }
        let x = lower_sum as f64 / lower_count.max(1) as f64;
        let stats = gpu.scene_draw_stats();
        Ok((
            top,
            x,
            stats.mesh_vertex_bytes_uploaded,
            stats.material_depth_prepass_draws,
            stats.motion_vector_draws,
            gpu.scene_shadow_passes(),
        ))
    };
    let base = draw()?;
    assert_eq!(base.0, 2, "{base:?}");
    app.set_size(5.0);
    dynamic.set("size", Value::Float(5.0))?;
    let medium = draw()?;
    assert_eq!(medium.0, 50, "{medium:?}");
    assert!(medium.2 > base.2);
    app.set_size(11.0);
    dynamic.set("size", Value::Float(11.0))?;
    let large = draw()?;
    assert_eq!(large.0, 242, "{large:?}");
    assert_eq!(large.2, medium.2, "point diameter shares expanded vertices");
    assert!(large.1 < 60.0, "{large:?}");

    app.set_effects(true);
    dynamic.set("effects", Value::Bool(true))?;
    let with_effects = draw()?;
    assert!(
        with_effects.3 > 0 && with_effects.4 > 0 && with_effects.5 > 0,
        "{with_effects:?}"
    );
    app.set_blend(1.0);
    dynamic.set("blend", Value::Float(1.0))?;
    let morphed = draw()?;
    assert!(
        morphed.1 > 95.0 && morphed.2 == with_effects.2,
        "{morphed:?}"
    );

    app.set_effects(false);
    dynamic.set("effects", Value::Bool(false))?;
    app.set_size(1.0);
    dynamic.set("size", Value::Float(1.0))?;
    let restored = draw()?;
    assert_eq!(restored.0, 2, "{restored:?}");
    assert_eq!(
        restored.2, morphed.2,
        "return to already uploaded native points"
    );
    Ok(())
}

#[test]
fn heightfield_renders_and_picks_the_same_surface_in_both_backends() -> TestResult {
    use heightfield_ui::HeightfieldDemo;

    const NAME: &str = "examples/puzzle3d/heightfield.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, inputs) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    assert!(inputs.iter().any(|path| path.ends_with("models/ridge.png")));
    let dynamic = program.create("HeightfieldDemo")?;
    let app = HeightfieldDemo::new();
    let weak = app.as_weak();
    let mut generated = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut aot_gpu, mut interpreter_gpu) = (renderer()?, renderer()?);

    let hills = generated.render(&mut aot_gpu)?.to_vec();
    assert_eq!(hills, interpreted.render(&mut interpreter_gpu)?);
    let app = weak.upgrade().ok_or("missing terrain demo")?;
    let initial = app.get_contact();
    assert_eq!(initial.object_id, "ridge");
    assert!(initial.position.y > 1.0 && initial.normal.y > 0.5);
    assert_eq!(dynamic.get("contact")?, Value::Hit3D(initial.clone()));

    let (view, layout) = inspect(&generated)?;
    let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model") else {
        return Err("missing terrain scene".into());
    };
    let ground = model
        .iter()
        .find(|item| item.id == "ridge")
        .ok_or("missing terrain")?;
    assert_eq!(ground.mesh.vertices().len(), 64 * 48 * 6);
    assert_eq!(
        ground.mesh.lightmap_uvs().len(),
        ground.mesh.vertices().len()
    );
    let distant =
        SceneCamera::new(30.0, 37.0, 60.0, [64.0, 48.0]).ok_or("missing distant camera")?;
    let reduced = model.geometry(&distant);
    let simplified = reduced
        .iter()
        .find(|item| item.id == "ridge")
        .ok_or("missing simplified terrain")?;
    assert!(simplified.mesh.vertices().len() < ground.mesh.vertices().len());
    assert_eq!(
        simplified.mesh.lightmap_uvs().len(),
        simplified.mesh.vertices().len()
    );

    let bounds = layout.bounds;
    let camera = SceneCamera::new(
        30.0,
        37.0,
        11.0,
        [bounds.width.into(), bounds.height.into()],
    )
    .ok_or("missing orbit camera")?;
    let [x, y, _, w] = camera.clip_position([1.2, 1.3, 0.0]);
    let point = Point {
        x: bounds.x + bounds.width * (1.0 + x / w) * 0.5,
        y: bounds.y + bounds.height * (1.0 - y / w) * 0.5,
    };
    let finger = PointerContact {
        id: 7,
        primary: true,
        event: Default::default(),
    };
    let uploads = aot_gpu.scene_mesh_uploads();
    for scene in [&mut generated, &mut interpreted] {
        assert!(scene.press_contact(finger, point, false));
        assert!(scene.finish_contact(finger, point, true, false));
    }
    let moved = generated.render(&mut aot_gpu)?.to_vec();
    assert_eq!(moved, interpreted.render(&mut interpreter_gpu)?);
    assert_ne!(moved, hills);
    let mut app = weak.upgrade().ok_or("missing terrain demo")?;
    let relocated = app.get_contact();
    assert_eq!(relocated.object_id, "ridge");
    assert!((relocated.position.x - initial.position.x).abs() > 0.5);
    assert_eq!(dynamic.get("contact")?, Value::Hit3D(relocated.clone()));
    assert_eq!(aot_gpu.scene_mesh_uploads(), uploads);

    app.set_flat(true);
    dynamic.set("flat", Value::Bool(true))?;
    let flats = generated.render(&mut aot_gpu)?;
    assert_eq!(flats, interpreted.render(&mut interpreter_gpu)?);
    assert_ne!(flats, moved);
    let flattened = app.get_contact();
    assert_eq!(flattened.object_id, "ridge");
    assert!((flattened.position.y - relocated.position.y / 24.0).abs() < 1e-4);
    assert_eq!(dynamic.get("contact")?, Value::Hit3D(flattened));
    Ok(())
}

#[test]
fn scene_morph_weights_require_a_float_record() -> TestResult {
    let body = r#"
        struct Pose { extend: WEIGHT_TYPE }
        struct Actor {
            id: string, mesh: string, x: float, y: float, z: float,
            scale-x: float, scale-y: float, scale-z: float, yaw: float, pitch: float,
            roll: float, color: color, morph-weights: FIELD_TYPE,
        }
        export component Test inherits Window {
            property <[Actor]> room: [];
            BODY
        }
    "#;
    let use_sites = [
        "SceneView3D { model: root.room; }",
        "out property <string> hit: Scene3D.pick(root.room, 0, 0, 8, Point2D.new(200px, 200px), Point2D.new(100px, 100px));",
    ];
    for use_site in use_sites {
        let doc = body.replace("BODY", use_site);
        for (field, weight) in [("float", "float"), ("Pose", "bool")] {
            let invalid = doc
                .replace("FIELD_TYPE", field)
                .replace("WEIGHT_TYPE", weight);
            let error = xrack_compiler::compile(&invalid, "bad_morph.xr")
                .err()
                .ok_or("accepted invalid override schema")?;
            assert!(
                error
                    .to_string()
                    .contains("requires a morph-weights record with float fields"),
                "{error}",
            );
        }
        let valid = doc
            .replace("FIELD_TYPE", "Pose")
            .replace("WEIGHT_TYPE", "float");
        let preview =
            xrack_compiler::prepare_preview(&valid, "morph_schema.xr", Default::default())?;
        let mlir = preview.module.to_mlir();
        let malformed = mlir.replacen(
            r"\22extend\22,\22ty\22:\22float\22",
            r"\22extend\22,\22ty\22:\22bool\22",
            1,
        );
        assert!(
            malformed != mlir,
            "missing float field in raw record declaration"
        );
        let error = xrack_interpreter::load_mlir(&malformed)
            .err()
            .ok_or("accepted invalid override schema in raw MLIR")?;
        assert!(
            error
                .to_string()
                .contains("requires a morph-weights record with float fields"),
            "{error}",
        );
    }
    Ok(())
}

#[test]
fn authored_optics_share_the_imported_pipeline_and_keep_mesh_coordinates() -> TestResult {
    use material_optics_ui::MaterialOpticsDemo;

    const NAME: &str = "examples/puzzle3d/material_optics.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("MaterialOpticsDemo")?;
    let generated = MaterialOpticsDemo::new();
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

    #[derive(Clone, Copy, Debug)]
    struct State {
        look: &'static str,
        thickness: f64,
        attenuation: f64,
        dispersion: f64,
        specular: f64,
        specular_tint: xrack_runtime::Color,
        occlusion: f64,
        channel: &'static str,
        mapped: bool,
        patterned: bool,
        imported: bool,
        inherit: bool,
        depth_scale: f64,
    }
    struct Frame {
        raster: xrack_assets::Raster,
        volume_captures: u64,
        mesh_uploads: u64,
        mip_levels_uploaded: u64,
    }
    let mut render = |state: State| -> TestResult<Frame> {
        let mut app = weak.upgrade().ok_or("missing optics demo")?;
        app.set_look(state.look.into());
        app.set_thickness(state.thickness);
        app.set_attenuation(state.attenuation);
        app.set_dispersion(state.dispersion);
        app.set_specular(state.specular);
        app.set_specular_tint(state.specular_tint);
        app.set_occlusion(state.occlusion);
        app.set_channel(state.channel.into());
        app.set_mapped(state.mapped);
        app.set_patterned(state.patterned);
        app.set_imported(state.imported);
        app.set_inherit(state.inherit);
        app.set_depth_scale(state.depth_scale);
        for (name, value) in [
            ("look", Value::String(state.look.into())),
            ("thickness", Value::Float(state.thickness)),
            ("attenuation", Value::Float(state.attenuation)),
            ("dispersion", Value::Float(state.dispersion)),
            ("specular", Value::Float(state.specular)),
            ("specular-tint", Value::Color(state.specular_tint)),
            ("occlusion", Value::Float(state.occlusion)),
            ("channel", Value::String(state.channel.into())),
            ("mapped", Value::Bool(state.mapped)),
            ("patterned", Value::Bool(state.patterned)),
            ("imported", Value::Bool(state.imported)),
            ("inherit", Value::Bool(state.inherit)),
            ("depth-scale", Value::Float(state.depth_scale)),
        ] {
            dynamic.set(name, value)?;
        }
        let before = gpu.scene_draw_stats();
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(
            png == interpreted.render(&mut preview_gpu)?,
            "different optical render for {state:?}"
        );
        let raster = xrack_assets::decode_png(&png)?;
        assert_eq!(raster.size, [600, 372]);
        let after = gpu.scene_draw_stats();
        Ok(Frame {
            raster,
            volume_captures: after.volume_depth_captures - before.volume_depth_captures,
            mesh_uploads: gpu.scene_mesh_uploads(),
            mip_levels_uploaded: after.material_mip_levels_uploaded,
        })
    };
    let pixel = |frame: &Frame, [x, y]: [usize; 2]| {
        let offset = (600 * y + x) * 4;
        std::array::from_fn::<_, 4, _>(|channel| frame.raster.rgba[offset + channel])
    };
    let center = |frame: &Frame| pixel(frame, [300, 160]);
    let initial = State {
        look: "glass",
        thickness: 0.0,
        attenuation: 1.0,
        dispersion: 0.0,
        specular: 1.0,
        specular_tint: xrack_runtime::Color(0xffffffff),
        occlusion: 1.0,
        channel: "r",
        mapped: false,
        patterned: false,
        imported: false,
        inherit: false,
        depth_scale: 1.0,
    };
    let thin = render(initial)?;
    let thick = State {
        thickness: 1.6,
        ..initial
    };
    let tinted = render(thick)?;
    assert_eq!(thin.volume_captures, 0);
    assert_eq!(tinted.volume_captures, 1);
    assert_eq!(thin.mesh_uploads, tinted.mesh_uploads);
    assert!(center(&thin)[2].saturating_sub(center(&tinted)[2]) > 40);
    let no_absorption = render(State {
        attenuation: 0.0,
        ..thick
    })?;
    assert_eq!(center(&thin), center(&no_absorption));

    let red = render(State {
        mapped: true,
        ..thick
    })?;
    let alpha = render(State {
        mapped: true,
        channel: "a",
        ..thick
    })?;
    assert!(center(&alpha)[2].saturating_sub(center(&red)[2]) > 30);
    assert_eq!(red.mip_levels_uploaded, alpha.mip_levels_uploaded);
    assert_eq!(red.mesh_uploads, alpha.mesh_uploads);

    let striped = State {
        patterned: true,
        attenuation: 0.0,
        ..thick
    };
    let undispersed = render(striped)?;
    let dispersed = render(State {
        dispersion: 14.0,
        ..striped
    })?;
    let changed = (105..210)
        .flat_map(|y| (210..390).map(move |x| [x, y]))
        .filter(|&p| pixel(&undispersed, p) != pixel(&dispersed, p))
        .count();
    assert!(changed > 300, "{changed} dispersed pixels");
    assert_eq!(undispersed.mesh_uploads, dispersed.mesh_uploads);

    let imported = State {
        imported: true,
        ..thick
    };
    let authored = render(imported)?;
    let inherited = render(State {
        inherit: true,
        ..imported
    })?;
    let blues = |frame: &Frame| [168, 432].map(|x| pixel(frame, [x, 120])[2]);
    let [left, right] = blues(&authored);
    assert!(left.abs_diff(right) <= 1, "{left} vs {right}");
    let [left, right] = blues(&inherited);
    assert!(left.saturating_sub(right) > 10, "{left} vs {right}");
    assert_eq!(authored.mesh_uploads, inherited.mesh_uploads);
    let stretched = render(State {
        depth_scale: 1.5,
        ..imported
    })?;
    assert!(blues(&authored)[0].saturating_sub(blues(&stretched)[0]) > 12);

    let highs = State {
        look: "highlights",
        thickness: 2.0,
        ..initial
    };
    let matte = render(State {
        specular: 0.0,
        ..highs
    })?;
    let white_highlight = render(highs)?;
    assert_eq!(white_highlight.volume_captures, 0);
    assert!(center(&white_highlight)[0].saturating_sub(center(&matte)[0]) > 25);
    let tinted_highlight = render(State {
        specular_tint: xrack_runtime::Color(0x4890e8ff),
        ..highs
    })?;
    let [r, _, b, _] = center(&tinted_highlight);
    assert!(b.saturating_sub(r) > 25, "{b} vs {r}");
    let high_red = render(State {
        mapped: true,
        ..highs
    })?;
    let high_alpha = render(State {
        channel: "a",
        mapped: true,
        ..highs
    })?;
    let [r, _, b, _] = center(&high_red);
    assert!(r.saturating_sub(b) > 20, "{r} vs {b}");
    assert!(r.saturating_sub(center(&high_alpha)[0]) > 25);
    assert_eq!(high_red.mip_levels_uploaded, high_alpha.mip_levels_uploaded);

    let shaded = State {
        look: "occlusion",
        ..initial
    };
    let occluded = render(shaded)?;
    let unoccluded = render(State {
        occlusion: 0.0,
        ..shaded
    })?;
    assert!(center(&unoccluded)[0].saturating_sub(center(&occluded)[0]) > 12);
    Ok(())
}

#[test]
fn authored_subsets_keep_material_picking_and_uv_sets_in_sync_without_vertex_uploads() -> TestResult
{
    use mesh_subsets_ui::MeshSubsetsDemo;

    const NAME: &str = "examples/puzzle3d/mesh_subsets.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("MeshSubsetsDemo")?;
    let generated = MeshSubsetsDemo::new();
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
    let mut app = weak.upgrade().ok_or("missing mesh subsets demo")?;
    let world_stamp = || -> TestResult<(u64, u64)> {
        let Value::RecordList(world) = dynamic.get("world")? else {
            return Err("missing world model".into());
        };
        Ok(world.model().edit_stamp())
    };

    struct Frame {
        pixels: [[u8; 4]; 3],
        hits: [String; 2],
        uploads: u64,
        draws: u64,
        submitted: u64,
    }
    let mut render = |app: &mut MeshSubsetsDemo| -> TestResult<Frame> {
        let before = gpu.scene_draw_stats();
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(
            png == interpreted.render(&mut preview_gpu)?,
            "mesh subsets backend mismatch"
        );
        let raster = xrack_assets::decode_png(&png)?;
        assert_eq!(raster.size, [600, 372]);
        let pixels = [164_usize, 300, 436].map(|x| {
            let offset = (160 * 600 + x) * 4;
            std::array::from_fn(|channel| raster.rgba[offset + channel])
        });
        let hits = [app.get_left_hit(), app.get_middle_hit()];
        for (name, hit) in ["left-hit", "middle-hit"].into_iter().zip(&hits) {
            assert_eq!(dynamic.get(name)?, Value::String(hit.clone()));
        }
        let after = gpu.scene_draw_stats();
        Ok(Frame {
            pixels,
            hits: hits.map(|hit| hit.to_string()),
            uploads: gpu.scene_mesh_uploads(),
            draws: after.color_draws - before.color_draws,
            submitted: after.color_vertices - before.color_vertices,
        })
    };

    let badge = [0xd8, 0x72, 0x49, 255];
    let surface = [0xd9, 0xdd, 0xe5, 255];
    let green = [0x19, 0xdc, 0x76, 255];
    let blue = [0x20, 0x52, 0xe8, 255];
    let clear = [0x22, 0x33, 0x4b, 255];
    let initial = render(&mut app)?;
    assert_eq!(initial.pixels, [badge, surface, green]);
    assert_eq!((initial.draws, initial.submitted), (3, 18));

    app.set_secondary_uv(false);
    dynamic.set("secondary-uv", Value::Bool(false))?;
    let uv0 = render(&mut app)?;
    assert_eq!(uv0.pixels, [badge, surface, blue]);
    assert_eq!(uv0.uploads, initial.uploads);
    app.set_secondary_uv(true);
    dynamic.set("secondary-uv", Value::Bool(true))?;

    app.set_hidden_badge(true);
    dynamic.set("hidden-badge", Value::Bool(true))?;
    let masked = render(&mut app)?;
    assert_eq!(masked.pixels, [clear, surface, green]);
    assert_eq!(masked.hits, ["", "tiles"]);
    let outer_stamp = world_stamp()?;
    app.invoke_move_badge();
    dynamic.invoke("move-badge", &[])?;
    assert_eq!(world_stamp()?, outer_stamp);
    let moved = render(&mut app)?;
    assert_eq!(moved.pixels, [surface, clear, green]);
    assert_eq!(moved.hits, ["tiles", ""]);
    assert_eq!(moved.uploads, initial.uploads);

    app.set_hidden_badge(false);
    dynamic.set("hidden-badge", Value::Bool(false))?;
    app.invoke_replace_segment(0, 12, 6, "badge".into());
    dynamic.invoke(
        "replace-segment",
        &[
            Value::Int(0),
            Value::Int(12),
            Value::Int(6),
            Value::String("badge".into()),
        ],
    )?;
    let merged = render(&mut app)?;
    assert_eq!(merged.pixels, [surface, badge, badge]);
    assert_eq!((merged.draws, merged.submitted), (2, 18));
    assert_eq!(merged.uploads, initial.uploads);

    app.invoke_replace_segment(1, 12, 6, "badge".into());
    dynamic.invoke(
        "replace-segment",
        &[
            Value::Int(1),
            Value::Int(12),
            Value::Int(6),
            Value::String("badge".into()),
        ],
    )?;
    let invalid = render(&mut app)?;
    assert_eq!(invalid.pixels, [clear; 3]);
    assert_eq!(invalid.hits, ["", ""]);
    app.invoke_replace_segment(1, 6, 6, "badge".into());
    dynamic.invoke(
        "replace-segment",
        &[
            Value::Int(1),
            Value::Int(6),
            Value::Int(6),
            Value::String("badge".into()),
        ],
    )?;
    let repaired = render(&mut app)?;
    assert_eq!(repaired.pixels, merged.pixels);
    assert_eq!(repaired.uploads, initial.uploads);

    app.set_duplicate(true);
    dynamic.set("duplicate", Value::Bool(true))?;
    let instances = render(&mut app)?;
    assert_eq!(instances.submitted, 2 * initial.submitted);
    assert_eq!(instances.uploads, initial.uploads);
    Ok(())
}
