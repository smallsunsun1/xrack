use crate::*;

#[test]
fn sky_named_uniform_edits_share_uploads_and_preserve_pipelines() -> TestResult {
    use program_sky_ui::ProgramSkyDemo;
    use xrack_runtime::{Color, Length, Transform2D};
    const SOURCE: &str = "examples/puzzle3d/program_sky.xr";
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
    let dynamic = program.create("ProgramSkyDemo")?;
    let generated = ProgramSkyDemo::new();
    let mut app = generated
        .as_weak()
        .upgrade()
        .ok_or("missing sky shader demo")?;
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
    let mut draw = || -> TestResult<_> {
        let png = aot.render(&mut gpu)?;
        assert!(
            png == interpreted.render(&mut preview_gpu)?,
            "named sky uniform backend mismatch"
        );
        let frame = xrack_assets::decode_png(png)?;
        let work = |renderer: &Renderer| {
            let stats = renderer.scene_draw_stats();
            [
                stats.sky_uniform_uploads,
                stats.sky_shader_pipeline_builds,
                stats.procedural_sky_generations,
                stats.screen_sky_dispatches,
            ]
        };
        assert_eq!(work(&gpu), work(&preview_gpu));
        let image = frame.rgba.as_chunks::<4>().0;
        Ok(([12, 153, 327].map(|x| image[480 * 116 + x]), work(&gpu)))
    };
    app.set_flat(true);
    dynamic.set("flat", Value::Bool(true))?;
    app.set_sky_mode(1);
    dynamic.set("sky-mode", Value::Int(1))?;
    app.set_texture_set(1);
    dynamic.set("texture-set", Value::Int(1))?;
    app.set_alternate_map(true);
    dynamic.set("alternate-map", Value::Bool(true))?;
    let (initial, work) = draw()?;
    assert_eq!(
        work,
        [1, 2, 1, 1],
        "cube and screen share the named uniform buffer"
    );
    app.set_sky_gain(0.35);
    dynamic.set("sky-gain", Value::Float(0.35))?;
    let (dimmed, work) = draw()?;
    assert!(dimmed[0][0] < initial[0][0]);
    assert_ne!(dimmed[1..], initial[1..]);
    assert_eq!(work, [2, 2, 2, 2]);
    app.set_sky_mode(2);
    dynamic.set("sky-mode", Value::Int(2))?;
    assert_eq!(draw()?, (dimmed, [2, 2, 2, 3]));
    let tint = Color(0x4080ffff);
    app.set_sky_tint(tint);
    dynamic.set("sky-tint", Value::Color(tint))?;
    let (tinted, work) = draw()?;
    assert_ne!(tinted[0], dimmed[0]);
    assert_eq!(work, [3, 2, 3, 4]);
    let transform = Transform2D::translation(Length(0.35), Length(0.0));
    app.set_sky_texture_transform(transform);
    dynamic.set("sky-texture-transform", Value::Transform2D(transform))?;
    let (shifted, work) = draw()?;
    assert_ne!(shifted[0], tinted[0]);
    assert_ne!(shifted[1..], tinted[1..]);
    assert_eq!(work, [4, 2, 4, 5]);
    Ok(())
}

#[test]
fn sky_prefilter_slices_keep_previous_lighting_and_publish_atomically() -> TestResult {
    use program_sky_ui::ProgramSkyDemo;
    const SOURCE: &str = "examples/puzzle3d/program_sky.xr";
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
    let dynamic = program.create("ProgramSkyDemo")?;
    let generated = ProgramSkyDemo::new();
    let mut app = generated
        .as_weak()
        .upgrade()
        .ok_or("missing sky shader demo")?;
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(xrack_renderer_wgpu::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let (mut gpu, mut preview_gpu) = (
        Renderer::with_device(device.clone())?,
        Renderer::with_device(device.clone())?,
    );
    app.set_flat(true);
    dynamic.set("flat", Value::Bool(true))?;
    app.set_samples(13);
    dynamic.set("samples", Value::Int(13))?;
    app.set_ibl_frames(3);
    dynamic.set("ibl-frames", Value::Int(3))?;
    let mut draw = || -> TestResult<_> {
        let png = aot.render_animated(&mut gpu)?;
        assert!(
            png == interpreted.render_animated(&mut preview_gpu)?,
            "sliced sky backend mismatch"
        );
        let frame = xrack_assets::decode_png(png)?;
        let work = |renderer: &Renderer| {
            let stats = renderer.scene_draw_stats();
            [stats.procedural_sky_filter_slices, stats.viewport_renders]
        };
        let pending = aot.next_frame_delay().is_some();
        assert_eq!(pending, interpreted.next_frame_delay().is_some());
        assert_eq!(work(&gpu), work(&preview_gpu));
        Ok((
            frame.rgba.as_chunks::<4>().0[..480 * 232].to_vec(),
            work(&gpu),
            pending,
        ))
    };
    let sample = |frame: &[[u8; 4]]| [12, 153, 327].map(|x| frame[480 * 116 + x]);
    let (cold, first, pending) = draw()?;
    assert!(pending);
    assert_eq!(first[0], 1);
    for slice in 2..=3 {
        let (frame, work, pending) = draw()?;
        assert!(pending);
        assert_eq!(frame, cold);
        assert_eq!(
            work,
            [slice, first[1]],
            "the frozen viewport can be retained"
        );
    }
    let (warm, built, pending) = draw()?;
    assert!(!pending);
    assert_eq!(built[0], 3);
    assert_eq!(sample(&cold)[0], sample(&warm)[0]);
    assert_ne!(sample(&cold)[1..], sample(&warm)[1..]);

    app.set_cool(true);
    dynamic.set("cool", Value::Bool(true))?;
    let (partial, work, pending) = draw()?;
    assert!(pending);
    assert_eq!(work[0], 4);
    assert_ne!(sample(&partial)[0], sample(&warm)[0]);
    assert_eq!(sample(&partial)[1..], sample(&warm)[1..]);

    app.set_sun_angle(1.0);
    dynamic.set("sun-angle", Value::Float(1.0))?;
    app.set_sun_angle(1.2);
    dynamic.set("sun-angle", Value::Float(1.2))?;
    for slice in 5..=6 {
        let (frame, work, pending) = draw()?;
        assert!(pending);
        assert_eq!(frame, partial);
        assert_eq!(work[0], slice);
    }
    let (first_cool, work, pending) = draw()?;
    assert!(pending, "the latest edit still needs its own filter");
    assert_eq!(work[0], 6);
    assert_ne!(sample(&first_cool)[1..], sample(&warm)[1..]);
    for slice in 7..=9 {
        let (_, work, pending) = draw()?;
        assert!(pending);
        assert_eq!(work[0], slice);
    }
    let (_, work, pending) = draw()?;
    assert!(!pending);
    assert_eq!(
        work[0], 9,
        "only the frozen request and the latest edit were filtered"
    );

    app.set_flat(false);
    dynamic.set("flat", Value::Bool(false))?;
    for slice in 10..=12 {
        let (_, work, pending) = draw()?;
        assert!(pending);
        assert_eq!(work[0], slice);
    }
    let (sliced, _, pending) = draw()?;
    assert!(!pending);
    let mut reference = ProgramSkyDemo::new();
    reference.set_cool(true);
    reference.set_samples(13);
    reference.set_sun_angle(1.2);
    let mut baseline = PreviewScene::new(Box::new(reference));
    let frame = xrack_assets::decode_png(baseline.render(&mut Renderer::with_device(device)?)?)?;
    assert_eq!(sliced, frame.rgba.as_chunks::<4>().0[..480 * 232]);
    Ok(())
}

#[test]
fn programmable_sky_shares_background_and_ibl_and_reuses_gpu_work() -> TestResult {
    use program_sky_ui::ProgramSkyDemo;
    const SOURCE: &str = "examples/puzzle3d/program_sky.xr";

    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let dynamic = program.create("ProgramSkyDemo")?;
    let generated = ProgramSkyDemo::new();
    let mut app = generated
        .as_weak()
        .upgrade()
        .ok_or("missing sky shader demo")?;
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
    let mut draw = || -> TestResult<_> {
        let png = aot.render(&mut gpu)?;
        assert!(
            png == interpreted.render(&mut preview_gpu)?,
            "programmable sky backend mismatch"
        );
        let frame = xrack_assets::decode_png(png)?;
        assert_eq!(frame.size, [480, 328]);
        let work = |renderer: &Renderer| {
            [
                renderer.scene_draw_stats().procedural_sky_generations,
                renderer.scene_environment_uploads(),
                renderer.scene_mesh_uploads(),
            ]
        };
        assert_eq!(work(&gpu), work(&preview_gpu));
        Ok((
            frame.rgba.as_chunks::<4>().0[..480 * 232].to_vec(),
            work(&gpu),
        ))
    };
    let sample = |frame: &[[u8; 4]]| [12, 153, 327].map(|x| frame[480 * 116 + x]);
    app.set_flat(true);
    dynamic.set("flat", Value::Bool(true))?;
    let (warm, first) = draw()?;
    assert_eq!(
        [first[0], first[1]],
        [1, 0],
        "visible sky and IBL share one cube"
    );
    for [r, _, b, _] in sample(&warm) {
        assert!(r > b.saturating_add(20), "warm sky contribution {r}, {b}");
    }
    app.set_view_yaw(4.0);
    dynamic.set("view-yaw", Value::Float(4.0))?;
    let (moved, work) = draw()?;
    assert_ne!(moved, warm);
    assert_eq!(work, first);
    app.set_view_yaw(0.0);
    dynamic.set("view-yaw", Value::Float(0.0))?;
    app.set_cool(true);
    dynamic.set("cool", Value::Bool(true))?;
    let (cool, changed) = draw()?;
    assert_eq!(changed, [first[0] + 1, first[1], first[2]]);
    for [r, _, b, _] in sample(&cool) {
        assert!(b > r.saturating_add(20), "cool sky contribution {r}, {b}");
    }
    app.set_horizon(1.0);
    dynamic.set("horizon", Value::Float(1.0))?;
    let (masked, mask_work) = draw()?;
    assert_eq!(sample(&masked)[0], sample(&cool)[0]);
    assert!(sample(&masked)[1][2] < sample(&cool)[1][2]);
    assert_eq!(mask_work[0], changed[0] + 1);
    app.set_horizon(0.0);
    dynamic.set("horizon", Value::Float(0.0))?;
    app.set_show_sky(false);
    dynamic.set("show-sky", Value::Bool(false))?;
    let (hidden, work) = draw()?;
    assert_ne!(sample(&hidden)[0], sample(&cool)[0]);
    assert_eq!(sample(&hidden)[1..], sample(&cool)[1..]);
    assert_eq!(work, mask_work);

    app.set_show_sky(true);
    dynamic.set("show-sky", Value::Bool(true))?;
    app.set_light_sky(false);
    dynamic.set("light-sky", Value::Bool(false))?;
    let (background, work) = draw()?;
    assert_eq!(sample(&background)[0], sample(&cool)[0]);
    assert_ne!(sample(&background)[1..], sample(&cool)[1..]);
    assert_eq!(work, mask_work);
    app.set_flat(false);
    dynamic.set("flat", Value::Bool(false))?;
    let (_, work) = draw()?;
    assert_eq!(
        work[0],
        mask_work[0] + 1,
        "a new backdrop only evaluates radiance"
    );
    app.set_sky_blur(0.6);
    dynamic.set("sky-blur", Value::Float(0.6))?;
    let (_, blurred) = draw()?;
    assert_eq!(blurred[0], work[0] + 1);
    app.set_sky_blur(0.0);
    dynamic.set("sky-blur", Value::Float(0.0))?;
    let (_, clear) = draw()?;
    assert_eq!(
        clear, blurred,
        "mips can supply the unblurred background too"
    );
    Ok(())
}

#[test]
fn procedural_sky_lights_diffuse_and_specular_surfaces_and_reuses_gpu_cubes() -> TestResult {
    use procedural_sky_ui::ProceduralSkyDemo;

    const SOURCE: &str = "examples/puzzle3d/procedural_sky.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let dynamic = program.create("ProceduralSkyDemo")?;
    let generated = ProceduralSkyDemo::new();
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
        procedural: bool,
        evening: bool,
        backdrop: bool,
        latitude: f64,
        turn: f64,
        energy: f64,
        sun: f64,
        resolution: i64,
    }
    let base = State {
        procedural: true,
        evening: false,
        backdrop: true,
        latitude: 14.0,
        turn: 0.0,
        energy: 1.0,
        sun: 18.0,
        resolution: 64,
    };
    let mut draw = |state: State| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing procedural sky demo")?;
        app.set_procedural(state.procedural);
        app.set_evening(state.evening);
        app.set_backdrop(state.backdrop);
        app.set_latitude(state.latitude);
        app.set_turn(state.turn);
        app.set_energy(state.energy);
        app.set_sun_energy(state.sun);
        app.set_resolution(state.resolution);
        for (field, value) in [
            ("procedural", Value::Bool(state.procedural)),
            ("evening", Value::Bool(state.evening)),
            ("backdrop", Value::Bool(state.backdrop)),
            ("latitude", Value::Float(state.latitude)),
            ("turn", Value::Float(state.turn)),
            ("energy", Value::Float(state.energy)),
            ("sun-energy", Value::Float(state.sun)),
            ("resolution", Value::Int(state.resolution)),
        ] {
            dynamic.set(field, value)?;
        }
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(png.as_slice() == interpreted.render(&mut preview_gpu)?);
        let work = |renderer: &Renderer| {
            [
                renderer.scene_draw_stats().procedural_sky_generations,
                renderer.scene_environment_uploads(),
                renderer.scene_mesh_uploads(),
            ]
        };
        assert_eq!(work(&gpu), work(&preview_gpu));
        let raster = xrack_assets::decode_png(&png)?;
        assert_eq!(raster.size, [420, 256]);
        Ok((
            raster.rgba.as_chunks::<4>().0[..420 * 202].to_vec(),
            work(&gpu),
        ))
    };
    let (day, uploaded) = draw(base)?;
    let meshes = uploaded[2];
    assert_eq!(uploaded, [1, 0, meshes]);
    assert_eq!(draw(base)?, (day.clone(), uploaded));
    let backgrounds = |frame: &[[u8; 4]]| {
        (0..72)
            .flat_map(|y| frame[y * 420 + 145..y * 420 + 275].iter().copied())
            .collect::<Vec<_>>()
    };
    let patch = |frame: &[[u8; 4]], x: usize| {
        (99..118)
            .flat_map(|y| frame[420 * y + x - 6..420 * y + x + 6].iter().copied())
            .collect::<Vec<_>>()
    };
    let (hidden, counts) = draw(State {
        backdrop: false,
        ..base
    })?;
    assert_eq!(counts, uploaded);
    assert_ne!(backgrounds(&day), backgrounds(&hidden));
    for x in [157, 263] {
        assert_eq!(patch(&day, x), patch(&hidden, x));
    }
    let (warm, counts) = draw(State {
        evening: true,
        backdrop: false,
        ..base
    })?;
    assert_eq!(counts, [2, 0, meshes]);
    for x in [157, 263] {
        assert_ne!(patch(&warm, x), patch(&hidden, x), "surface at {x}");
    }

    let (no_sun, counts) = draw(State { sun: 0.0, ..base })?;
    assert_eq!(counts, [3, 0, meshes]);
    let peak = |pixels: &[[u8; 4]]| {
        backgrounds(pixels)
            .into_iter()
            .map(|pixel| pixel[0])
            .max()
            .unwrap_or(0)
    };
    assert!(peak(&day) > peak(&no_sun) + 65);
    let (turned, counts) = draw(State { turn: 25.0, ..base })?;
    assert_eq!(counts, [3, 0, meshes]);
    assert_ne!(backgrounds(&turned), backgrounds(&day));
    let (dimmed, counts) = draw(State {
        energy: 0.4,
        ..base
    })?;
    assert_eq!(counts, [3, 0, meshes]);
    assert_ne!(patch(&dimmed, 157), patch(&day, 157));
    let (high, counts) = draw(State {
        resolution: 128,
        ..base
    })?;
    assert_eq!(counts, [4, 0, meshes]);
    assert_eq!(backgrounds(&high), backgrounds(&day));
    let (studio, counts) = draw(State {
        procedural: false,
        ..base
    })?;
    assert_eq!(counts, [4, 1, meshes]);
    assert_ne!(backgrounds(&studio), backgrounds(&day));
    assert_eq!(draw(base)?, (day, [4, 1, meshes]));
    Ok(())
}

#[test]
fn fog_shapes_and_world_height_profiles_share_extinction_in_both_backends() -> TestResult {
    use fog_profiles_ui::FogProfilesDemo;
    use xrack_runtime::{
        Color,
        scene3d::{Point3D, linear_color},
    };

    const NAME: &str = "examples/puzzle3d/fog_profiles.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("FogProfilesDemo")?;
    let app = FogProfilesDemo::new();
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
    #[derive(Clone, Copy)]
    struct Case {
        profiles: bool,
        shape: &'static str,
        angle: f64,
        pitch: f64,
        height: f64,
        height_end: f64,
        flipped: bool,
        overlap: bool,
        reversed: bool,
        lit: bool,
    }
    let plain = Case {
        profiles: false,
        shape: "box",
        angle: 0.0,
        pitch: 0.0,
        height: 0.35,
        height_end: -0.35,
        flipped: false,
        overlap: false,
        reversed: false,
        lit: false,
    };
    let mut render = |case: Case| -> TestResult<(xrack_assets::Raster, u64)> {
        let mut app = weak.upgrade().ok_or("missing fog profile scene")?;
        app.set_profiles(case.profiles);
        app.set_shape(case.shape.into());
        app.set_angle(case.angle);
        app.set_camera_pitch(case.pitch);
        app.set_height_start(case.height);
        app.set_height_end(case.height_end);
        app.set_flipped(case.flipped);
        app.set_overlap(case.overlap);
        app.set_reversed(case.reversed);
        app.set_lit(case.lit);
        for (name, value) in [
            ("profiles", Value::Bool(case.profiles)),
            ("shape", Value::String(case.shape.into())),
            ("angle", Value::Float(case.angle)),
            ("camera-pitch", Value::Float(case.pitch)),
            ("height-start", Value::Float(case.height)),
            ("height-end", Value::Float(case.height_end)),
            ("flipped", Value::Bool(case.flipped)),
            ("overlap", Value::Bool(case.overlap)),
            ("reversed", Value::Bool(case.reversed)),
            ("lit", Value::Bool(case.lit)),
        ] {
            dynamic.set(name, value)?;
        }
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(png.as_slice() == interpreter.render(&mut other_gpu)?);
        Ok((
            xrack_assets::decode_png(&png)?,
            gpu.scene_draw_stats().viewport_cache_hits,
        ))
    };
    let pixel = |raster: &xrack_assets::Raster, [x, y]: [usize; 2]| -> [u8; 4] {
        let offset = (y * raster.size[0] as usize + x) * 4;
        std::array::from_fn(|axis| raster.rgba[offset + axis])
    };
    let camera = SceneCamera::new(0.0, 0.0, 10.0, [600.0, 356.0]).ok_or("camera")?;
    let sample = |raster: &xrack_assets::Raster, x, y| {
        let at = camera.project(Point3D::new(x, y, 0.0)).point;
        pixel(raster, [at.x.0 as usize, at.y.0 as usize])
    };
    let (box_upright, _) = render(plain)?;
    let background = pixel(&box_upright, [0, 0]);
    let (box_tilted, _) = render(Case {
        angle: 45.0,
        ..plain
    })?;
    assert_eq!(sample(&box_upright, 1.85, 1.6), background);
    assert_ne!(sample(&box_tilted, 1.85, 1.6), background);
    assert_eq!(sample(&box_tilted, 1.85, -1.6), background);
    let (sphere_upright, _) = render(Case {
        shape: "sphere",
        ..plain
    })?;
    let (sphere_tilted, _) = render(Case {
        angle: 45.0,
        shape: "sphere",
        ..plain
    })?;
    assert_eq!(sample(&sphere_upright, 1.85, 1.6), background);
    assert_ne!(sample(&sphere_tilted, 1.85, 1.6), background);

    let height = Case {
        profiles: true,
        ..plain
    };
    let (graded, _) = render(height)?;
    let (inverted, _) = render(Case {
        flipped: true,
        ..height
    })?;
    assert_eq!(sample(&graded, 0.0, 0.85), background);
    assert_eq!(sample(&inverted, 0.0, -0.85), background);
    assert_eq!(
        sample(&graded, 0.0, -0.85),
        sample(&box_upright, 0.0, -0.85)
    );
    assert_eq!(
        sample(&inverted, 0.0, 0.85),
        sample(&box_upright, 0.0, 0.85)
    );
    let (equal_planes, _) = render(Case {
        height_end: height.height,
        ..height
    })?;
    assert!(equal_planes.rgba[..600 * 356 * 4] == box_upright.rgba[..600 * 356 * 4]);

    // Through the center ray at 25 degrees, the box is 2/cos(25) units deep.
    // The symmetric profile crosses both ramp planes, with average density 0.35.
    let (looking_down, _) = render(Case {
        pitch: 25.0,
        ..height
    })?;
    let actual = pixel(&looking_down, [300, 178]);
    let transmission = (-0.7_f32 / 25.0_f32.to_radians().cos()).exp();
    let rgb = linear_color(Color(0x203346ff));
    let tint = linear_color(Color(0x71cee4ff));
    for axis in 0..3 {
        let channel = tint[axis] + (rgb[axis] - tint[axis]) * transmission;
        let expected = (1.055 * channel.powf(1.0 / 2.4) - 0.055) * 255.0;
        assert!(
            (f32::from(actual[axis]) - expected).abs() <= 2.0,
            "{actual:?}"
        );
    }

    let mixed = Case {
        pitch: 25.0,
        angle: -22.0,
        overlap: true,
        ..height
    };
    let (combined, _) = render(mixed)?;
    let (reversed, _) = render(Case {
        reversed: true,
        ..mixed
    })?;
    let viewport = &combined.rgba[..600 * 356 * 4];
    assert!(
        viewport
            .iter()
            .zip(&reversed.rgba)
            .all(|(&a, &b)| a.abs_diff(b) <= 1)
    );
    let lit = Case { lit: true, ..mixed };
    let (scatter, cold) = render(lit)?;
    assert!(scatter.rgba[..viewport.len()] != *viewport);
    let (warm, cache) = render(lit)?;
    assert!(warm.rgba == scatter.rgba);
    assert_eq!(cache, cold + 1);
    Ok(())
}

#[test]
fn local_fog_integrates_space_up_to_the_visible_surface_in_both_backends() -> TestResult {
    use volumetric_fog_ui::VolumetricFogDemo;
    use xrack_runtime::{
        Color,
        scene3d::{Point3D, linear_color},
    };

    const NAME: &str = "examples/puzzle3d/volumetric_fog.xr";
    const VIEW_BYTES: usize = 600 * 354 * 4;
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("VolumetricFogDemo")?;
    let app = VolumetricFogDemo::new();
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
    let camera = SceneCamera::new(0.0, 0.0, 10.0, [600.0, 354.0]).ok_or("camera")?;
    let sample = |pixels: &[u8], position| {
        let point = camera.project(position).point;
        let offset = (point.y.0 as usize * 600 + point.x.0 as usize) * 4;
        <[u8; 4]>::try_from(&pixels[offset..offset + 4])
    };
    let front = Point3D::new(-0.84, 0.16, 3.5);
    let inside = Point3D::new(0.3, -0.12, 1.1);
    let back = Point3D::new(1.25, -0.2, -2.7);
    let render = |aot: &mut PreviewScene,
                  interpreter: &mut PreviewScene,
                  gpu: &mut Renderer,
                  other_gpu: &mut Renderer|
     -> TestResult<Vec<u8>> {
        let png = aot.render(gpu)?.to_vec();
        assert!(png.as_slice() == interpreter.render(other_gpu)?);
        Ok(xrack_assets::decode_png(&png)?.rgba[..VIEW_BYTES].to_vec())
    };
    let mut app = weak.upgrade().ok_or("missing volume fog example")?;
    app.set_fog_enabled(false);
    dynamic.set("fog-enabled", Value::Bool(false))?;
    let plain = render(&mut aot, &mut interpreter, &mut gpu, &mut other_gpu)?;
    let uploads = [gpu.scene_mesh_uploads(), gpu.scene_instance_uploads()];
    let draws = gpu.scene_draw_stats().color_draws;

    app.set_fog_enabled(true);
    dynamic.set("fog-enabled", Value::Bool(true))?;
    let fog = render(&mut aot, &mut interpreter, &mut gpu, &mut other_gpu)?;
    assert_eq!(sample(&fog, front)?, sample(&plain, front)?);
    assert_ne!(sample(&fog, inside)?, sample(&plain, inside)?);
    assert_ne!(sample(&fog, back)?, sample(&plain, back)?);
    assert_eq!(fog[..4], plain[..4]);
    assert_eq!(app.get_picked(), "front");
    assert_eq!(dynamic.get("picked")?, Value::String("front".into()));
    assert_eq!(
        [gpu.scene_mesh_uploads(), gpu.scene_instance_uploads()],
        uploads
    );
    assert_eq!(gpu.scene_draw_stats().color_draws - draws, draws);

    let before = gpu.scene_draw_stats();
    assert_eq!(
        fog,
        render(&mut aot, &mut interpreter, &mut gpu, &mut other_gpu)?
    );
    assert_eq!(
        gpu.scene_draw_stats().viewport_cache_hits,
        before.viewport_cache_hits + 1
    );

    app.set_reverse_list(true);
    dynamic.set("reverse-list", Value::Bool(true))?;
    let reversed = render(&mut aot, &mut interpreter, &mut gpu, &mut other_gpu)?;
    assert!(reversed.iter().zip(&fog).all(|(&a, &b)| a.abs_diff(b) <= 1));

    app.set_view_mask(1);
    dynamic.set("view-mask", Value::Int(1))?;
    let first_layer = render(&mut aot, &mut interpreter, &mut gpu, &mut other_gpu)?;
    assert_ne!(sample(&first_layer, back)?, sample(&fog, back)?);
    app.set_overlap(false);
    app.set_view_mask(3);
    dynamic.set("overlap", Value::Bool(false))?;
    dynamic.set("view-mask", Value::Int(3))?;
    let one_volume = render(&mut aot, &mut interpreter, &mut gpu, &mut other_gpu)?;
    assert!(one_volume == first_layer);

    app.set_geometry(false);
    dynamic.set("geometry", Value::Bool(false))?;
    let empty = render(&mut aot, &mut interpreter, &mut gpu, &mut other_gpu)?;
    assert_ne!(sample(&empty, front)?, sample(&plain, front)?);
    assert_eq!(empty[..4], plain[..4]);
    let center = sample(&empty, Point3D::new(0.0, 0.0, 0.0))?;
    let transmission = (-2.0_f32 * 0.65).exp();
    let background = linear_color(Color(0x203346ff));
    let fog = linear_color(Color(0x65c7e0ff));
    for axis in 0..3 {
        let expected = fog[axis] + (background[axis] - fog[axis]) * transmission;
        let srgb = (1.055 * expected.powf(1.0 / 2.4) - 0.055) * 255.0;
        assert!((f32::from(center[axis]) - srgb).abs() <= 2.0, "{center:?}");
    }
    app.set_hdr_sky(true);
    dynamic.set("hdr-sky", Value::Bool(true))?;
    let hdr_with_fog = render(&mut aot, &mut interpreter, &mut gpu, &mut other_gpu)?;
    app.set_fog_enabled(false);
    dynamic.set("fog-enabled", Value::Bool(false))?;
    let hdr_sky = render(&mut aot, &mut interpreter, &mut gpu, &mut other_gpu)?;
    assert_eq!(hdr_with_fog[..4], hdr_sky[..4]);
    assert_ne!(
        sample(&hdr_with_fog, Point3D::new(0.0, 0.0, 0.0))?,
        sample(&hdr_sky, Point3D::new(0.0, 0.0, 0.0))?
    );
    Ok(())
}

#[test]
fn fog_profiles_update_material_color_and_reuse_geometry_in_both_backends() -> TestResult {
    use fog_ui::SceneFogDemo;
    use xrack_runtime::scene3d::Point3D;

    const NAME: &str = "examples/puzzle3d/fog.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("SceneFogDemo")?;
    let app = SceneFogDemo::new();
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
    let camera = SceneCamera::new(17.0, 11.0, 10.0, [600.0, 354.0]).ok_or("missing camera")?;
    let sample_points = [
        Point3D::new(-1.65, -0.47, 1.35),
        Point3D::new(-1.65, 1.52, 1.35),
        Point3D::new(1.55, -0.47, -3.15),
    ]
    .map(|point| camera.project(point).point);
    #[derive(Clone, Copy)]
    struct Profile {
        height: bool,
        depth: bool,
        transmit: bool,
        reversed: bool,
        height_curve: f64,
        depth_curve: f64,
        height_end: f64,
    }
    let clear = Profile {
        height: false,
        depth: false,
        transmit: false,
        reversed: false,
        height_curve: 1.0,
        depth_curve: 1.0,
        height_end: -0.9,
    };
    let mut render = |profile: Profile| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing fog demo")?;
        app.set_height_fog(profile.height);
        app.set_depth_fog(profile.depth);
        app.set_light_transmission(profile.transmit);
        app.set_reversed(profile.reversed);
        app.set_height_curve(profile.height_curve);
        app.set_depth_curve(profile.depth_curve);
        app.set_height_end(profile.height_end);
        for (name, value) in [
            ("height-fog", Value::Bool(profile.height)),
            ("depth-fog", Value::Bool(profile.depth)),
            ("light-transmission", Value::Bool(profile.transmit)),
            ("reversed", Value::Bool(profile.reversed)),
            ("height-curve", Value::Float(profile.height_curve)),
            ("depth-curve", Value::Float(profile.depth_curve)),
            ("height-end", Value::Float(profile.height_end)),
        ] {
            dynamic.set(name, value)?;
        }
        let image = generated.render(&mut aot_gpu)?.to_vec();
        assert!(image.as_slice() == interpreted.render(&mut interpreter_gpu)?);
        assert_eq!(app.get_picked(), "near-high");
        assert_eq!(dynamic.get("picked")?, Value::String("near-high".into()));
        let rgba = xrack_assets::decode_png(&image)?.rgba;
        let sample = |x, y| {
            let i = 4 * (600 * y + x);
            [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
        };
        let pixels = sample_points.map(|point| sample(point.x.0 as usize, point.y.0 as usize));
        let stats = aot_gpu.scene_draw_stats();
        Ok((
            pixels,
            sample(8, 8),
            [
                aot_gpu.scene_mesh_uploads(),
                aot_gpu.scene_instance_uploads(),
                stats.viewport_renders,
                stats.viewport_cache_hits,
                stats.color_draws,
            ],
        ))
    };

    let (plain, sky, cold) = render(clear)?;
    let (_, _, warm) = render(clear)?;
    assert_eq!(warm[2], cold[2]);
    assert_eq!(warm[3], cold[3] + 1);
    let check = |after: [u64; 5]| {
        assert_eq!(after[..2], cold[..2], "fog only updates viewport shading");
    };
    let height = Profile {
        height: true,
        ..clear
    };
    let (low_fog, background, updated) = render(height)?;
    assert_eq!(background, sky);
    assert_eq!(
        updated[4] - warm[4],
        cold[4],
        "fog uses the regular color draws"
    );
    check(updated);
    assert!(low_fog[0][0] < plain[0][0]);
    assert_eq!(low_fog[1], plain[1]);
    let (curved, _, updated) = render(Profile {
        height_curve: 3.0,
        ..height
    })?;
    check(updated);
    assert!(curved[0][0] > low_fog[0][0]);

    let (inverted, _, _) = render(Profile {
        reversed: true,
        height_end: -0.15,
        ..height
    })?;
    assert_eq!(inverted[0], plain[0]);
    assert!(inverted[1][0] < plain[1][0]);
    let (degenerate, _, _) = render(Profile {
        height_end: 0.95,
        ..height
    })?;
    assert_eq!(degenerate, plain);

    let depth = Profile {
        depth: true,
        ..clear
    };
    let (distance, _, _) = render(depth)?;
    assert!(distance[2][0] < plain[2][0]);
    let (curved_depth, _, _) = render(Profile {
        depth_curve: 3.0,
        ..depth
    })?;
    assert!(curved_depth[2][0] > distance[2][0]);
    let (luminous, _, _) = render(Profile {
        transmit: true,
        ..depth
    })?;
    assert!(luminous[2][0] > distance[2][0]);
    let (together, _, final_stats) = render(Profile {
        height: true,
        ..depth
    })?;
    assert!(together[0][0] <= distance[0][0].min(low_fog[0][0]));
    check(final_stats);
    Ok(())
}

#[test]
fn viewport_quality_resolves_coverage_and_fogs_by_depth_in_both_backends() -> TestResult {
    const NAME: &str = "examples/puzzle3d/quality.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("QualityDemo")?;
    let app = quality_ui::QualityDemo::new();
    let weak = app.as_weak();
    let mut generated = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;

    let mut render = |smooth, fog, hdr, show_glass, far| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing viewport quality demo")?;
        app.set_smooth(smooth);
        app.set_fog(fog);
        app.set_hdr(hdr);
        app.set_show_glass(show_glass);
        app.set_fog_far(far);
        for (name, value) in [
            ("smooth", Value::Bool(smooth)),
            ("fog", Value::Bool(fog)),
            ("hdr", Value::Bool(hdr)),
            ("show-glass", Value::Bool(show_glass)),
            ("fog-far", Value::Float(far)),
        ] {
            dynamic.set(name, value)?;
        }
        let before = renderer.scene_draw_stats();
        let image = generated.render(&mut renderer)?.to_vec();
        let after = renderer.scene_draw_stats();
        assert!(
            image.as_slice() == interpreted.render(&mut renderer)?,
            "viewport quality AOT and interpreter pixels differ"
        );
        assert_eq!(
            after.multisample_resolves - before.multisample_resolves,
            u64::from(smooth)
        );
        assert_eq!(app.get_picked(), "near");
        assert_eq!(dynamic.get("picked")?, Value::String("near".into()));
        Ok((
            xrack_assets::decode_png(&image)?,
            after.color_draws - before.color_draws,
            renderer.scene_instance_uploads(),
        ))
    };

    let [width, height] = [480, 248];
    let (baseline, draws, uploads) = render(false, false, false, false, 10.0)?;
    let (msaa, msaa_draws, after_msaa) = render(true, false, false, false, 10.0)?;
    assert_eq!(baseline.size, [480, 300]);
    assert_eq!(
        draws, msaa_draws,
        "MSAA resolves in the existing color pass"
    );
    assert_eq!(
        uploads, after_msaa,
        "MSAA reuses populated instance buffers"
    );
    let background = [0x17, 0x23, 0x33, 0xff];
    let viewport_bytes = width * height * 4;
    let (single_pixels, _) = baseline.rgba[..viewport_bytes].as_chunks::<4>();
    let (multi_pixels, _) = msaa.rgba[..viewport_bytes].as_chunks::<4>();
    let new_coverage = single_pixels
        .iter()
        .zip(multi_pixels)
        .filter(|(single, multi)| **single == background && **multi != background)
        .count();
    assert!(
        new_coverage > 20,
        "subpixel silhouette coverage: {new_coverage}"
    );

    let sample = |image: &xrack_assets::Raster, x, y| {
        let offset = 4 * (width * y + x);
        let color: [u8; 4] = std::array::from_fn(|index| image.rgba[offset + index]);
        color
    };
    let (fog, fog_draws, after_fog) = render(false, true, false, false, 10.0)?;
    assert_eq!(sample(&fog, 0, 0), background);
    assert_eq!(sample(&fog, 160, 124), sample(&baseline, 160, 124));
    assert_eq!(sample(&fog, 305, 124), [0x4e, 0x80, 0xb3, 0xff]);
    assert_ne!(sample(&baseline, 305, 124), sample(&fog, 305, 124));
    assert_eq!(draws, fog_draws);
    assert_eq!(uploads, after_fog);
    let (empty_range, _, _) = render(false, true, false, false, 8.0)?;
    assert!(baseline.rgba[..viewport_bytes] == empty_range.rgba[..viewport_bytes]);

    // An HDR sky and a blended glTF material must share the same resolve.
    let (hdr, hdr_draws, hdr_uploads) = render(false, true, true, true, 10.0)?;
    let (hdr_msaa, hdr_msaa_draws, hdr_msaa_uploads) = render(true, true, true, true, 10.0)?;
    assert!(hdr_draws > draws, "the blended material is drawn");
    assert_eq!(hdr_draws, hdr_msaa_draws);
    assert_eq!(hdr_uploads, hdr_msaa_uploads);
    assert_eq!(sample(&hdr, 240, 124), sample(&hdr_msaa, 240, 124));
    assert!(hdr.rgba[..viewport_bytes] != hdr_msaa.rgba[..viewport_bytes]);
    eprintln!("4× MSAA added subpixel coverage to {new_coverage} silhouette pixels");
    Ok(())
}

#[test]
fn capture_color_formats_keep_attachment_sizes_and_separate_incompatible_aliases() -> TestResult {
    use capture_composite_ui::CaptureCompositeDemo;

    const NAME: &str = "examples/puzzle3d/capture_composite.xr";
    const PIXELS: u64 = 480 * 288;
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("CaptureCompositeDemo")?;
    let mut app = CaptureCompositeDemo::new();
    app.set_offscreen_composition(true);
    app.set_compare_capture_alias(true);
    app.set_weighted(true);
    for field in ["offscreen-composition", "compare-capture-alias", "weighted"] {
        dynamic.set(field, Value::Bool(true))?;
    }
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut other_gpu) = (renderer()?, renderer()?);
    let format_bytes = |format: wgpu::TextureFormat, fallback| {
        if output_format_supported(&gpu, format, true) {
            u64::from(format.block_copy_size(None).expect("color texel"))
        } else {
            fallback
        }
    };
    let r16 = format_bytes(wgpu::TextureFormat::R16Unorm, 1);
    let r32f = format_bytes(wgpu::TextureFormat::R32Float, 2);
    let rg32f = format_bytes(wgpu::TextureFormat::Rg32Float, 4);
    let rgba32f = format_bytes(wgpu::TextureFormat::Rgba32Float, 8);
    let mut draw = || -> TestResult<([[u8; 3]; 2], [u64; 6])> {
        let image = aot.render(&mut gpu)?;
        assert!(image == interpreted.render(&mut other_gpu)?);
        let image = xrack_assets::decode_png(image)?;
        let pixels = [220, 72].map(|x| {
            let start = 4 * (144 * 480 + x);
            std::array::from_fn(|channel| image.rgba[start + channel])
        });
        let counts = |renderer: &Renderer| {
            let stats = renderer.scene_draw_stats();
            [
                stats.scene_capture_passes,
                stats.scene_capture_bytes_allocated,
                stats.mesh_vertex_bytes_uploaded,
                stats.transparency_composites,
                stats.transmission_captures,
                stats.transmission_mip_passes,
            ]
        };
        let work = counts(&gpu);
        assert_eq!(work, counts(&other_gpu));
        Ok((pixels, work))
    };
    let (hdr, mut work) = draw()?;
    assert!(
        hdr[0][2] > hdr[0][0] + 60 && work[3] > 0,
        "{hdr:?} {work:?}"
    );
    let mut app = weak.upgrade().ok_or("missing capture composition demo")?;
    for (format, channels, bytes) in [
        ("rgba8", 3, 4),
        ("r16", 1, r16),
        ("rg32f", 2, rg32f),
        ("r32f", 1, r32f),
        ("rgba32f", 3, rgba32f),
        ("r8", 1, 1),
        ("r16f", 1, 2),
        ("rg8", 2, 2),
        ("rg16f", 2, 4),
        ("rgba16f", 3, 8),
    ] {
        app.set_capture_color_format(format.into());
        dynamic.set("capture-color-format", Value::String(format.into()))?;
        let (pixels, next) = draw()?;
        for (actual, reference) in pixels.into_iter().zip(hdr) {
            assert!(
                actual[..channels]
                    .iter()
                    .zip(&reference[..channels])
                    .all(|(&a, &b)| a.abs_diff(b) <= 6),
                "{format} {pixels:?} {hdr:?}"
            );
            assert!(actual[channels..].iter().all(|&channel| channel == 0));
        }
        assert_eq!(
            next,
            [
                work[0] + 1,
                work[1] + PIXELS * bytes,
                work[2],
                work[3] + 1,
                work[4],
                work[5],
            ],
            "{format} only recreates the shared color attachment"
        );
        assert_eq!(draw()?.1, next);
        work = next;
    }

    app.set_capture_alias_color_format("r8".into());
    dynamic.set("capture-alias-color-format", Value::String("r8".into()))?;
    let (distinct, split) = draw()?;
    assert_eq!(
        distinct[0],
        [255, 0, 255],
        "shader sees distinct alias data"
    );
    assert_eq!(split[0], work[0] + 1);
    assert_eq!(split[1], work[1] + PIXELS);
    app.set_compare_capture_alias(false);
    dynamic.set("compare-capture-alias", Value::Bool(false))?;

    app.set_capture_refractive(true);
    app.set_glass_depth(2.0);
    app.set_share_depth(false);
    dynamic.set("capture-refractive", Value::Bool(true))?;
    dynamic.set("glass-depth", Value::Float(2.0))?;
    dynamic.set("share-depth", Value::Bool(false))?;
    let (_, transmission) = draw()?;
    assert!(transmission[4] > split[4] && transmission[5] > split[5]);
    app.set_capture_color_format("r16f".into());
    dynamic.set("capture-color-format", Value::String("r16f".into()))?;
    let (reduced, refracted) = draw()?;
    assert_eq!(reduced[0][1..], [0, 0]);
    assert_eq!(refracted[1], transmission[1] + PIXELS * 2);
    assert_eq!(refracted[2], transmission[2]);
    assert!(refracted[4] > transmission[4] && refracted[5] > transmission[5]);
    assert_eq!(draw()?.1, refracted);
    Ok(())
}
