use crate::*;

#[test]
fn probe_orientation_and_horizon_adjust_ibl_and_preserve_captured_cubemaps() -> TestResult {
    use probe_controls_ui::ProbeControlsDemo;

    const SOURCE: &str = "examples/puzzle3d/probe_controls.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let dynamic = program.create("ProbeControlsDemo")?;
    let generated = ProbeControlsDemo::new();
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
        pitch: f64,
        roll: f64,
        horizon: f64,
        local: i64,
        local_pitch: f64,
        local_roll: f64,
        independent: bool,
        procedural: bool,
    }
    let base = State {
        pitch: 0.0,
        roll: 0.0,
        horizon: 0.0,
        local: 0,
        local_pitch: 0.0,
        local_roll: 0.0,
        independent: true,
        procedural: false,
    };
    let mut draw = |state: State| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing probe controls example")?;
        app.set_pitch(state.pitch);
        app.set_roll(state.roll);
        app.set_horizon(state.horizon);
        app.set_local(state.local);
        app.set_local_pitch(state.local_pitch);
        app.set_local_roll(state.local_roll);
        app.set_independent(state.independent);
        app.set_procedural(state.procedural);
        for (name, value) in [
            ("pitch", Value::Float(state.pitch)),
            ("roll", Value::Float(state.roll)),
            ("horizon", Value::Float(state.horizon)),
            ("local", Value::Int(state.local)),
            ("local-pitch", Value::Float(state.local_pitch)),
            ("local-roll", Value::Float(state.local_roll)),
            ("independent", Value::Bool(state.independent)),
            ("procedural", Value::Bool(state.procedural)),
        ] {
            dynamic.set(name, value)?;
        }
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(png.as_slice() == interpreted.render(&mut preview_gpu)?);
        let work = |gpu: &Renderer| {
            let stats = gpu.scene_draw_stats();
            [
                gpu.scene_environment_uploads(),
                stats.environment_horizon_prefilters,
                stats.procedural_sky_generations,
                stats.reflection_cubemap_updates,
            ]
        };
        assert_eq!(work(&gpu), work(&preview_gpu));
        let image = xrack_assets::decode_png(&png)?;
        assert_eq!(image.size, [420, 256]);
        Ok((
            image.rgba.as_chunks::<4>().0[..420 * 202].to_vec(),
            work(&gpu),
        ))
    };
    let background = |frame: &[[u8; 4]]| {
        (0..68)
            .flat_map(|y| frame[420 * y + 136..420 * y + 284].iter().copied())
            .collect::<Vec<_>>()
    };
    let surface = |frame: &[[u8; 4]], x: usize| {
        (111..137)
            .flat_map(|y| frame[420 * y + x - 7..420 * y + x + 7].iter().copied())
            .collect::<Vec<_>>()
    };
    let luminance = |pixels: &[[u8; 4]]| -> u64 {
        pixels
            .iter()
            .map(|p| 3 * u64::from(p[0]) + 6 * u64::from(p[1]) + u64::from(p[2]))
            .sum()
    };
    let (plain, counts) = draw(base)?;
    assert_eq!(counts, [1, 0, 0, 0]);
    for rotated in [
        State {
            pitch: 48.0,
            ..base
        },
        State { roll: 83.0, ..base },
    ] {
        let (image, counts) = draw(rotated)?;
        assert_eq!(counts, [1, 0, 0, 0]);
        assert_eq!(background(&plain), background(&image));
        for x in [157, 263] {
            assert_ne!(surface(&plain, x), surface(&image, x), "{x}");
        }
    }
    let masked = State {
        horizon: 1.0,
        ..base
    };
    let (upper, counts) = draw(masked)?;
    assert_eq!(counts, [1, 1, 0, 0]);
    assert_eq!(background(&plain), background(&upper));
    for x in [157, 263] {
        assert!(
            luminance(&surface(&upper, x)) < luminance(&surface(&plain, x)),
            "{x}"
        );
    }
    assert_eq!(draw(masked)?, (upper.clone(), counts));
    let (_, counts) = draw(State {
        pitch: 33.0,
        ..masked
    })?;
    assert_eq!(counts, [1, 1, 0, 0]);

    let (inherited, _) = draw(State {
        independent: false,
        ..base
    })?;
    let (inherited_masked, counts) = draw(State {
        independent: false,
        ..masked
    })?;
    assert_eq!(counts, [1, 1, 0, 0]);
    assert_eq!(background(&inherited), background(&inherited_masked));
    assert_ne!(surface(&inherited, 263), surface(&inherited_masked, 263));

    let local_file = State { local: 1, ..masked };
    let (still, counts) = draw(local_file)?;
    let (tilted, work) = draw(State {
        local_pitch: 67.0,
        ..local_file
    })?;
    assert_eq!(work, counts);
    assert_eq!(surface(&still, 157), surface(&tilted, 157));
    assert_ne!(surface(&still, 263), surface(&tilted, 263));

    let live = State { local: 2, ..base };
    let (scene_probe, counts) = draw(live)?;
    assert_eq!(counts[3], 1);
    let (rolled, work) = draw(State {
        local_roll: 73.0,
        ..live
    })?;
    assert_eq!(work, counts, "rotating the lookup keeps the captured cube");
    assert_ne!(surface(&scene_probe, 263), surface(&rolled, 263));

    let (procedural, counts) = draw(State {
        procedural: true,
        ..base
    })?;
    assert_eq!(counts, [1, 1, 1, 1]);
    let (procedural_masked, counts) = draw(State {
        procedural: true,
        ..masked
    })?;
    assert_eq!(counts, [1, 1, 2, 1]);
    assert_eq!(background(&procedural), background(&procedural_masked));
    assert!(luminance(&surface(&procedural_masked, 157)) < luminance(&surface(&procedural, 157)));
    Ok(())
}

#[test]
fn failed_probe_slice_preserves_the_published_cube_and_restarts_capture() -> TestResult {
    use live_reflections_ui::LiveReflectionsDemo;
    use xrack_layout::Interaction;
    use xrack_runtime::Length;

    let mut app = LiveReflectionsDemo::new();
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let input = Interaction::default();
    let warm = gpu.snapshot(&app.render(), 532, 382, 1.0, &input)?;
    let viewport_bytes = 4 * 532 * 270;
    assert_eq!(gpu.scene_draw_stats().reflection_cubemap_updates, 1);
    app.set_slicing("individual-faces".into());
    app.set_warm(false);
    let scene = app.render();
    let started = gpu.snapshot(&scene, 532, 382, 1.0, &input)?;
    assert!(started.rgba[..viewport_bytes] == warm.rgba[..viewport_bytes]);

    let registration =
        xrack_renderer_wgpu::register_gpu("abort-probe-slice", |_| Err("bad slice".into()))?;
    let mut broken = Node::new("CustomRender", Some("abort"));
    broken.write_input("renderer", "abort-probe-slice");
    broken.write_input("width", Length(24.0));
    broken.write_input("height", Length(24.0));
    broken.write_input("z", 200.0);
    let mut failing = scene.clone();
    failing.push_child(broken);
    let before = gpu.scene_draw_stats();
    let error = gpu
        .snapshot(&failing, 532, 382, 1.0, &input)
        .err()
        .ok_or("expected frame failure")?;
    assert!(error.contains("bad slice"));
    assert_eq!(
        gpu.scene_draw_stats().reflection_capture_faces - before.reflection_capture_faces,
        1
    );
    drop(registration);

    for step in 0..12 {
        let frame = gpu.snapshot(&scene, 532, 382, 1.0, &input)?;
        let published = step == 11;
        assert_eq!(
            gpu.scene_draw_stats().reflection_cubemap_updates,
            if published { 2 } else { 1 }
        );
        assert_eq!(
            frame.rgba[..viewport_bytes] == warm.rgba[..viewport_bytes],
            !published
        );
    }
    assert!(!gpu.needs_redraw());
    Ok(())
}

#[test]
fn sliced_probe_updates_publish_coherent_cubes_without_starving_animated_inputs() -> TestResult {
    use live_reflections_ui::LiveReflectionsDemo;
    use xrack_renderer_wgpu::SceneDrawStats;

    const NAME: &str = "examples/puzzle3d/live_reflections.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("LiveReflectionsDemo")?;
    let app = LiveReflectionsDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let mut gpu = renderer()?;
    let mut preview_gpu = renderer()?;
    let work = |before: SceneDrawStats, after: SceneDrawStats| {
        [
            after.reflection_capture_faces - before.reflection_capture_faces,
            after.reflection_prefilter_passes - before.reflection_prefilter_passes,
            after.reflection_cubemap_updates - before.reflection_cubemap_updates,
        ]
    };
    struct Frame {
        work: [u64; 3],
        image: Vec<u8>,
        wakes: bool,
    }
    let mut draw = |slicing: &str, warm: bool| -> TestResult<Frame> {
        let mut app = weak.upgrade().ok_or("missing probe demo")?;
        app.set_slicing(slicing.into());
        app.set_warm(warm);
        dynamic.set("slicing", Value::String(slicing.into()))?;
        dynamic.set("warm", Value::Bool(warm))?;
        let before = gpu.scene_draw_stats();
        let preview_before = preview_gpu.scene_draw_stats();
        let png = aot.render_animated(&mut gpu)?.to_vec();
        assert!(
            png.as_slice() == interpreted.render_animated(&mut preview_gpu)?,
            "{slicing} {warm}"
        );
        let actual = work(before, gpu.scene_draw_stats());
        assert_eq!(actual, work(preview_before, preview_gpu.scene_draw_stats()));
        let wakes = aot.next_frame_delay().is_some();
        assert_eq!(wakes, gpu.needs_redraw());
        assert_eq!(wakes, interpreted.next_frame_delay().is_some());
        let image = xrack_assets::decode_png(&png)?;
        Ok(Frame {
            work: actual,
            image: image.rgba[..4 * 532 * 270].to_vec(),
            wakes,
        })
    };
    let cold = draw("none", false)?;
    let warm = draw("none", true)?;
    assert_eq!(cold.work, [6, 36, 1]);
    assert_eq!(warm.work, [6, 36, 1]);
    assert!(cold.image != warm.image);
    assert!(!warm.wakes);

    // Start with the cold inputs. Changing the model every later frame must
    // neither restart the current cube nor mix colors across its faces.
    for step in 0..12 {
        let frame = draw("individual-faces", step % 2 == 1)?;
        let expected = if step < 6 {
            [1, 0, 0]
        } else {
            [0, 6, u64::from(step == 11)]
        };
        assert_eq!(frame.work, expected, "capture step {step}");
        assert!(
            frame.wakes,
            "pending work or a newer scene must request another frame"
        );
        assert!(
            frame.image == if step == 11 { &cold } else { &warm }.image,
            "capture step {step}"
        );
    }
    // The final animation state is warm and requires another capture, even
    // though the application has stopped mutating the model.
    for step in 0..12 {
        let frame = draw("individual-faces", true)?;
        assert_eq!(
            frame.work,
            if step < 6 {
                [1, 0, 0]
            } else {
                [0, 6, u64::from(step == 11)]
            }
        );
        assert_eq!(frame.wakes, step < 11);
        assert!(frame.image == if step == 11 { &warm } else { &cold }.image);
    }
    assert_eq!(draw("individual-faces", true)?.work, [0; 3]);

    for step in 0..7 {
        let frame = draw("all-faces-at-once", false)?;
        assert_eq!(
            frame.work,
            if step == 0 {
                [6, 0, 0]
            } else {
                [0, 6, u64::from(step == 6)]
            }
        );
        assert_eq!(frame.wakes, step < 6);
        assert!(
            frame.image != warm.image,
            "mip step {step} still used the old base"
        );
        if step == 6 {
            assert_eq!(frame.image, cold.image);
        }
    }
    let idle = draw("all-faces-at-once", false)?;
    assert_eq!(idle.work, [0; 3]);
    assert!(!idle.wakes);
    Ok(())
}

#[test]
fn live_probe_captures_scene_color_and_reuses_completed_cubemaps() -> TestResult {
    use live_reflections_ui::LiveReflectionsDemo;
    use xrack_renderer_wgpu::SceneDrawStats;

    const NAME: &str = "examples/puzzle3d/live_reflections.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("LiveReflectionsDemo")?;
    let app = LiveReflectionsDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let mut gpu = renderer()?;
    let mut preview_gpu = renderer()?;
    #[derive(Clone, Copy, Debug)]
    struct Settings {
        mode: &'static str,
        warm: bool,
        casts: bool,
        receives: bool,
        orbit: f64,
        probe_x: f64,
        revision: i64,
    }
    struct Frame {
        image: Vec<u8>,
        center: [u8; 4],
        work: [u64; 5],
        uploads: [u64; 2],
    }
    let delta = |before: SceneDrawStats, after: SceneDrawStats| {
        [
            after.reflection_cubemap_updates - before.reflection_cubemap_updates,
            after.reflection_capture_faces - before.reflection_capture_faces,
            after.reflection_prefilter_passes - before.reflection_prefilter_passes,
            after.viewport_renders - before.viewport_renders,
            after.viewport_cache_hits - before.viewport_cache_hits,
        ]
    };
    let mut draw = |options: Settings| -> TestResult<Frame> {
        let mut app = weak.upgrade().ok_or("missing probe demo")?;
        app.set_refresh(options.mode.into());
        app.set_warm(options.warm);
        app.set_casts(options.casts);
        app.set_receives(options.receives);
        app.set_orbit(options.orbit);
        app.set_probe_x(options.probe_x);
        app.set_revision(options.revision);
        for (name, value) in [
            ("refresh", Value::String(options.mode.into())),
            ("warm", Value::Bool(options.warm)),
            ("casts", Value::Bool(options.casts)),
            ("receives", Value::Bool(options.receives)),
            ("orbit", Value::Float(options.orbit)),
            ("probe-x", Value::Float(options.probe_x)),
            ("revision", Value::Int(options.revision)),
        ] {
            dynamic.set(name, value)?;
        }
        let before = gpu.scene_draw_stats();
        let dynamic_before = preview_gpu.scene_draw_stats();
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(
            png.as_slice() == interpreted.render(&mut preview_gpu)?,
            "{options:?}"
        );
        let work = delta(before, gpu.scene_draw_stats());
        assert_eq!(work, delta(dynamic_before, preview_gpu.scene_draw_stats()));
        assert_eq!(
            gpu.scene_environment_uploads(),
            0,
            "live cubemaps stay on the GPU"
        );
        let image = xrack_assets::decode_png(&png)?;
        let index = 4 * (135 * 532 + 266);
        let center = std::array::from_fn(|channel| image.rgba[index + channel]);
        Ok(Frame {
            image: image.rgba,
            center,
            work,
            uploads: [gpu.scene_mesh_uploads(), gpu.scene_instance_uploads()],
        })
    };
    let base = Settings {
        mode: "on-change",
        warm: true,
        casts: true,
        receives: true,
        orbit: 0.0,
        probe_x: 0.0,
        revision: 0,
    };
    let warm = draw(base)?;
    let captured = [1, 6, 36, 1, 0];
    assert_eq!(warm.work, captured);
    let retained = draw(base)?;
    assert_eq!(retained.work, [0, 0, 0, 0, 1]);
    assert!(retained.image == warm.image);
    let orbit = draw(Settings { orbit: 8.0, ..base })?;
    assert_eq!(orbit.work, [0, 0, 0, 1, 0]);
    assert_eq!(orbit.uploads, warm.uploads);
    let cold = draw(Settings {
        warm: false,
        ..base
    })?;
    assert_eq!(cold.work, captured);
    let [wr, _, wb, _] = warm.center;
    let [cr, _, cb, _] = cold.center;
    assert!(
        wr > wb.saturating_add(12) && cb > cr.saturating_add(12),
        "{wr}/{wb}, {cr}/{cb}"
    );

    let excluded = draw(Settings {
        casts: false,
        ..base
    })?;
    assert_eq!(excluded.work, captured);
    assert!(excluded.center[0] < wr.saturating_sub(12));
    let opted_out = draw(Settings {
        receives: false,
        ..base
    })?;
    assert_eq!(opted_out.work, [0, 0, 0, 1, 0]);
    assert_ne!(opted_out.center, warm.center);

    let first = Settings {
        mode: "first-frame",
        ..base
    };
    let fixed = draw(first)?;
    assert_eq!(fixed.work, captured);
    let frozen = draw(Settings {
        warm: false,
        ..first
    })?;
    assert_eq!(frozen.work[..3], [0; 3]);
    assert_eq!(frozen.center, fixed.center);
    let refreshed = draw(Settings {
        warm: false,
        revision: 1,
        ..first
    })?;
    assert_eq!(refreshed.work, captured);
    assert_eq!(refreshed.center, cold.center);
    let every = Settings {
        mode: "every-frame",
        ..base
    };
    assert_eq!(draw(every)?.work, captured);
    assert_eq!(draw(every)?.work, captured);
    assert_eq!(
        draw(Settings {
            probe_x: 1.0,
            ..base
        })?
        .work,
        captured
    );
    Ok(())
}

#[test]
fn reflection_clear_colors_are_independent_and_sliced_solid_cubes_need_no_filter_in_both_backends()
-> TestResult {
    use probe_background_ui::ProbeBackgroundDemo;
    use xrack_runtime::Color;

    const NAME: &str = "examples/puzzle3d/probe_background.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ProbeBackgroundDemo")?;
    let app = ProbeBackgroundDemo::new();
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

    #[derive(Clone, Copy, Debug)]
    struct State {
        clear: Color,
        view_background: Color,
        show_sky: bool,
        capture_sky: bool,
        caster: bool,
        orbit: f64,
        refresh: &'static str,
        slicing: &'static str,
        revision: i64,
    }
    let green = Color(0x29df58ff);
    let base = State {
        clear: Color(0xef331cff),
        view_background: Color(0x202b3eff),
        show_sky: true,
        capture_sky: false,
        caster: false,
        orbit: 0.0,
        refresh: "on-change",
        slicing: "none",
        revision: 0,
    };
    let mut render = |state: State| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing probe background example")?;
        app.set_left_clear(state.clear);
        app.set_scene_clear(state.view_background);
        app.set_show_sky(state.show_sky);
        app.set_capture_sky(state.capture_sky);
        app.set_caster(state.caster);
        app.set_orbit(state.orbit);
        app.set_refresh(state.refresh.into());
        app.set_slicing(state.slicing.into());
        app.set_revision(state.revision);
        for (name, value) in [
            ("left-clear", Value::Color(state.clear)),
            ("scene-clear", Value::Color(state.view_background)),
            ("show-sky", Value::Bool(state.show_sky)),
            ("capture-sky", Value::Bool(state.capture_sky)),
            ("caster", Value::Bool(state.caster)),
            ("orbit", Value::Float(state.orbit)),
            ("refresh", Value::String(state.refresh.into())),
            ("slicing", Value::String(state.slicing.into())),
            ("revision", Value::Int(state.revision)),
        ] {
            dynamic.set(name, value)?;
        }
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(
            png.as_slice() == interpreter.render(&mut other_gpu)?,
            "{state:?}"
        );
        let image = xrack_assets::decode_png(&png)?;
        assert_eq!(image.size, [400, 220]);
        let pixel = |x: usize, y: usize| -> [u8; 3] {
            let offset = (y * 400 + x) * 4;
            std::array::from_fn(|channel| image.rgba[offset + channel])
        };
        let stats = gpu.scene_draw_stats();
        let reference = other_gpu.scene_draw_stats();
        assert_eq!(
            stats.reflection_capture_faces, reference.reflection_capture_faces,
            "{state:?}"
        );
        assert_eq!(
            stats.reflection_prefilter_texels, reference.reflection_prefilter_texels,
            "{state:?}"
        );
        Ok(([pixel(100, 80), pixel(300, 80), pixel(12, 10)], stats))
    };
    let red = |[r, g, b]: [u8; 3]| r > g.max(b).saturating_add(45);
    let blue = |[r, g, b]: [u8; 3]| b > r.max(g).saturating_add(35);
    let grassy = |[r, g, b]: [u8; 3]| g > r.max(b).saturating_add(38);
    let (initial, cold) = render(base)?;
    assert!(red(initial[0]) && blue(initial[1]), "{initial:?}");
    assert_eq!(cold.reflection_capture_faces, 12);
    assert_eq!(cold.reflection_prefilter_passes, 0);
    let (shared, reused) = render(State {
        clear: Color(0x2271e8ff),
        ..base
    })?;
    assert!(blue(shared[0]));
    assert_eq!(shared[1..], initial[1..]);
    assert_eq!(
        reused.reflection_capture_faces,
        cold.reflection_capture_faces
    );
    let green_probe = State {
        clear: green,
        ..base
    };
    let (changed, changed_stats) = render(green_probe)?;
    assert!(grassy(changed[0]), "{changed:?}");
    assert_eq!(changed[1..], initial[1..]);
    assert_eq!(
        changed_stats.reflection_capture_faces,
        cold.reflection_capture_faces + 6
    );
    assert_eq!(changed_stats.reflection_prefilter_texels, 0);
    let translucent = State {
        clear: Color(0x29df5844),
        ..green_probe
    };
    let (same_color, alpha_stats) = render(translucent)?;
    assert_eq!(same_color, changed);
    assert_eq!(
        alpha_stats.reflection_capture_faces,
        changed_stats.reflection_capture_faces
    );

    let (sky, sky_stats) = render(State {
        capture_sky: true,
        ..green_probe
    })?;
    assert_ne!(sky[0], changed[0]);
    assert_eq!(sky[1..], changed[1..]);
    assert_eq!(
        sky_stats.reflection_capture_faces,
        changed_stats.reflection_capture_faces + 6
    );
    assert!(sky_stats.reflection_prefilter_texels > 0);
    let flat = State {
        capture_sky: true,
        show_sky: false,
        ..green_probe
    };
    let (flat_pixels, flat_stats) = render(flat)?;
    assert_eq!(flat_pixels[..2], changed[..2]);
    assert_ne!(flat_pixels[2], changed[2]);
    assert_eq!(
        flat_stats.reflection_prefilter_texels,
        sky_stats.reflection_prefilter_texels
    );
    let (background, background_stats) = render(State {
        view_background: Color(0x7c3060ff),
        ..flat
    })?;
    assert_eq!(background[..2], flat_pixels[..2]);
    assert_ne!(background[2], flat_pixels[2]);
    assert_eq!(
        background_stats.reflection_capture_faces,
        flat_stats.reflection_capture_faces
    );
    let (_, orbit) = render(State {
        orbit: 17.0,
        ..flat
    })?;
    assert_eq!(
        orbit.reflection_capture_faces,
        flat_stats.reflection_capture_faces
    );
    assert_eq!(
        orbit.mesh_vertex_bytes_uploaded,
        cold.mesh_vertex_bytes_uploaded
    );
    let (geometry, geometry_stats) = render(State {
        caster: true,
        ..flat
    })?;
    assert_ne!(geometry[0], flat_pixels[0]);
    assert_ne!(geometry[1], flat_pixels[1]);
    assert!(geometry_stats.reflection_prefilter_texels > flat_stats.reflection_prefilter_texels);

    let first = State {
        refresh: "first-frame",
        ..green_probe
    };
    let (frozen, first_stats) = render(first)?;
    let (held, held_stats) = render(State {
        clear: base.clear,
        ..first
    })?;
    assert_eq!(held[0], frozen[0]);
    assert_eq!(
        held_stats.reflection_capture_faces,
        first_stats.reflection_capture_faces
    );
    let (revised, revised_stats) = render(State {
        clear: base.clear,
        revision: 1,
        ..first
    })?;
    assert!(red(revised[0]));
    assert_eq!(
        revised_stats.reflection_capture_faces,
        held_stats.reflection_capture_faces + 6
    );

    let wave = State {
        slicing: "individual-faces",
        revision: 2,
        ..green_probe
    };
    let (held, entered) = render(wave)?;
    assert!(red(held[0]));
    assert_eq!(
        entered.reflection_capture_faces,
        revised_stats.reflection_capture_faces + 1
    );
    let newest = State {
        clear: Color(0x4e42f0ff),
        ..wave
    };
    for step in 2..=12 {
        let (pixels, stats) = render(newest)?;
        assert_eq!(
            stats.reflection_capture_faces,
            revised_stats.reflection_capture_faces + step
        );
        assert_eq!(
            stats.reflection_prefilter_texels,
            revised_stats.reflection_prefilter_texels
        );
        assert!(
            match step {
                2..=5 => red(pixels[0]),
                6..=11 => grassy(pixels[0]),
                _ => blue(pixels[0]),
            },
            "slice {step}: {pixels:?}"
        );
    }
    Ok(())
}

#[test]
fn reflection_mips_publish_progressively_without_exposing_partial_faces_in_both_backends()
-> TestResult {
    use probe_background_ui::ProbeBackgroundDemo;
    use xrack_runtime::Color;

    const NAME: &str = "examples/puzzle3d/probe_background.xr";
    const GREEN: Color = Color(0x29df58ff);
    const FIRST_MIP_TEXELS: u64 = 6 * 32 * 32;
    const FULL_FILTER_TEXELS: u64 = 6 * (32 * 32 + 16 * 16 + 8 * 8 + 4 * 4 + 2 * 2 + 1);
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ProbeBackgroundDemo")?;
    let configure = |app: &mut ProbeBackgroundDemo| {
        app.set_compare_roughness(true);
        app.set_caster(true);
        app.set_show_sky(false);
    };
    let mut app = ProbeBackgroundDemo::new();
    configure(&mut app);
    for (name, value) in [
        ("compare-roughness", true),
        ("caster", true),
        ("show-sky", false),
    ] {
        dynamic.set(name, Value::Bool(value))?;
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
    let (mut gpu, mut preview_gpu) = (renderer()?, renderer()?);
    let work = |renderer: &Renderer| {
        let stats = renderer.scene_draw_stats();
        [
            stats.reflection_capture_faces,
            stats.reflection_prefilter_texels,
            stats.reflection_cubemap_updates,
            stats.reflection_cubemap_bytes,
        ]
    };
    let mut draw = || -> TestResult<_> {
        let png = aot.render_animated(&mut gpu)?;
        assert!(png == interpreted.render_animated(&mut preview_gpu)?);
        let raster = xrack_assets::decode_png(png)?;
        let pixels = [64, 136].map(|x| {
            let start = (80 * 400 + x) * 4;
            std::array::from_fn::<_, 3, _>(|c| raster.rgba[start + c])
        });
        assert_eq!(work(&gpu), work(&preview_gpu));
        Ok((pixels, work(&gpu), png.to_vec()))
    };
    let red = |[r, g, b]: [u8; 3]| r > g.max(b).saturating_add(22);
    let green = |[r, g, b]: [u8; 3]| g > r.max(b).saturating_add(22);
    let (old, first, _) = draw()?;
    assert!(old.into_iter().all(red), "{old:?}");
    assert_eq!(first[2], 2);

    let mut app = weak
        .upgrade()
        .ok_or("missing progressive reflection fixture")?;
    app.set_left_clear(GREEN);
    app.set_slicing("all-faces-at-once".into());
    app.set_face_budget(2);
    app.set_texel_budget(600);
    for (name, value) in [
        ("left-clear", Value::Color(GREEN)),
        ("slicing", Value::String("all-faces-at-once".into())),
        ("face-budget", Value::Int(2)),
        ("texel-budget", Value::Int(600)),
    ] {
        dynamic.set(name, value)?;
    }
    for faces in [2, 4] {
        let (pixels, [captured, filtered, updates, _], _) = draw()?;
        assert_eq!(pixels, old, "a partially captured base must stay hidden");
        assert_eq!(
            [captured, filtered, updates],
            [first[0] + faces, first[1], first[2]]
        );
    }
    let (base, captured, _) = draw()?;
    assert!(green(base[0]), "{base:?}");
    assert_eq!(base[1], old[1], "rough reflection keeps its old mip");
    assert_eq!(&captured[..3], &[first[0] + 6, first[1], first[2]]);

    for frame in 1..=10 {
        let (pixels, stats, _) = draw()?;
        assert_eq!(pixels, base, "a partial mip must stay hidden");
        assert_eq!(stats[0], captured[0]);
        assert_eq!(stats[1] - captured[1], frame * 600);
        assert_eq!(stats[2], captured[2]);
        assert_eq!(stats[3] - captured[3], 6 * 32 * 32 * 8);
    }
    let (mip_one, filtered, _) = draw()?;
    assert!(
        green(mip_one[0]) && mip_one[0] != base[0],
        "{base:?} -> {mip_one:?}"
    );
    assert_eq!(mip_one[1], old[1]);
    assert_eq!(
        filtered,
        [
            captured[0],
            captured[1] + FIRST_MIP_TEXELS,
            captured[2],
            captured[3]
        ]
    );

    app.set_texel_budget(0);
    dynamic.set("texel-budget", Value::Int(0))?;
    for _ in 2..6 {
        let (pixels, stats, _) = draw()?;
        assert_eq!(pixels[1], old[1]);
        assert_eq!(stats[2], first[2]);
        assert_eq!(
            stats[3], filtered[3],
            "whole levels bypass temporary textures"
        );
    }
    let (settled, stats, png) = draw()?;
    assert!(settled.into_iter().all(green), "{settled:?}");
    assert_eq!(
        stats,
        [
            first[0] + 6,
            first[1] + FULL_FILTER_TEXELS,
            first[2] + 1,
            captured[3]
        ]
    );
    let mut reference = ProbeBackgroundDemo::new();
    configure(&mut reference);
    reference.set_left_clear(GREEN);
    let mut reference = PreviewScene::new(Box::new(reference));
    assert!(
        png == reference.render_animated(&mut renderer()?)?,
        "incremental publication preserves final radiance"
    );
    Ok(())
}

#[test]
fn aborted_progressive_reflection_keeps_the_last_complete_capture() -> TestResult {
    use probe_background_ui::ProbeBackgroundDemo;
    use xrack_layout::Interaction;
    use xrack_runtime::{Color, Length};

    let _failure = xrack_renderer_wgpu::register_gpu("progressive-probe-abort", |_| {
        Err("abort progressive reflection frame".into())
    })?;
    let mut app = ProbeBackgroundDemo::new();
    app.set_compare_roughness(true);
    app.set_caster(true);
    app.set_show_sky(false);
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let input = Interaction::default();
    let draw =
        |renderer: &mut Renderer, scene: &Node| renderer.snapshot(scene, 400, 220, 1.0, &input);
    let initial = draw(&mut gpu, &app.render())?;
    let completed = gpu.scene_draw_stats().reflection_cubemap_updates;

    app.set_left_clear(Color(0x29df58ff));
    app.set_slicing("all-faces-at-once".into());
    app.set_texel_budget(600);
    let mixed = draw(&mut gpu, &app.render())?;
    assert!(mixed.rgba != initial.rgba);
    let retained_bytes = gpu.scene_draw_stats().reflection_cubemap_bytes;

    let mut fail = Node::new("CustomRender", Some("abort"));
    for (name, value) in [
        ("renderer", Value::String("progressive-probe-abort".into())),
        ("width", Value::Length(Length(12.0))),
        ("height", Value::Length(Length(12.0))),
        ("z", Value::Float(200.0)),
    ] {
        fail.try_set_property(name, value).unwrap();
    }
    let mut scene = app.render();
    scene.push_child(fail);
    let error = draw(&mut gpu, &scene)
        .err()
        .ok_or("expected reflection frame failure")?;
    assert!(error.contains("abort progressive reflection frame"));
    assert_eq!(
        gpu.scene_draw_stats().reflection_cubemap_bytes,
        retained_bytes
    );

    app.set_face_budget(1);
    let recovered = draw(&mut gpu, &app.render())?;
    assert!(
        recovered.rgba == initial.rgba,
        "use the last complete cube while retrying its replacement"
    );
    assert_eq!(gpu.scene_draw_stats().reflection_cubemap_updates, completed);
    Ok(())
}

#[test]
fn window_reflection_limits_share_work_without_starving_another_viewport_in_both_backends()
-> TestResult {
    use probe_background_ui::ProbeBackgroundDemo;

    const NAME: &str = "examples/puzzle3d/probe_background.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ProbeBackgroundDemo")?;
    let mut app = ProbeBackgroundDemo::new();
    app.set_window_face_budget(1);
    app.set_window_filter_budget(1);
    app.set_window_texel_budget(1024);
    app.set_face_budget(2);
    app.set_show_sky(false);
    app.set_refresh("every-frame".into());
    for (name, value) in [
        ("window-face-budget", Value::Int(1)),
        ("window-filter-budget", Value::Int(1)),
        ("window-texel-budget", Value::Int(1024)),
        ("face-budget", Value::Int(2)),
        ("show-sky", Value::Bool(false)),
        ("refresh", Value::String("every-frame".into())),
    ] {
        dynamic.set(name, value)?;
    }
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
    let mut previous = gpu.scene_draw_stats();
    let mut render = |caster: bool| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing window reflection fixture")?;
        app.set_caster(caster);
        dynamic.set("caster", Value::Bool(caster))?;
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(png.as_slice() == interpreter.render(&mut other_gpu)?);
        let stats = gpu.scene_draw_stats();
        let other = other_gpu.scene_draw_stats();
        assert_eq!(
            stats.reflection_capture_faces,
            other.reflection_capture_faces
        );
        assert_eq!(
            stats.reflection_prefilter_passes,
            other.reflection_prefilter_passes
        );
        assert_eq!(
            stats.reflection_prefilter_texels,
            other.reflection_prefilter_texels
        );
        assert!(stats.reflection_capture_faces - previous.reflection_capture_faces <= 1);
        assert!(stats.reflection_prefilter_passes - previous.reflection_prefilter_passes <= 1);
        assert!(stats.reflection_prefilter_texels - previous.reflection_prefilter_texels <= 1024);
        previous = stats;
        let image = xrack_assets::decode_png(&png)?;
        let pixel = |x: usize| -> [u8; 3] {
            let offset = (80 * image.size[0] as usize + x) * 4;
            std::array::from_fn(|channel| image.rgba[offset + channel])
        };
        Ok(([pixel(100), pixel(300)], stats))
    };
    let red = |[r, g, b]: [u8; 3]| r > g.max(b).saturating_add(45);
    let blue = |[r, g, b]: [u8; 3]| b > r.max(g).saturating_add(35);
    let mut solid = None;
    for _ in 0..16 {
        let (pixels, stats) = render(false)?;
        if red(pixels[0]) && blue(pixels[1]) {
            solid = Some((pixels, stats));
            break;
        }
    }
    let (solid, initial) = solid.ok_or("window face budget starved a viewport")?;
    assert!(initial.reflection_capture_faces >= 12);
    assert_eq!(initial.reflection_prefilter_passes, 0);

    let mut completed = None;
    for _ in 0..96 {
        let (pixels, stats) = render(true)?;
        if pixels[0] != solid[0] && pixels[1] != solid[1] {
            completed = Some(stats);
            break;
        }
    }
    let completed = completed.ok_or("window filter budget starved a viewport")?;
    assert!(completed.reflection_capture_faces >= initial.reflection_capture_faces + 12);
    assert!(completed.reflection_cubemap_updates >= initial.reflection_cubemap_updates + 2);
    assert!(completed.reflection_prefilter_texels > 0);
    Ok(())
}

#[test]
fn reflection_capture_texel_budgets_charge_mixed_complete_faces_in_both_backends() -> TestResult {
    use probe_background_ui::ProbeBackgroundDemo;

    const NAME: &str = "examples/puzzle3d/probe_background.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    const LARGE: u64 = 128 * 128;
    const SMALL: u64 = 64 * 64;
    for cap in [LARGE + SMALL, SMALL] {
        let dynamic = program.create("ProbeBackgroundDemo")?;
        let mut app = ProbeBackgroundDemo::new();
        app.set_caster(true);
        app.set_show_sky(false);
        app.set_probe_size(128);
        app.set_window_capture_budget(cap as i64);
        // The left view also has its own tighter limit.
        app.set_capture_budget(LARGE as i64);
        for (name, value) in [
            ("caster", Value::Bool(true)),
            ("show-sky", Value::Bool(false)),
            ("probe-size", Value::Int(128)),
            ("window-capture-budget", Value::Int(cap as i64)),
            ("capture-budget", Value::Int(LARGE as i64)),
        ] {
            dynamic.set(name, value)?;
        }
        let mut aot = PreviewScene::new(Box::new(app));
        let mut interpreter = PreviewScene::new(Box::new(dynamic));
        let (mut gpu, mut other_gpu) = (renderer()?, renderer()?);
        let mut previous = gpu.scene_draw_stats();
        let mut saw_mixed = false;
        let mut saw_oversize = false;
        for _ in 0..24 {
            let png = aot.render(&mut gpu)?.to_vec();
            assert!(png.as_slice() == interpreter.render(&mut other_gpu)?);
            let stats = gpu.scene_draw_stats();
            let other = other_gpu.scene_draw_stats();
            assert_eq!(
                stats.reflection_capture_faces,
                other.reflection_capture_faces
            );
            assert_eq!(
                stats.reflection_capture_texels,
                other.reflection_capture_texels
            );
            let faces = stats.reflection_capture_faces - previous.reflection_capture_faces;
            let texels = stats.reflection_capture_texels - previous.reflection_capture_texels;
            assert!(texels >= faces * SMALL);
            let extra = texels - faces * SMALL;
            assert_eq!(extra % (LARGE - SMALL), 0);
            assert!(
                extra / (LARGE - SMALL) <= 1,
                "the left view has a separate texel cap"
            );
            if texels > cap {
                assert_eq!(cap, SMALL);
                assert_eq!(faces, 1);
                assert_eq!(texels, LARGE);
                saw_oversize = true;
            } else if texels == LARGE + SMALL && faces == 2 {
                saw_mixed = true;
            }
            previous = stats;
            if stats.reflection_cubemap_updates == 2 {
                break;
            }
        }
        assert_eq!(
            previous.reflection_cubemap_updates, 2,
            "cap {cap} starved a probe"
        );
        assert_eq!(previous.reflection_capture_faces, 12);
        assert_eq!(previous.reflection_capture_texels, 6 * (LARGE + SMALL));
        if cap == SMALL {
            assert!(saw_oversize);
        } else {
            assert!(saw_mixed);
        }
    }
    Ok(())
}

#[test]
fn local_reflections_follow_probe_boxes_and_keep_geometry_resident() -> TestResult {
    use reflection_probes_ui::ReflectionProbesDemo;

    const NAME: &str = "examples/puzzle3d/reflection_probes.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ReflectionProbesDemo")?;
    let app = ReflectionProbesDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    #[derive(Clone, Copy, Debug)]
    struct Settings {
        enabled: bool,
        parallax: bool,
        receive_right: bool,
        culling: bool,
        warm_x: f64,
        orbit: f64,
    }
    struct Frame {
        image: xrack_assets::Raster,
        uploads: [u64; 3],
        draws: u64,
        instances: u64,
    }
    let mut render = |settings: Settings| -> TestResult<Frame> {
        let mut app = weak.upgrade().ok_or("missing reflection demo")?;
        app.set_enabled(settings.enabled);
        app.set_parallax(settings.parallax);
        app.set_receive_right(settings.receive_right);
        app.set_culling(settings.culling);
        app.set_warm_x(settings.warm_x);
        app.set_orbit(settings.orbit);
        for (name, value) in [
            ("enabled", Value::Bool(settings.enabled)),
            ("parallax", Value::Bool(settings.parallax)),
            ("receive-right", Value::Bool(settings.receive_right)),
            ("culling", Value::Bool(settings.culling)),
            ("warm-x", Value::Float(settings.warm_x)),
            ("orbit", Value::Float(settings.orbit)),
        ] {
            dynamic.set(name, value)?;
        }
        let prior = renderer.scene_draw_stats();
        let png = aot.render(&mut renderer)?.to_vec();
        let stats = renderer.scene_draw_stats();
        assert!(
            png.as_slice() == interpreted.render(&mut renderer)?,
            "{settings:?}"
        );
        Ok(Frame {
            image: xrack_assets::decode_png(&png)?,
            uploads: [
                renderer.scene_mesh_uploads(),
                renderer.scene_instance_uploads(),
                renderer.scene_environment_uploads(),
            ],
            draws: stats.color_draws - prior.color_draws,
            instances: stats.color_instances - prior.color_instances,
        })
    };
    let local = Settings {
        enabled: true,
        parallax: true,
        receive_right: false,
        culling: true,
        warm_x: 1.7,
        orbit: 0.0,
    };
    let global = render(Settings {
        enabled: false,
        ..local
    })?;
    assert_eq!((global.draws, global.instances), (1, 4));
    let scoped = render(local)?;
    assert_eq!((scoped.draws, scoped.instances), (3, 4));
    assert_eq!(scoped.uploads[..2], global.uploads[..2]);
    assert!(scoped.uploads[2] > global.uploads[2]);
    let cool = [128, 125];
    let overlap = [232, 125];
    let warm = [348, 125];
    let right = [452, 125];
    let pixel = |frame: &Frame, [x, y]: [usize; 2]| -> [u8; 4] {
        let offset = 4 * (y * frame.image.size[0] as usize + x);
        std::array::from_fn(|i| frame.image.rgba[offset + i])
    };
    let blue = |frame: &Frame, point| {
        let [r, _, b, _] = pixel(frame, point);
        assert!(
            b > r.saturating_add(25),
            "expected blue at {point:?}, read R={r} B={b}"
        );
    };
    let amber = |frame: &Frame, point| {
        let [r, _, b, _] = pixel(frame, point);
        assert!(
            r > b.saturating_add(25),
            "expected amber at {point:?}, read R={r} B={b}"
        );
    };
    blue(&scoped, cool);
    blue(&scoped, overlap);
    amber(&scoped, warm);
    assert_eq!(pixel(&scoped, right), pixel(&global, right));
    assert_ne!(pixel(&scoped, cool), pixel(&global, cool));
    let unculled = render(Settings {
        culling: false,
        ..local
    })?;
    assert_eq!(unculled.instances, 5);
    assert!(unculled.image.rgba == scoped.image.rgba);
    assert_eq!(unculled.uploads, scoped.uploads);
    let nearer = render(Settings {
        warm_x: -0.6,
        ..local
    })?;
    amber(&nearer, overlap);
    assert_eq!(nearer.uploads, scoped.uploads);
    let tie = render(Settings {
        warm_x: -3.8,
        ..local
    })?;
    blue(&tie, overlap);
    let receiver = render(Settings {
        receive_right: true,
        ..local
    })?;
    amber(&receiver, right);
    assert_eq!(receiver.draws, 2);
    assert_eq!(receiver.uploads, scoped.uploads);

    let without_parallax = render(Settings {
        parallax: false,
        ..local
    })?;
    let view_bytes = 4 * scoped.image.size[0] as usize * 250;
    assert!(scoped.image.rgba[..view_bytes] != without_parallax.image.rgba[..view_bytes]);
    assert_eq!(without_parallax.uploads, scoped.uploads);
    let orbit = render(Settings {
        orbit: 11.0,
        ..local
    })?;
    assert_eq!(orbit.uploads, scoped.uploads);
    Ok(())
}

#[test]
fn authored_reflection_cubemap_preserves_mips_and_skips_capture_in_both_backends() -> TestResult {
    use reflection_cubemap_ui::ReflectionCubemapDemo;

    const NAME: &str = "examples/puzzle3d/reflection_cubemap.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ReflectionCubemapDemo")?;
    let app = ReflectionCubemapDemo::new();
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
    let mut draw = || -> TestResult<_> {
        let png = aot.render(&mut gpu)?;
        assert!(png == interpreted.render(&mut other)?);
        let raster = xrack_assets::decode_png(png)?;
        let center = (92 * 400 + 200) * 4;
        let pixel: [u8; 3] = raster.rgba[center..center + 3].try_into()?;
        let work = |renderer: &Renderer| {
            let stats = renderer.scene_draw_stats();
            [
                stats.scene_image_uploads,
                stats.material_mip_levels_uploaded,
                stats.reflection_capture_faces,
                stats.reflection_prefilter_passes,
                stats.reflection_cubemap_updates,
            ]
        };
        assert_eq!(work(&gpu), work(&other));
        Ok((pixel, raster.rgba[..400 * 184 * 4].to_vec(), work(&gpu)))
    };

    let mut app = weak.upgrade().ok_or("missing authored cubemap fixture")?;
    let cyan = |[r, g, b]: [u8; 3]| g.min(b) > r.saturating_add(70);
    let (original, uploaded) = {
        let (pixel, image, work) = draw()?;
        assert!(cyan(pixel), "{pixel:?}");
        assert_eq!(work, [1, 1, 0, 0, 0]);
        (image, pixel)
    };
    app.set_preload(true);
    dynamic.set("preload", Value::Bool(true))?;
    let (_, preloaded, work) = draw()?;
    assert!(preloaded == original);
    assert_eq!(work, [1, 1, 0, 0, 0]);

    app.set_show_sky(true);
    dynamic.set("show-sky", Value::Bool(true))?;
    let (surface, image, work) = draw()?;
    assert_eq!(surface, uploaded);
    assert!(image != original);
    assert_eq!(
        work,
        [1, 1, 0, 0, 0],
        "the skybox, probe and preloader share one cube"
    );
    app.set_show_sky(false);
    dynamic.set("show-sky", Value::Bool(false))?;

    app.set_roughness(1.0);
    dynamic.set("roughness", Value::Float(1.0))?;
    let (rough, _, work) = draw()?;
    assert!(
        rough[0] > rough[1] && rough[1] > rough[2].saturating_add(45),
        "expected the authored gold mip, got {rough:?}"
    );
    assert_eq!(work, [1, 1, 0, 0, 0]);
    app.set_roughness(0.0);
    app.set_mount_yaw(90.0);
    dynamic.set("roughness", Value::Float(0.0))?;
    dynamic.set("mount-yaw", Value::Float(90.0))?;
    let (turned, _, work) = draw()?;
    assert!(
        !cyan(turned),
        "mount rotation did not rotate the cubemap: {turned:?}"
    );
    assert_eq!(work, [1, 1, 0, 0, 0]);

    app.set_mount_yaw(0.0);
    app.set_probe_yaw(90.0);
    dynamic.set("mount-yaw", Value::Float(0.0))?;
    dynamic.set("probe-yaw", Value::Float(90.0))?;
    let (local_rotation, _, work) = draw()?;
    assert_eq!(local_rotation, turned);
    assert_eq!(work, [1, 1, 0, 0, 0]);

    app.set_probe_yaw(0.0);
    app.set_parallax(true);
    dynamic.set("probe-yaw", Value::Float(0.0))?;
    dynamic.set("parallax", Value::Bool(true))?;
    let (_, corrected, work) = draw()?;
    assert!(corrected != original);
    assert_eq!(work, [1, 1, 0, 0, 0]);

    app.set_parallax(false);
    app.set_capture(true);
    dynamic.set("parallax", Value::Bool(false))?;
    dynamic.set("capture", Value::Bool(true))?;
    let (feed, _, work) = draw()?;
    assert!(cyan(feed), "named capture lost its local cubemap: {feed:?}");
    for (capture, direct) in feed.into_iter().zip(uploaded) {
        assert!(capture.abs_diff(direct) <= 2, "{feed:?}");
    }
    assert_eq!(work, [1, 1, 0, 0, 0]);

    app.set_capture(false);
    app.set_show_sky(true);
    app.set_faces_mode(1);
    dynamic.set("capture", Value::Bool(false))?;
    dynamic.set("show-sky", Value::Bool(true))?;
    dynamic.set("faces-mode", Value::Int(1))?;
    let (from_pattern, sky, work) = draw()?;
    assert!(cyan(from_pattern), "{from_pattern:?}");
    assert_eq!(work, [2, 1, 0, 0, 0]);

    app.set_faces_mode(2);
    dynamic.set("faces-mode", Value::Int(2))?;
    let (from_list, same_sky, work) = draw()?;
    assert_eq!(from_pattern, from_list);
    assert!(same_sky == sky);
    assert_eq!(work, [2, 1, 0, 0, 0], "both spellings share the upload");

    app.set_faces_mode(4);
    dynamic.set("faces-mode", Value::Int(4))?;
    let (generated_base, base_sky, work) = draw()?;
    assert_eq!(generated_base, from_pattern);
    assert!(base_sky == sky, "the base level stays byte-identical");
    assert_eq!(work, [3, 4, 0, 0, 0], "an 8×8 base gains three mips");

    app.set_roughness(1.0);
    dynamic.set("roughness", Value::Float(1.0))?;
    let (generated_rough, mip_sky, work) = draw()?;
    assert_ne!(generated_rough, generated_base);
    assert!(mip_sky != base_sky);
    assert_eq!(work, [3, 4, 0, 0, 0]);
    app.set_show_sky(false);
    dynamic.set("show-sky", Value::Bool(false))?;
    app.set_faces_mode(5);
    dynamic.set("faces-mode", Value::Int(5))?;
    let (authored_rough, _, work) = draw()?;
    assert_eq!(authored_rough, rough);
    assert_eq!(
        work,
        [3, 4, 0, 0, 0],
        "an authored mip chain keeps its original GPU image"
    );

    app.set_roughness(0.0);
    dynamic.set("roughness", Value::Float(0.0))?;
    app.set_faces_mode(3);
    dynamic.set("faces-mode", Value::Int(3))?;
    let (hdr_face, _, work) = draw()?;
    assert!(hdr_face[0] > hdr_face[2].saturating_add(40), "{hdr_face:?}");
    assert_eq!(work, [4, 4, 0, 0, 0]);

    app.set_faces_mode(0);
    app.set_show_sky(false);
    dynamic.set("faces-mode", Value::Int(0))?;
    dynamic.set("show-sky", Value::Bool(false))?;
    app.set_mode(1);
    dynamic.set("capture", Value::Bool(false))?;
    dynamic.set("mode", Value::Int(1))?;
    let (invalid, _, work) = draw()?;
    assert!(invalid.into_iter().all(|value| value < 20), "{invalid:?}");
    assert_eq!(work, [4, 4, 0, 0, 0], "2D input must not trigger capture");
    app.set_mode(2);
    dynamic.set("mode", Value::Int(2))?;
    let (hdr, _, work) = draw()?;
    assert_ne!(hdr, invalid);
    assert_eq!(work, [4, 4, 0, 0, 0]);
    app.set_mode(3);
    dynamic.set("mode", Value::Int(3))?;
    let (_, _, work) = draw()?;
    assert_eq!(
        &work[2..],
        &[6, 30, 1],
        "empty keys keep dynamic reflection"
    );
    Ok(())
}

#[test]
fn surface_particles_reflect_in_world_space_and_sample_procedural_surfaces() -> TestResult {
    use particle_mesh_emitters_ui::ParticleSurfaceBounceDemo;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::Vector3D;

    const NAME: &str = "examples/puzzle3d/particle_mesh_emitters.xr";
    let text = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&text, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ParticleSurfaceBounceDemo")?;
    let app = ParticleSurfaceBounceDemo::new();
    let weak = app.as_weak();
    let mut generated = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut app = weak.upgrade().ok_or("missing particle bounce demo")?;
    app.set_panel(false);
    app.set_spread(false);
    app.set_count(1);
    let mut frame = |app: &mut ParticleSurfaceBounceDemo, time: f64| -> TestResult<_> {
        app.set_time(time);
        for (key, value) in [
            ("time", Value::Float(time)),
            ("shape", Value::String(app.get_shape())),
            ("mode", Value::String(app.get_mode())),
            ("panel", Value::Bool(app.get_panel())),
            ("nonuniform", Value::Bool(app.get_nonuniform())),
            ("mirror", Value::Bool(app.get_mirror())),
            ("spread", Value::Bool(app.get_spread())),
            ("fill", Value::Bool(app.get_fill())),
            ("count", Value::Int(app.get_count())),
            ("tilt", Value::Float(app.get_tilt())),
            ("incoming", Value::Vector3D(app.get_incoming())),
            ("ribbons", Value::Bool(app.get_ribbons())),
            ("model-particles", Value::Bool(app.get_model_particles())),
        ] {
            dynamic.set(key, value)?;
        }
        let png = generated.render(&mut gpu)?.to_vec();
        assert_eq!(png, interpreted.render(&mut other)?);
        assert_eq!(gpu.scene_draw_stats(), other.scene_draw_stats());
        Ok((xrack_assets::decode_png(&png)?, gpu.scene_draw_stats()))
    };
    let center_y = |image: &xrack_assets::Raster| -> TestResult<f64> {
        let mut count = 0;
        let mut sum = 0;
        for (i, pixel) in image.rgba[..624 * 284 * 4]
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
        {
            if pixel[0] > 170 && pixel[1] < 145 && pixel[2] > 125 {
                count += 1;
                sum += i / 624;
            }
        }
        if count > 0 {
            Ok(sum as f64 / count as f64)
        } else {
            Err("missing reflected particle".into())
        }
    };
    let (scaled, _) = frame(&mut app, 1.0)?;
    assert!((center_y(&scaled)? - 164.3).abs() < 2.0);
    app.set_mirror(true);
    assert!((center_y(&frame(&mut app, 1.0)?.0)? - 119.7).abs() < 2.0);
    app.set_mirror(false);
    app.set_nonuniform(false);
    assert!((center_y(&frame(&mut app, 1.0)?.0)? - 236.7).abs() < 2.0);
    app.set_nonuniform(true);
    app.set_mode("surface-normal".into());
    assert!((center_y(&frame(&mut app, 1.0)?.0)? - 175.5).abs() < 2.0);
    app.set_mode("surface-reflected".into());
    assert_eq!(scaled.rgba, frame(&mut app, 1.0)?.0.rgba);

    app.set_count(64);
    for shape in ["box", "sphere", "cylinder"] {
        app.set_shape(shape.into());
        app.set_fill(true);
        let surface = frame(&mut app, 0.0)?.0;
        app.set_fill(false);
        assert_eq!(surface.rgba, frame(&mut app, 0.0)?.0.rgba, "{shape}");
        app.set_fill(true);
        app.set_mode("vector".into());
        assert_ne!(surface.rgba, frame(&mut app, 0.0)?.0.rgba, "{shape}");
        app.set_mode("surface-reflected".into());
    }

    app.set_shape("mesh".into());
    let (reflected, first) = frame(&mut app, 0.55)?;
    app.set_mode("vector".into());
    let (vector, second) = frame(&mut app, 0.55)?;
    assert_ne!(reflected.rgba, vector.rgba);
    assert_eq!(first.particle_mesh_uploads, second.particle_mesh_uploads);
    app.set_mode("surface-reflected".into());
    app.set_ribbons(true);
    let (_, trail) = frame(&mut app, 0.6)?;
    assert!(trail.particle_trail_segments > second.particle_trail_segments);

    app.set_shape("point".into());
    app.set_count(1);
    app.set_mode("surface-reflected".into());
    app.set_tilt(4.0_f64.atan().to_degrees());
    app.set_incoming(Vector3D::new(0.0, 2.0, 0.0));
    app.set_ribbons(false);
    app.set_model_particles(true);
    let (_, model) = frame(&mut app, 0.5)?;
    assert!(model.particle_model_instances > trail.particle_model_instances);
    let (view, _) = inspect(&generated)?;
    let Some(xrack_runtime::PropertyRef::SceneParticleEmitters(emitters)) =
        view.properties.get("particle-emitters")
    else {
        return Err("missing reflected model emitter".into());
    };
    let emitter = emitters.first().ok_or("missing model emitter")?;
    let sample = emitter
        .samples(0.5, 16)
        .next()
        .ok_or("missing surface sample")?;
    let [_, maximum] = emitter
        .shadow_bounds(&sample, None, std::iter::empty())
        .ok_or("missing reflected bounds")?;
    assert!(maximum[2] > 2.16, "{maximum:?}");
    Ok(())
}

#[test]
fn sprite_and_ribbon_reflections_share_batches_and_freeze_sliced_capture_time() -> TestResult {
    use particle_lighting_ui::ParticleLightingDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const NAME: &str = "examples/puzzle3d/particle_lighting.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ParticleLightingDemo")?;
    let app = ParticleLightingDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreter = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut app = weak.upgrade().ok_or("missing particle lighting demo")?;
    app.set_cast_shadow(false);
    app.set_particle_kind("sprite".into());
    app.set_population(2);

    #[derive(Debug)]
    struct Capture {
        mirror: Vec<[u8; 4]>,
        faces: u64,
        complete: u64,
        batches: u64,
        draws: u64,
        sorts: u64,
        uploaded_views: u64,
        trail_dispatches: u64,
    }
    let mut render = |app: &mut ParticleLightingDemo, time: f64| -> TestResult<Capture> {
        app.set_time(time);
        for (name, value) in [
            ("time", Value::Float(time)),
            ("cast-shadow", Value::Bool(app.get_cast_shadow())),
            ("cast-reflection", Value::Bool(app.get_cast_reflection())),
            ("particle-kind", Value::String(app.get_particle_kind())),
            ("population", Value::Int(app.get_population())),
            ("particle-layers", Value::Int(app.get_particle_layers())),
            ("sort-mode", Value::String(app.get_sort_mode())),
            ("transparency", Value::String(app.get_transparency())),
            ("blend", Value::String(app.get_blend())),
            ("slicing", Value::String(app.get_slicing())),
            ("textured", Value::Bool(app.get_textured())),
            ("blocked", Value::Bool(app.get_blocked())),
        ] {
            dynamic.set(name, value)?;
        }
        let before = gpu.scene_draw_stats();
        let png = aot.render_animated(&mut gpu)?.to_vec();
        assert_eq!(png, interpreter.render_animated(&mut other)?);
        let after = gpu.scene_draw_stats();
        assert_eq!(after, other.scene_draw_stats());
        let image = xrack_assets::decode_png(&png)?;
        assert_eq!(image.size, [600, 430]);
        let pixels = image.rgba.as_chunks::<4>().0;
        let mirror = (104..200)
            .flat_map(|row| pixels[row * 600 + 365..row * 600 + 478].iter().copied())
            .collect();
        Ok(Capture {
            mirror,
            faces: after.reflection_capture_faces - before.reflection_capture_faces,
            complete: after.reflection_cubemap_updates - before.reflection_cubemap_updates,
            batches: after.particle_reflection_sprite_batches
                - before.particle_reflection_sprite_batches,
            draws: after.particle_reflection_sprite_draws - before.particle_reflection_sprite_draws,
            sorts: after.particle_sort_dispatches - before.particle_sort_dispatches,
            uploaded_views: after.particle_view_uploads - before.particle_view_uploads,
            trail_dispatches: after.particle_trail_dispatches - before.particle_trail_dispatches,
        })
    };

    app.set_cast_reflection(false);
    let scene_only = render(&mut app, 0.65)?;
    assert_eq!((scene_only.batches, scene_only.draws), (0, 0));
    app.set_cast_reflection(true);
    let early = render(&mut app, 0.65)?;
    assert_eq!(
        (early.faces, early.complete, early.batches, early.draws),
        (6, 1, 1, 6)
    );
    assert_eq!((early.sorts, early.uploaded_views), (7, 6));
    assert_ne!(early.mirror, scene_only.mirror);
    let late = render(&mut app, 1.6)?;
    assert_eq!((late.batches, late.draws, late.uploaded_views), (1, 6, 0));
    assert_ne!(late.mirror, early.mirror);
    assert_eq!(render(&mut app, 1.6)?.batches, 0);

    app.set_sort_mode("newest".into());
    let aged = render(&mut app, 0.65)?;
    assert_eq!((aged.batches, aged.draws, aged.sorts), (1, 6, 2));
    assert_eq!(aged.mirror, early.mirror);
    app.set_particle_kind("ribbon".into());
    app.set_textured(true);
    app.set_transparency("weighted".into());
    let ribbon = render(&mut app, 0.65)?;
    assert_eq!((ribbon.batches, ribbon.draws, ribbon.sorts), (1, 6, 0));
    assert_eq!(
        ribbon.trail_dispatches, 2,
        "one shared path for six faces and one for the main view"
    );
    assert_ne!(ribbon.mirror, scene_only.mirror);
    app.set_blend("additive".into());
    let additive = render(&mut app, 0.65)?;
    assert_eq!(
        (additive.batches, additive.draws, additive.sorts),
        (1, 6, 2)
    );
    assert_ne!(additive.mirror, ribbon.mirror);

    app.set_textured(false);
    app.set_particle_kind("sprite".into());
    app.set_blend("source-over".into());
    app.set_transparency("sorted".into());
    app.set_sort_mode("distance".into());
    app.set_particle_layers(2);
    let masked = render(&mut app, 0.65)?;
    assert_eq!((masked.batches, masked.draws), (0, 0));
    assert_eq!(masked.mirror, scene_only.mirror);
    app.set_particle_layers(1);
    app.set_blocked(true);
    let occluded = render(&mut app, 0.65)?;
    app.set_cast_reflection(false);
    assert_eq!(occluded.mirror, render(&mut app, 0.65)?.mirror);

    app.set_blocked(false);
    app.set_cast_reflection(true);
    assert_eq!(render(&mut app, 1.6)?.mirror, late.mirror);
    app.set_slicing("individual-faces".into());
    for step in 0..24 {
        let result = render(&mut app, if step == 0 { 0.65 } else { 1.6 })?;
        let slice = step % 12;
        let faces = u64::from(slice < 6);
        assert_eq!(
            (result.faces, result.batches, result.draws, result.complete),
            (faces, faces, faces, u64::from(slice == 11)),
            "{step}"
        );
        assert_eq!(result.uploaded_views, 0, "{step}");
        assert_eq!(
            result.mirror,
            if (11..23).contains(&step) {
                &early.mirror
            } else {
                &late.mirror
            }
            .as_slice(),
            "{step}"
        );
    }
    assert_eq!(render(&mut app, 1.6)?.batches, 0);
    Ok(())
}

#[test]
fn screen_reflections_follow_visible_geometry_and_preserve_the_probe_fallback() -> TestResult {
    use screen_reflections_ui::ScreenReflectionsDemo;

    const NAME: &str = "examples/puzzle3d/screen_reflections.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ScreenReflectionsDemo")?;
    let generated = ScreenReflectionsDemo::new();
    let weak = generated.as_weak();
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let mut gpu = renderer()?;
    let mut preview_gpu = renderer()?;

    #[derive(Clone, Copy, Debug)]
    struct State {
        enabled: bool,
        clip_depth: bool,
        visible: bool,
        studio: bool,
        offset: f64,
        cutoff: f64,
        scale: f64,
        msaa: bool,
        sample_count: i64,
        aa_scale: f64,
        glass: i64,
        weighted: bool,
        linked: bool,
        prepass: bool,
    }
    let baseline = State {
        enabled: false,
        clip_depth: false,
        visible: true,
        studio: false,
        offset: -1.5,
        cutoff: 0.65,
        scale: 0.5,
        msaa: false,
        sample_count: 0,
        aa_scale: 1.0,
        glass: 0,
        weighted: false,
        linked: false,
        prepass: false,
    };
    let mut draw = |state: State, pixels: u64| -> TestResult<(xrack_assets::Raster, u64)> {
        let mut app = weak.upgrade().ok_or("missing screen reflection demo")?;
        app.set_reflect_screen(state.enabled);
        app.set_clip_depth(state.clip_depth);
        app.set_show_source(state.visible);
        app.set_studio(state.studio);
        app.set_offset(state.offset);
        app.set_cutoff(state.cutoff);
        app.set_trace_scale(state.scale);
        app.set_msaa(state.msaa);
        app.set_msaa_count(state.sample_count);
        app.set_linked(state.linked);
        app.set_prepass(state.prepass);
        app.set_aa_scale(state.aa_scale);
        app.set_glass_mode(state.glass);
        app.set_weighted(state.weighted);
        for (name, value) in [
            ("reflect-screen", Value::Bool(state.enabled)),
            ("clip-depth", Value::Bool(state.clip_depth)),
            ("show-source", Value::Bool(state.visible)),
            ("studio", Value::Bool(state.studio)),
            ("offset", Value::Float(state.offset)),
            ("cutoff", Value::Float(state.cutoff)),
            ("trace-scale", Value::Float(state.scale)),
            ("msaa", Value::Bool(state.msaa)),
            ("msaa-count", Value::Int(state.sample_count)),
            ("linked", Value::Bool(state.linked)),
            ("prepass", Value::Bool(state.prepass)),
            ("aa-scale", Value::Float(state.aa_scale)),
            ("glass-mode", Value::Int(state.glass)),
            ("weighted", Value::Bool(state.weighted)),
        ] {
            dynamic.set(name, value)?;
        }
        let before = gpu.scene_draw_stats();
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(
            png.as_slice() == interpreted.render(&mut preview_gpu)?,
            "{state:?}"
        );
        let after = gpu.scene_draw_stats();
        assert_eq!(
            after.screen_reflection_pixels - before.screen_reflection_pixels,
            pixels
        );
        assert_eq!(
            after.screen_reflection_resolves - before.screen_reflection_resolves,
            u64::from(pixels > 0)
        );
        let multisampling = after.last_sample_count > 1;
        if state.sample_count != 0 {
            let actual = i64::from(after.last_sample_count);
            assert!([1, 2, 4, 8].contains(&actual) && actual <= state.sample_count);
            if state.prepass {
                assert!(after.material_depth_prepass_draws > before.material_depth_prepass_draws);
            }
            eprintln!(
                "transparent SSR requested {} samples, rendered {actual}, linked requested: {}",
                state.sample_count, state.linked
            );
        }
        assert_eq!(
            after.opaque_depth_captures - before.opaque_depth_captures,
            u64::from(state.glass == 3 || multisampling && pixels > 0),
            "{state:?}",
        );
        assert_eq!(
            after.volume_depth_captures - before.volume_depth_captures,
            u64::from(state.glass == 3),
            "{state:?}",
        );
        assert_eq!(
            after.hdr_resolves - before.hdr_resolves,
            u64::from(state.studio)
        );
        if state.glass >= 2 {
            assert_eq!(
                after.transmission_captures - before.transmission_captures,
                1
            );
        }
        if state.glass == 1 && state.weighted {
            assert_eq!(
                after.transparency_composites - before.transparency_composites,
                1
            );
        }
        Ok((
            xrack_assets::decode_png(&png)?,
            after.color_draws - before.color_draws,
        ))
    };
    let (plain, baseline_draws) = draw(baseline, 0)?;
    let enabled = State {
        enabled: true,
        ..baseline
    };
    let (reflected, draws) = draw(enabled, 300 * 170)?;
    assert_eq!(
        baseline_draws, draws,
        "the forward pass emits the reflection attributes"
    );
    let (cached, draws) = draw(enabled, 0)?;
    assert_eq!(draws, 0);
    assert!(cached.rgba == reflected.rgba);
    let fast = State {
        clip_depth: true,
        ..enabled
    };
    let (accelerated, fast_draws) = draw(fast, 300 * 170)?;
    assert_eq!(fast_draws, baseline_draws);
    assert!(accelerated.rgba == reflected.rgba);
    let (_, cached_fast_draws) = draw(fast, 0)?;
    assert_eq!(cached_fast_draws, 0);

    let red_centroid = |image: &xrack_assets::Raster| {
        let [width, _] = image.size.map(|value| value as usize);
        let mut count = 0;
        let mut sum = 0;
        for y in 195..252 {
            for x in 15..width - 15 {
                let start = 4 * (y * width + x);
                let [r, g, b, _] = [0, 1, 2, 3].map(|channel| image.rgba[start + channel]);
                if r > g.saturating_add(28) && r > b.saturating_add(23) {
                    count += 1;
                    sum += x;
                }
            }
        }
        (count, sum / count.max(1))
    };
    let (moved, _) = draw(
        State {
            offset: 0.55,
            ..enabled
        },
        300 * 170,
    )?;
    let (original_count, original_x) = red_centroid(&reflected);
    let (moved_count, moved_x) = red_centroid(&moved);
    assert!(
        original_count > 200 && moved_count > 200,
        "{original_count} and {moved_count}"
    );
    assert!(
        moved_x > original_x + 60,
        "reflection moved from {original_x} to {moved_x}"
    );
    assert!(red_centroid(&plain).0 < 5);
    eprintln!(
        "Visible reflected red pixels {original_count} → {moved_count}, centroid {original_x} → {moved_x}"
    );

    let rough = draw(
        State {
            cutoff: 0.1,
            ..enabled
        },
        0,
    )?
    .0;
    let area = 600 * 340 * 4;
    assert!(rough.rgba[..area] == plain.rgba[..area]);
    let _ = draw(
        State {
            scale: 0.25,
            ..enabled
        },
        150 * 85,
    )?;
    let _ = draw(
        State {
            aa_scale: 1.5,
            ..enabled
        },
        450 * 255,
    )?;
    let with_msaa = State {
        msaa: true,
        ..enabled
    };
    let (msaa_enabled, msaa_draws) = draw(with_msaa, 300 * 170)?;
    let (fast_msaa, _) = draw(
        State {
            clip_depth: true,
            ..with_msaa
        },
        300 * 170,
    )?;
    assert!(fast_msaa.rgba == msaa_enabled.rgba);
    let (msaa_disabled, plain_msaa_draws) = draw(
        State {
            enabled: false,
            ..with_msaa
        },
        0,
    )?;
    assert_eq!(msaa_draws, plain_msaa_draws);
    assert!(red_centroid(&msaa_enabled).0 > 200);
    assert!(red_centroid(&msaa_disabled).0 < 5);

    // Reflection metadata only comes from the floor below this band.
    // Retain both the ordinary MSAA silhouette and its per-sample colors.
    let upper = 600 * 120 * 4;
    let gap = msaa_enabled.rgba[..upper]
        .iter()
        .zip(&msaa_disabled.rgba)
        .map(|(a, b)| a.abs_diff(*b))
        .max();
    assert!(
        gap.is_some_and(|difference| difference <= 2),
        "opaque MSAA color changed by {gap:?}"
    );
    let edge_changes = msaa_enabled.rgba[..upper]
        .chunks_exact(4)
        .zip(reflected.rgba.chunks_exact(4))
        .filter(|(msaa, single)| msaa[2].abs_diff(single[2]) > 12)
        .count();
    assert!(
        edge_changes > 20,
        "MSAA changed coverage at {edge_changes} edge pixels"
    );

    for msaa in [false, true] {
        for (glass, weighted) in [(1, false), (1, true), (2, false), (3, false), (3, true)] {
            let scene = State {
                glass,
                weighted,
                msaa,
                ..enabled
            };
            let (with_glass, geometry_draws) = draw(scene, 300 * 170)?;
            let (_, without_ssr_draws) = draw(
                State {
                    enabled: false,
                    ..scene
                },
                0,
            )?;
            assert!(with_glass.rgba[..area] != reflected.rgba[..area]);
            assert_eq!(geometry_draws, without_ssr_draws, "{scene:?}");
        }
    }

    for requested in [8, 2, 4, 1] {
        for linked in [false, true] {
            let scene = State {
                glass: 1,
                weighted: true,
                sample_count: requested,
                prepass: true,
                linked,
                ..enabled
            };
            let (image, _) = draw(scene, 300 * 170)?;
            assert!(image.rgba[..area] != reflected.rgba[..area], "{scene:?}");
        }
    }

    let sky = State {
        studio: true,
        ..enabled
    };
    let (hdr_refl, _) = draw(sky, 300 * 170)?;
    let (hdr_msaa, _) = draw(State { msaa: true, ..sky }, 300 * 170)?;
    let (hdr_plain, _) = draw(
        State {
            enabled: false,
            ..sky
        },
        0,
    )?;
    let (hdr_msaa_plain, _) = draw(
        State {
            enabled: false,
            msaa: true,
            ..sky
        },
        0,
    )?;
    assert!(hdr_refl.rgba[..area] != hdr_plain.rgba[..area]);
    assert!(hdr_msaa.rgba[..area] != hdr_msaa_plain.rgba[..area]);
    let empty = State {
        visible: false,
        ..sky
    };
    let (fallback, _) = draw(empty, 300 * 170)?;
    let (probe, _) = draw(
        State {
            enabled: false,
            ..empty
        },
        0,
    )?;
    let difference = fallback.rgba[..area]
        .iter()
        .zip(&probe.rgba)
        .map(|(a, b)| a.abs_diff(*b))
        .max();
    assert!(
        difference.is_some_and(|gap| gap <= 1),
        "probe fallback: {difference:?}"
    );
    Ok(())
}

#[test]
fn fresnel_material_curves_match_backends_and_feed_direct_probe_and_screen_reflections()
-> TestResult {
    use material_fresnel_ui::FresnelDemo;

    const NAME: &str = "examples/puzzle3d/material_fresnel.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("FresnelDemo")?;
    let generated = FresnelDemo::new();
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
    struct Curve {
        enabled: bool,
        power: f64,
        scale: f64,
        bias: f64,
    }
    #[derive(Clone, Copy, Debug)]
    struct State {
        base: Curve,
        coat: Curve,
        curved: bool,
        probe: bool,
        floor: bool,
        ssr: bool,
    }
    struct Frame {
        raster: xrack_assets::Raster,
        mesh_uploads: u64,
        environment_uploads: u64,
        ssr_resolves: u64,
    }
    let mut render = |state: State| -> TestResult<Frame> {
        let mut app = weak.upgrade().ok_or("missing Fresnel demo")?;
        app.set_base_controls(state.base.enabled);
        app.set_base_power(state.base.power);
        app.set_base_scale(state.base.scale);
        app.set_base_bias(state.base.bias);
        app.set_coat_controls(state.coat.enabled);
        app.set_coat_power(state.coat.power);
        app.set_coat_scale(state.coat.scale);
        app.set_coat_bias(state.coat.bias);
        app.set_curved(state.curved);
        app.set_probe(state.probe);
        app.set_floor(state.floor);
        app.set_screen_reflections(state.ssr);
        for (name, value) in [
            ("base-controls", Value::Bool(state.base.enabled)),
            ("base-power", Value::Float(state.base.power)),
            ("base-scale", Value::Float(state.base.scale)),
            ("base-bias", Value::Float(state.base.bias)),
            ("coat-controls", Value::Bool(state.coat.enabled)),
            ("coat-power", Value::Float(state.coat.power)),
            ("coat-scale", Value::Float(state.coat.scale)),
            ("coat-bias", Value::Float(state.coat.bias)),
            ("curved", Value::Bool(state.curved)),
            ("probe", Value::Bool(state.probe)),
            ("floor", Value::Bool(state.floor)),
            ("screen-reflections", Value::Bool(state.ssr)),
        ] {
            dynamic.set(name, value)?;
        }
        let before = gpu.scene_draw_stats();
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(
            png == interpreted.render(&mut preview_gpu)?,
            "different Fresnel output for {state:?}"
        );
        let raster = xrack_assets::decode_png(&png)?;
        assert_eq!(raster.size, [600, 372]);
        Ok(Frame {
            raster,
            mesh_uploads: gpu.scene_mesh_uploads(),
            environment_uploads: gpu.scene_environment_uploads(),
            ssr_resolves: gpu.scene_draw_stats().screen_reflection_resolves
                - before.screen_reflection_resolves,
        })
    };
    let pixel = |frame: &Frame, x: usize, y: usize| {
        let offset = 4 * (y * 600 + x);
        std::array::from_fn::<_, 4, _>(|channel| frame.raster.rgba[offset + channel])
    };
    let difference =
        |before: &Frame, after: &Frame, x: std::ops::Range<usize>, y: std::ops::Range<usize>| {
            y.flat_map(|y| x.clone().map(move |x| [x, y]))
                .filter(|&[x, y]| {
                    pixel(before, x, y)
                        .into_iter()
                        .zip(pixel(after, x, y))
                        .any(|(before, after)| before.abs_diff(after) > 4)
                })
                .count()
        };
    let standard = Curve {
        enabled: false,
        power: 5.0,
        scale: 1.0,
        bias: 0.0,
    };
    let initial = State {
        base: standard,
        coat: standard,
        curved: false,
        probe: false,
        floor: false,
        ssr: false,
    };
    let direct = render(initial)?;
    let ignored = render(State {
        base: Curve {
            scale: 0.0,
            bias: 0.6,
            ..standard
        },
        coat: Curve {
            scale: 0.0,
            bias: 0.7,
            ..standard
        },
        ..initial
    })?;
    assert_eq!(difference(&direct, &ignored, 0..600, 0..320), 0);
    let bases = render(State {
        base: Curve {
            enabled: true,
            bias: 0.30,
            ..standard
        },
        ..initial
    })?;
    let coats = render(State {
        coat: Curve {
            enabled: true,
            bias: 0.30,
            ..standard
        },
        ..initial
    })?;
    assert!(pixel(&bases, 180, 160)[0].saturating_sub(pixel(&direct, 180, 160)[0]) > 40);
    assert!(pixel(&coats, 420, 160)[0].saturating_sub(pixel(&direct, 420, 160)[0]) > 40);
    assert_eq!(pixel(&bases, 420, 160), pixel(&direct, 420, 160));
    assert_eq!(pixel(&coats, 180, 160), pixel(&direct, 180, 160));
    assert_eq!(direct.mesh_uploads, bases.mesh_uploads);
    assert_eq!(direct.mesh_uploads, coats.mesh_uploads);

    let probe = State {
        curved: true,
        probe: true,
        ..initial
    };
    let normal = render(probe)?;
    let base_power = render(State {
        base: Curve {
            power: 1.0,
            ..standard
        },
        ..probe
    })?;
    let coat_power = render(State {
        coat: Curve {
            power: 1.0,
            ..standard
        },
        ..probe
    })?;
    assert!(difference(&normal, &base_power, 90..270, 65..255) > 500);
    assert!(difference(&normal, &coat_power, 330..510, 65..255) > 500);
    assert_eq!(difference(&normal, &base_power, 330..510, 65..255), 0);
    assert_eq!(difference(&normal, &coat_power, 90..270, 65..255), 0);
    assert_eq!(normal.mesh_uploads, coat_power.mesh_uploads);
    assert_eq!(normal.environment_uploads, coat_power.environment_uploads);

    let floor = State {
        floor: true,
        ..initial
    };
    let without_ssr = render(floor)?;
    let with_ssr = render(State { ssr: true, ..floor })?;
    assert!(with_ssr.ssr_resolves > 0);
    assert!(difference(&without_ssr, &with_ssr, 0..600, 0..320) > 100);
    let zero = State {
        base: Curve {
            enabled: true,
            scale: 0.0,
            ..standard
        },
        ..floor
    };
    let zero_smooth = render(zero)?;
    let zero_ssr = render(State { ssr: true, ..zero })?;
    assert_eq!(difference(&zero_smooth, &zero_ssr, 0..600, 0..320), 0);
    assert_eq!(zero_smooth.mesh_uploads, zero_ssr.mesh_uploads);
    Ok(())
}

#[test]
fn material_light_probes_override_both_ibl_lobes_and_share_gpu_resources() -> TestResult {
    use material_probe_ui::MaterialProbeDemo;

    const NAME: &str = "examples/puzzle3d/material_probe.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("MaterialProbeDemo")?;
    let generated = MaterialProbeDemo::new();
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
    struct Options {
        material: bool,
        swapped: bool,
        global: bool,
        local: bool,
        transparent: bool,
        intensity: f64,
        horizon: f64,
    }
    let mut render = |options: Options| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing material probe demo")?;
        app.set_overrides(options.material);
        app.set_swapped(options.swapped);
        app.set_global_probe(options.global);
        app.set_local_probe(options.local);
        app.set_transparent(options.transparent);
        app.set_intensity(options.intensity);
        app.set_horizon(options.horizon);
        for (name, value) in [
            ("overrides", Value::Bool(options.material)),
            ("swapped", Value::Bool(options.swapped)),
            ("global-probe", Value::Bool(options.global)),
            ("local-probe", Value::Bool(options.local)),
            ("transparent", Value::Bool(options.transparent)),
            ("intensity", Value::Float(options.intensity)),
            ("horizon", Value::Float(options.horizon)),
        ] {
            dynamic.set(name, value)?;
        }
        let png = aot.render(&mut gpu)?.to_vec();
        assert_eq!(
            png.as_slice(),
            interpreted.render(&mut preview_gpu)?,
            "{options:?}"
        );
        let raster = xrack_assets::decode_png(&png)?;
        assert_eq!(raster.size, [420, 264]);
        let pixel = |x: usize, y: usize| {
            let start = (y * 420 + x) * 4;
            [
                raster.rgba[start],
                raster.rgba[start + 1],
                raster.rgba[start + 2],
            ]
        };
        let counters = [&gpu, &preview_gpu].map(|gpu| {
            let stats = gpu.scene_draw_stats();
            (
                gpu.scene_environment_uploads(),
                stats.mesh_vertex_bytes_uploaded,
                stats.environment_horizon_prefilters,
            )
        });
        Ok(([pixel(162, 96), pixel(258, 96), pixel(8, 8)], counters))
    };
    let initial = Options {
        material: true,
        swapped: false,
        global: true,
        local: false,
        transparent: false,
        intensity: 1.0,
        horizon: 0.0,
    };
    let warm = |p: [u8; 3]| p[0] > p[2].saturating_add(24);
    let cool = |p: [u8; 3]| p[2] > p[0].saturating_add(24);
    let (mixed, initial_counters) = render(initial)?;
    assert!(warm(mixed[0]) && cool(mixed[1]), "{mixed:?}");
    assert!(initial_counters.iter().all(|&(uploads, ..)| uploads == 2));

    let (swapped, swapped_counters) = render(Options {
        swapped: true,
        ..initial
    })?;
    assert!(cool(swapped[0]) && warm(swapped[1]), "{swapped:?}");
    assert_eq!(initial_counters, swapped_counters);
    assert_eq!(mixed[2], swapped[2]);

    let (fallback, _) = render(Options {
        material: false,
        ..initial
    })?;
    assert_eq!(fallback[0], swapped[0]);
    assert_eq!(fallback[1], mixed[1]);
    let (local, _) = render(Options {
        swapped: true,
        local: true,
        ..initial
    })?;
    assert_eq!(local[0], swapped[0]);
    assert_eq!(local[1], fallback[1]);
    assert_ne!(local[1], swapped[1]);

    let material_only = Options {
        global: false,
        ..initial
    };
    let (only, _) = render(material_only)?;
    assert_eq!(only, mixed);
    let (dark, _) = render(Options {
        intensity: 0.0,
        ..material_only
    })?;
    assert!(dark[..2].iter().flatten().all(|&v| v < 12), "{dark:?}");
    assert_eq!(dark[2], only[2]);
    let masked = Options {
        horizon: 1.0,
        ..material_only
    };
    let (occluded, masked_counters) = render(masked)?;
    assert_ne!(occluded[0], only[0]);
    assert_eq!(
        masked_counters.map(|(uploads, _, masks)| (uploads, masks)),
        [(2, 2); 2]
    );
    let (blended, blended_counters) = render(Options {
        transparent: true,
        ..masked
    })?;
    assert!(warm(blended[0]) && cool(blended[1]), "{blended:?}");
    assert_eq!(blended_counters, masked_counters);
    Ok(())
}

#[test]
fn mounted_reflection_probes_follow_camera_lod_and_reuse_cubes_in_both_backends() -> TestResult {
    use subtree_lod_probes_ui::SubtreeLodProbesDemo;

    const NAME: &str = "examples/puzzle3d/subtree_lod_probes.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("SubtreeLodProbesDemo")?;
    let app = SubtreeLodProbesDemo::new();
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

    #[derive(Clone, Copy, Debug)]
    struct State {
        camera: f64,
        roll: f64,
        visible: bool,
        imported: &'static str,
        layers: i64,
        extra_near: bool,
        guides: bool,
        parallax: bool,
        panorama: bool,
    }
    let initial = State {
        camera: 5.0,
        roll: 0.0,
        visible: true,
        imported: "",
        layers: 1,
        extra_near: true,
        guides: false,
        parallax: true,
        panorama: false,
    };
    let mut render = |state: State| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing mounted probe scene")?;
        app.set_camera_z(state.camera);
        app.set_anchor_roll(state.roll);
        app.set_anchor_visible(state.visible);
        app.set_imported_node(state.imported.into());
        app.set_feed_layers(state.layers);
        app.set_extra_near(state.extra_near);
        app.set_guides(state.guides);
        app.set_parallax(state.parallax);
        app.set_panorama(state.panorama);
        for (name, value) in [
            ("camera-z", Value::Float(state.camera)),
            ("anchor-roll", Value::Float(state.roll)),
            ("anchor-visible", Value::Bool(state.visible)),
            ("imported-node", Value::String(state.imported.into())),
            ("feed-layers", Value::Int(state.layers)),
            ("extra-near", Value::Bool(state.extra_near)),
            ("guides", Value::Bool(state.guides)),
            ("parallax", Value::Bool(state.parallax)),
            ("panorama", Value::Bool(state.panorama)),
        ] {
            dynamic.set(name, value)?;
        }
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(
            png.as_slice() == interpreter.render(&mut other_gpu)?,
            "{state:?}"
        );
        let a = gpu.scene_draw_stats();
        let b = other_gpu.scene_draw_stats();
        assert_eq!(
            a.reflection_capture_faces, b.reflection_capture_faces,
            "{state:?}"
        );
        assert_eq!(
            a.mesh_vertex_bytes_uploaded, b.mesh_vertex_bytes_uploaded,
            "{state:?}"
        );
        Ok((xrack_assets::decode_png(&png)?, a))
    };
    let pixel = |image: &xrack_assets::Raster, view: usize| -> [u8; 3] {
        let offset = (77 * image.size[0] as usize + view * 210 + 105) * 4;
        std::array::from_fn(|channel| image.rgba[offset + channel])
    };
    let warm = |[r, _, b]: [u8; 3]| r > b.saturating_add(32);
    let blue = |[r, _, b]: [u8; 3]| b > r.saturating_add(32);
    let green = |[r, g, b]: [u8; 3]| g > r.max(b).saturating_add(32);
    let (near, cold) = render(initial)?;
    assert!(warm(pixel(&near, 0)), "{:?}", pixel(&near, 0));
    assert!(blue(pixel(&near, 1)), "{:?}", pixel(&near, 1));
    assert_eq!(cold.reflection_capture_faces, 12);
    let (far, switched) = render(State {
        camera: 12.0,
        ..initial
    })?;
    assert!(blue(pixel(&far, 0)), "{:?}", pixel(&far, 0));
    assert_eq!(
        cold.reflection_capture_faces,
        switched.reflection_capture_faces
    );
    let (changed_layers, layers) = render(State {
        layers: 2,
        ..initial
    })?;
    assert!(warm(pixel(&changed_layers, 0)));
    assert!(
        green(pixel(&changed_layers, 1)),
        "{:?}",
        pixel(&changed_layers, 1)
    );
    assert_eq!(
        layers.reflection_capture_faces,
        cold.reflection_capture_faces + 6
    );
    let (returned, cached) = render(initial)?;
    assert!(returned.rgba == near.rgba);
    assert_eq!(
        cached.reflection_capture_faces,
        layers.reflection_capture_faces
    );
    assert_eq!(
        cached.mesh_vertex_bytes_uploaded,
        cold.mesh_vertex_bytes_uploaded
    );

    let (rotated, guides) = render(State {
        roll: 20.0,
        guides: true,
        ..initial
    })?;
    assert!(guides.reflection_debug_draws > cached.reflection_debug_draws);
    assert_eq!(
        guides.reflection_capture_faces,
        cached.reflection_capture_faces
    );
    assert!(warm(pixel(&rotated, 0)));
    assert!(rotated.rgba != near.rgba);
    let (projected, _) = render(State {
        roll: 20.0,
        ..initial
    })?;
    let (uncorrected, plain) = render(State {
        roll: 20.0,
        parallax: false,
        ..initial
    })?;
    assert!(projected.rgba != uncorrected.rgba);
    assert_eq!(
        plain.reflection_capture_faces,
        cached.reflection_capture_faces
    );

    for state in [
        State {
            roll: 90.0,
            ..initial
        },
        State {
            visible: false,
            ..initial
        },
        State {
            imported: "missing",
            ..initial
        },
    ] {
        let (inactive, stats) = render(state)?;
        assert!(
            !warm(pixel(&inactive, 0)),
            "{state:?}, {:?}",
            pixel(&inactive, 0)
        );
        assert!(blue(pixel(&inactive, 1)));
        assert_eq!(
            stats.reflection_capture_faces,
            cached.reflection_capture_faces
        );
    }
    let (imported, mounted) = render(State {
        imported: "Moving light",
        ..initial
    })?;
    assert!(warm(pixel(&imported, 0)), "{:?}", pixel(&imported, 0));
    assert_eq!(
        mounted.reflection_capture_faces,
        cached.reflection_capture_faces + 6
    );

    let panorama = State {
        panorama: true,
        parallax: false,
        ..initial
    };
    let (unrotated, first) = render(panorama)?;
    let (rotated, next) = render(State {
        roll: 20.0,
        ..panorama
    })?;
    let mirror = |image: &xrack_assets::Raster| {
        (35..120)
            .flat_map(|y| (55..150).map(move |x| (y * 420 + x) * 4))
            .map(|offset| {
                [
                    image.rgba[offset],
                    image.rgba[offset + 1],
                    image.rgba[offset + 2],
                ]
            })
            .collect::<Vec<_>>()
    };
    assert!(mirror(&unrotated) != mirror(&rotated));
    assert_eq!(
        next.reflection_capture_faces,
        first.reflection_capture_faces
    );
    Ok(())
}

#[test]
fn reflection_probes_sample_named_captures_and_keep_sliced_faces_coherent() -> TestResult {
    use probe_capture_feed_ui::ProbeCaptureFeedDemo;

    const NAME: &str = "examples/puzzle3d/probe_capture_feed.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, inputs) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    assert!(
        inputs
            .iter()
            .any(|path| path.ends_with("capture_material_display.wgsl"))
    );
    let dynamic = program.create("ProbeCaptureFeedDemo")?;
    let app = ProbeCaptureFeedDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut preview_gpu) = (renderer()?, renderer()?);
    let mut draw = || -> TestResult<([[u8; 3]; 2], [u64; 5])> {
        let png = aot.render_animated(&mut gpu)?;
        assert!(png == interpreted.render_animated(&mut preview_gpu)?);
        let raster = xrack_assets::decode_png(png)?;
        let pixels = [(266, 135), (452, 47)].map(|(x, y)| {
            let start = (y * 532 + x) * 4;
            std::array::from_fn(|c| raster.rgba[start + c])
        });
        let work = |renderer: &Renderer| {
            let stats = renderer.scene_draw_stats();
            [
                stats.scene_capture_passes,
                stats.scene_capture_bytes_allocated,
                stats.reflection_capture_faces,
                stats.reflection_cubemap_updates,
                stats.reflection_prefilter_passes,
            ]
        };
        assert_eq!(work(&gpu), work(&preview_gpu));
        Ok((pixels, work(&gpu)))
    };
    let (warm, first) = draw()?;
    assert!(warm[0][0] > warm[0][2].saturating_add(100), "{warm:?}");
    assert_eq!(&first[..4], &[1, 266 * 135 * 8, 6, 1]);
    assert_eq!(
        draw()?.1,
        first,
        "unchanged inputs reuse color and cubemap textures"
    );
    let mut app = weak.upgrade().ok_or("missing probe capture feed demo")?;

    // This changes only the capture descriptor. The probe projection and
    // source scene stay stable, so the feed revision must invalidate it.
    app.set_source_layer(4);
    dynamic.set("source-layer", Value::Int(4))?;
    let (cool, changed) = draw()?;
    assert!(cool[0][2] > cool[0][0].saturating_add(100), "{cool:?}");
    assert_eq!(&changed[..4], &[2, first[1], 12, 2]);

    app.set_inset(true);
    dynamic.set("inset", Value::Bool(true))?;
    let (inset, reused) = draw()?;
    assert_eq!(inset, [cool[0], [71, 142, 216]]);
    assert_eq!(
        reused, changed,
        "direct effect and probe share the same feed"
    );

    app.set_refresh("first-frame".into());
    dynamic.set("refresh", Value::String("first-frame".into()))?;
    let (fixed, locked) = draw()?;
    assert_eq!(fixed, inset);
    assert_eq!(&locked[..4], &[2, first[1], 18, 3]);
    app.set_source_layer(2);
    app.set_inset(false);
    dynamic.set("source-layer", Value::Int(2))?;
    dynamic.set("inset", Value::Bool(false))?;
    let (frozen, skipped) = draw()?;
    assert_eq!(frozen[0], cool[0]);
    assert_eq!(
        skipped, locked,
        "the completed first-frame probe no longer needs its private feed"
    );

    app.set_revision(1);
    dynamic.set("revision", Value::Int(1))?;
    let (refresh, updated) = draw()?;
    assert_eq!(refresh[0], warm[0]);
    assert_eq!(&updated[..4], &[3, first[1], 24, 4]);

    app.set_source_layer(4);
    app.set_refresh("on-change".into());
    app.set_slicing("individual-faces".into());
    dynamic.set("source-layer", Value::Int(4))?;
    dynamic.set("refresh", Value::String("on-change".into()))?;
    dynamic.set("slicing", Value::String("individual-faces".into()))?;
    let (previous, sliced) = draw()?;
    assert_eq!(
        previous[0], warm[0],
        "old cube is published while filtering"
    );
    assert_eq!(&sliced[..4], &[4, first[1], 25, 4]);
    assert_eq!(
        sliced[4], updated[4],
        "one base face is recorded before filtering"
    );
    app.set_source_layer(2);
    dynamic.set("source-layer", Value::Int(2))?;
    let (while_filtering, dirty) = draw()?;
    assert_eq!(while_filtering[0], warm[0]);
    assert_eq!(
        &dirty[..4],
        &[sliced[0] + 1, sliced[1] * 2, sliced[2] + 1, sliced[3]]
    );
    let mut complete = false;
    for step in 1..=10 {
        let (frame, stats) = draw()?;
        assert_eq!(
            &stats[..2],
            &dirty[..2],
            "unchanged live inputs reuse the replacement texture"
        );
        assert_eq!(stats[2], (dirty[2] + step).min(sliced[2] + 5));
        if stats[3] > sliced[3] {
            assert_eq!(frame[0], cool[0]);
            complete = true;
            break;
        }
        assert_eq!(frame[0], warm[0]);
    }
    assert!(complete);

    let (still_cool, next) = draw()?;
    assert_eq!(still_cool[0], cool[0]);
    assert_eq!(
        &next[..4],
        &[dirty[0], dirty[1], sliced[2] + 6, sliced[3] + 1]
    );
    let mut refreshed = false;
    for step in 1..=11 {
        let (frame, stats) = draw()?;
        assert_eq!(&stats[..2], &next[..2]);
        assert_eq!(stats[2], (next[2] + step).min(next[2] + 5));
        if stats[3] > next[3] {
            assert_eq!(frame[0], warm[0]);
            refreshed = true;
            break;
        }
        assert_eq!(frame[0], cool[0]);
    }
    assert!(
        refreshed,
        "the newer feed is published after the first complete cube"
    );
    Ok(())
}

#[test]
fn sliced_probes_pin_only_consumed_mrt_attachments_through_the_last_base_face() -> TestResult {
    use probe_capture_feed_ui::ProbeCaptureFeedDemo;

    const NAME: &str = "examples/puzzle3d/probe_capture_feed.xr";
    const PIXELS: u64 = 266 * 135;
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ProbeCaptureFeedDemo")?;
    let mut app = ProbeCaptureFeedDemo::new();
    app.set_inset(true);
    app.set_inset_depth(true);
    app.set_combine_feed(true);
    app.set_slicing("individual-faces".into());
    for name in ["inset", "inset-depth", "combine-feed"] {
        dynamic.set(name, Value::Bool(true))?;
    }
    dynamic.set("slicing", Value::String("individual-faces".into()))?;
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut preview_gpu) = (renderer()?, renderer()?);
    let mut draw = || -> TestResult<([[u8; 3]; 2], [u64; 6])> {
        let png = aot.render_animated(&mut gpu)?;
        assert!(png == interpreted.render_animated(&mut preview_gpu)?);
        let raster = xrack_assets::decode_png(png)?;
        let pixels = [(266, 135), (452, 47)].map(|(x, y)| {
            let start = (y * 532 + x) * 4;
            std::array::from_fn(|c| raster.rgba[start + c])
        });
        let work = |renderer: &Renderer| {
            let stats = renderer.scene_draw_stats();
            [
                stats.scene_capture_passes,
                stats.scene_capture_mrt_passes,
                stats.scene_capture_bytes_allocated,
                stats.reflection_capture_faces,
                stats.reflection_cubemap_updates,
                stats.reflection_prefilter_passes,
            ]
        };
        assert_eq!(work(&gpu), work(&preview_gpu));
        Ok((pixels, work(&gpu)))
    };

    let (warm_inset, first) = draw()?;
    assert_eq!(first, [1, 1, PIXELS * 12, 1, 0, 0]);
    let mut app = weak.upgrade().ok_or("missing probe MRT fixture")?;
    app.set_source_layer(4);
    dynamic.set("source-layer", Value::Int(4))?;
    let (cool_inset, changed) = draw()?;
    assert_eq!(changed, [2, 2, PIXELS * 20, 2, 0, 0]);
    assert!(cool_inset[1][2] > warm_inset[1][2] + 70);

    for face in 3..=6 {
        let (_, work) = draw()?;
        assert_eq!(work, [2, 2, PIXELS * 20, face, 0, 0]);
    }
    let mut warm = None;
    for _ in 0..6 {
        let (image, work) = draw()?;
        assert_eq!(&work[..4], &[2, 2, PIXELS * 20, 6]);
        if work[4] == 1 {
            assert!(image[0][0] > image[0][2].saturating_add(100), "{image:?}");
            warm = Some(image[0]);
        }
    }
    let warm = warm.ok_or("warm cube was not published")?;

    for face in 7..=12 {
        let (image, work) = draw()?;
        assert_eq!(image[0], warm);
        assert_eq!(&work[..5], &[2, 2, PIXELS * 20, face, 1]);
    }
    app.set_source_layer(2);
    dynamic.set("source-layer", Value::Int(2))?;
    let (live, filtering) = draw()?;
    assert_eq!(live[0], warm);
    assert_eq!(&filtering[..5], &[3, 3, PIXELS * 20, 12, 1]);
    assert_eq!(
        live[1], warm_inset[1],
        "the live inset updates without a new texture"
    );
    let mut cool = None;
    for _ in 0..5 {
        let (image, work) = draw()?;
        assert_eq!(&work[..4], &[3, 3, PIXELS * 20, 12]);
        if work[4] == 2 {
            assert!(image[0][2] > image[0][0].saturating_add(100), "{image:?}");
            cool = Some(image[0]);
        }
    }
    assert!(cool.is_some(), "the filtered cube kept its original source");

    app.set_slicing("none".into());
    app.set_reflected_inset(true);
    app.set_combine_feed(false);
    dynamic.set("slicing", Value::String("none".into()))?;
    dynamic.set("reflected-inset", Value::Bool(true))?;
    dynamic.set("combine-feed", Value::Bool(false))?;
    let (split, split_stats) = draw()?;
    assert!(split[1][0] > split[1][2].saturating_add(70), "{split:?}");
    app.set_combine_feed(true);
    dynamic.set("combine-feed", Value::Bool(true))?;
    let (combined, combined_stats) = draw()?;
    assert_eq!(
        combined, split,
        "the joint viewport capture still samples its local probe"
    );
    assert_eq!(combined_stats[0], split_stats[0] + 1);
    assert_eq!(combined_stats[1], split_stats[1] + 1);
    assert_eq!(&combined_stats[3..], &split_stats[3..]);
    app.set_debug_view(true);
    dynamic.set("debug-view", Value::Bool(true))?;
    assert_eq!(
        draw()?.1,
        combined_stats,
        "probe guides do not redraw named inputs"
    );
    Ok(())
}

#[test]
fn sliced_probes_preserve_live_item_inputs_without_freezing_the_viewport() -> TestResult {
    use probe_capture_feed_ui::ProbeCaptureFeedDemo;

    const NAME: &str = "examples/puzzle3d/probe_capture_feed.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let warmer = |pixel: [u8; 3]| pixel[0] > pixel[2].saturating_add(100);
    let cooler = |pixel: [u8; 3]| pixel[2] > pixel[0].saturating_add(100);
    for mipmaps in [false, true] {
        let dynamic = program.create("ProbeCaptureFeedDemo")?;
        let mut app = ProbeCaptureFeedDemo::new();
        app.set_item_source(true);
        app.set_inset(true);
        app.set_item_mipmaps(mipmaps);
        app.set_item_base(mipmaps);
        app.set_slicing("individual-faces".into());
        for (name, value) in [
            ("item-source", true),
            ("inset", true),
            ("item-mipmaps", mipmaps),
            ("item-base", mipmaps),
        ] {
            dynamic.set(name, Value::Bool(value))?;
        }
        dynamic.set("slicing", Value::String("individual-faces".into()))?;
        let weak = app.as_weak();
        let mut aot = PreviewScene::new(Box::new(app));
        let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
        let (mut gpu, mut preview_gpu) = (renderer()?, renderer()?);
        let mut draw = || -> TestResult<([[u8; 3]; 2], [u64; 6])> {
            let png = aot.render_animated(&mut gpu)?;
            assert!(png == interpreted.render_animated(&mut preview_gpu)?);
            let raster = xrack_assets::decode_png(png)?;
            let pixels = [(266, 135), (452, 47)].map(|(x, y)| {
                let start = (y * 532 + x) * 4;
                std::array::from_fn(|c| raster.rgba[start + c])
            });
            let work = |renderer: &Renderer| {
                let stats = renderer.scene_draw_stats();
                assert_eq!(stats.scene_capture_passes, 0);
                [
                    stats.reflection_capture_faces,
                    stats.reflection_cubemap_updates,
                    stats.item_texture_allocations,
                    stats.item_texture_mip_allocations,
                    stats.item_texture_captures,
                    stats.mesh_vertex_bytes_uploaded,
                ]
            };
            assert_eq!(work(&gpu), work(&preview_gpu));
            Ok((pixels, work(&gpu)))
        };
        let (initial, first) = draw()?;
        assert_eq!(&first[..5], &[1, 0, 2, u64::from(mipmaps), 2]);
        assert!(warmer(initial[1]));

        let mut app = weak.upgrade().ok_or("missing probe item texture demo")?;
        app.set_badge_lit(true);
        dynamic.set("badge-lit", Value::Bool(true))?;
        let (badge, next) = draw()?;
        assert_eq!(badge[1], initial[1]);
        assert_eq!(next, [2, 0, first[2], first[3], first[4] + 1, first[5]]);

        app.set_source_layer(4);
        dynamic.set("source-layer", Value::Int(4))?;
        let (live, changed) = draw()?;
        assert!(cooler(live[1]));
        assert_eq!(
            changed,
            [
                3,
                0,
                next[2] + u64::from(!mipmaps),
                next[3] + u64::from(mipmaps),
                next[4] + 1,
                next[5]
            ],
            "replace only the image that the pending probe actually samples"
        );
        let mut published = [0; 3];
        let mut warmed = changed;
        for _ in 0..9 {
            let (image, work) = draw()?;
            assert_eq!(&work[2..5], &changed[2..5]);
            if work[1] == 1 {
                published = image[0];
                // A later face can be the first view of a reflected mesh.
                warmed = work;
                assert_eq!(work[0], 6);
            }
        }
        assert!(warmer(published), "{published:?}");

        // When only the roughness mips are left, the producer can redraw
        // the current image in place even though the probe hasn't published.
        for face in 7..=12 {
            let (image, work) = draw()?;
            assert_eq!(image[0], published);
            assert_eq!(&work[..2], &[face, 1]);
            assert_eq!(&work[2..], &warmed[2..]);
        }
        app.set_source_layer(2);
        dynamic.set("source-layer", Value::Int(2))?;
        let (image, filtering) = draw()?;
        assert!(warmer(image[1]));
        assert_eq!(
            filtering,
            [12, 1, warmed[2], warmed[3], warmed[4] + 1, warmed[5]]
        );
        let mut cool_published = false;
        for _ in 0..5 {
            let (image, work) = draw()?;
            assert_eq!(&work[2..], &filtering[2..]);
            if work[1] == 2 {
                assert!(cooler(image[0]), "{image:?}");
                cool_published = true;
            }
        }
        assert!(cool_published);
        for _ in 0..12 {
            draw()?;
        }
        let (stable, settled) = draw()?;
        assert_eq!(&settled[..2], &[18, 3]);
        assert!(warmer(stable[0]));

        app.set_badge_lit(false);
        dynamic.set("badge-lit", Value::Bool(false))?;
        let (unrelated, work) = draw()?;
        assert_eq!(unrelated, stable);
        assert_eq!(
            work,
            [18, 3, settled[2], settled[3], settled[4] + 1, settled[5]]
        );
    }
    Ok(())
}

#[test]
fn reflection_work_budgets_preserve_snapshots_and_share_work_between_probes() -> TestResult {
    use probe_capture_feed_ui::ProbeCaptureFeedDemo;

    const NAME: &str = "examples/puzzle3d/probe_capture_feed.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Work {
        faces: u64,
        filters: u64,
        publications: u64,
        item_allocations: u64,
    }
    for two in [false, true] {
        let dynamic = program.create("ProbeCaptureFeedDemo")?;
        let mut app = ProbeCaptureFeedDemo::new();
        let (faces, filters, refresh) = if two {
            (1, 30, "every-frame")
        } else {
            (2, 3, "on-change")
        };
        app.set_two_probes(two);
        app.set_item_source(!two);
        app.set_inset(!two);
        app.set_face_budget(faces);
        app.set_filter_budget(filters);
        app.set_refresh(refresh.into());
        for (name, value) in [("two-probes", two), ("item-source", !two), ("inset", !two)] {
            dynamic.set(name, Value::Bool(value))?;
        }
        dynamic.set("face-budget", Value::Int(faces))?;
        dynamic.set("filter-budget", Value::Int(filters))?;
        dynamic.set("refresh", Value::String(refresh.into()))?;
        let weak = app.as_weak();
        let mut aot = PreviewScene::new(Box::new(app));
        let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
        let (mut gpu, mut preview_gpu) = (renderer()?, renderer()?);
        let mut draw = || -> TestResult<([[u8; 3]; 2], Work)> {
            let png = aot.render_animated(&mut gpu)?;
            assert!(png == interpreted.render_animated(&mut preview_gpu)?);
            let raster = xrack_assets::decode_png(png)?;
            let pixels = [(266, 135), (452, 47)].map(|(x, y)| {
                let start = (y * 532 + x) * 4;
                std::array::from_fn(|c| raster.rgba[start + c])
            });
            let work = |renderer: &Renderer| {
                let stats = renderer.scene_draw_stats();
                Work {
                    faces: stats.reflection_capture_faces,
                    filters: stats.reflection_prefilter_passes,
                    publications: stats.reflection_cubemap_updates,
                    item_allocations: stats.item_texture_allocations,
                }
            };
            assert_eq!(work(&gpu), work(&preview_gpu));
            Ok((pixels, work(&gpu)))
        };
        let mut app = weak.upgrade().ok_or("missing reflection budget fixture")?;
        if two {
            for frame in 1..=12_u64 {
                let (_, work) = draw()?;
                assert_eq!(
                    work,
                    Work {
                        faces: frame,
                        filters: frame.saturating_sub(10) * 30,
                        publications: frame.saturating_sub(10),
                        item_allocations: 0,
                    },
                    "the probes alternate base faces before either can publish"
                );
            }
            app.set_filter_budget(3);
            dynamic.set("filter-budget", Value::Int(3))?;
            let mut last = Work {
                faces: 12,
                filters: 60,
                publications: 2,
                item_allocations: 0,
            };
            for _ in 0..36 {
                let (_, work) = draw()?;
                assert!(work.faces - last.faces <= 1, "{last:?} -> {work:?}");
                assert!(work.filters - last.filters <= 3, "{last:?} -> {work:?}");
                last = work;
            }
            assert!(last.publications >= 4, "{last:?}");
        } else {
            let (_, first) = draw()?;
            assert_eq!(
                first,
                Work {
                    faces: 2,
                    filters: 0,
                    publications: 0,
                    item_allocations: 2
                }
            );
            app.set_source_layer(4);
            dynamic.set("source-layer", Value::Int(4))?;
            let (live, next) = draw()?;
            assert!(live[1][2] > live[1][0].saturating_add(100));
            assert_eq!(
                next,
                Work {
                    faces: 4,
                    filters: 0,
                    publications: 0,
                    item_allocations: 3
                }
            );
            for filters in [3, 6, 9, 12] {
                let (_, work) = draw()?;
                assert_eq!(
                    work,
                    Work {
                        faces: 6,
                        filters,
                        publications: 0,
                        item_allocations: 3
                    }
                );
            }
            app.set_filter_budget(0);
            dynamic.set("filter-budget", Value::Int(0))?;
            let (warm, work) = draw()?;
            assert_eq!(
                work,
                Work {
                    faces: 6,
                    filters: 30,
                    publications: 1,
                    item_allocations: 3
                }
            );
            assert!(warm[0][0] > warm[0][2].saturating_add(100), "{warm:?}");
            assert_eq!(warm[1], live[1]);

            app.set_filter_budget(3);
            dynamic.set("filter-budget", Value::Int(3))?;
            for _ in 0..11 {
                let (previous, work) = draw()?;
                assert_eq!(work.publications, 1);
                assert_eq!(previous[0], warm[0]);
            }
            let (cool, work) = draw()?;
            assert_eq!(
                work,
                Work {
                    faces: 12,
                    filters: 60,
                    publications: 2,
                    item_allocations: 3
                }
            );
            assert!(cool[0][2] > cool[0][0].saturating_add(100), "{cool:?}");
        }
    }
    Ok(())
}

#[test]
fn reflection_texel_budgets_resume_partial_faces_and_produce_the_same_cube() -> TestResult {
    use probe_capture_feed_ui::ProbeCaptureFeedDemo;

    const NAME: &str = "examples/puzzle3d/probe_capture_feed.xr";
    const FILTER_TEXELS: u64 = 6 * (32 * 32 + 16 * 16 + 8 * 8 + 4 * 4 + 2 * 2 + 1);
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ProbeCaptureFeedDemo")?;
    let mut app = ProbeCaptureFeedDemo::new();
    app.set_probe_size(64);
    app.set_inset(true);
    dynamic.set("probe-size", Value::Int(64))?;
    dynamic.set("inset", Value::Bool(true))?;
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut preview_gpu) = (renderer()?, renderer()?);
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Work {
        faces: u64,
        passes: u64,
        texels: u64,
        publications: u64,
    }
    let mut draw = || -> TestResult<([u8; 3], Work, Vec<u8>)> {
        let png = aot.render_animated(&mut gpu)?;
        assert!(png == interpreted.render_animated(&mut preview_gpu)?);
        let raster = xrack_assets::decode_png(png)?;
        let start = (135 * 532 + 266) * 4;
        let pixel = std::array::from_fn(|channel| raster.rgba[start + channel]);
        let work = |renderer: &Renderer| {
            let stats = renderer.scene_draw_stats();
            Work {
                faces: stats.reflection_capture_faces,
                passes: stats.reflection_prefilter_passes,
                texels: stats.reflection_prefilter_texels,
                publications: stats.reflection_cubemap_updates,
            }
        };
        assert_eq!(work(&gpu), work(&preview_gpu));
        Ok((pixel, work(&gpu), png.to_vec()))
    };
    let (warm, mut previous, _) = draw()?;
    assert!(warm[0] > warm[2].saturating_add(100), "{warm:?}");
    assert_eq!(
        previous,
        Work {
            faces: 6,
            passes: 36,
            texels: FILTER_TEXELS,
            publications: 1
        }
    );
    let mut app = weak.upgrade().ok_or("missing probe texel budget fixture")?;
    app.set_source_layer(4);
    dynamic.set("source-layer", Value::Int(4))?;
    for (pass_cap, texel_cap, passes, texels) in [
        (0, 13, 1, 13),
        (0, 13, 1, 13),
        (0, 13, 1, 13),
        (1, 1280, 1, 985),
        (0, 1301, 2, 1301),
    ] {
        app.set_filter_budget(pass_cap);
        app.set_texel_budget(texel_cap);
        dynamic.set("filter-budget", Value::Int(pass_cap))?;
        dynamic.set("texel-budget", Value::Int(texel_cap))?;
        let (visible, work, _) = draw()?;
        assert_eq!(visible, warm, "an unfinished mip face is never published");
        assert_eq!(
            work,
            Work {
                faces: 12,
                passes: previous.passes + passes,
                texels: previous.texels + texels,
                publications: 1,
            }
        );
        previous = work;
    }
    app.set_texel_budget(0);
    dynamic.set("texel-budget", Value::Int(0))?;
    let (cool, completed, filtered) = draw()?;
    assert!(cool[2] > cool[0].saturating_add(100), "{cool:?}");
    assert_eq!(
        completed,
        Work {
            faces: 12,
            passes: 76,
            texels: FILTER_TEXELS * 2,
            publications: 2
        }
    );

    let mut unlimited = ProbeCaptureFeedDemo::new();
    unlimited.set_probe_size(64);
    unlimited.set_source_layer(4);
    unlimited.set_inset(true);
    let mut reference = PreviewScene::new(Box::new(unlimited));
    assert!(
        filtered == reference.render_animated(&mut renderer()?)?,
        "splitting a face preserves its fragment coordinates and previous rows"
    );

    app.set_probe_size(32);
    app.set_two_probes(true);
    app.set_face_budget(1);
    app.set_filter_budget(2);
    app.set_texel_budget(139);
    for (name, value) in [
        ("probe-size", 32),
        ("face-budget", 1),
        ("filter-budget", 2),
        ("texel-budget", 139),
    ] {
        dynamic.set(name, Value::Int(value))?;
    }
    dynamic.set("two-probes", Value::Bool(true))?;
    let mut previous = completed;
    for _ in 0..60 {
        let (_, work, _) = draw()?;
        assert!(work.faces - previous.faces <= 1, "{previous:?} -> {work:?}");
        assert!(
            work.passes - previous.passes <= 2,
            "{previous:?} -> {work:?}"
        );
        assert!(
            work.texels - previous.texels <= 139,
            "{previous:?} -> {work:?}"
        );
        if work.publications == completed.publications + 2 {
            assert_eq!(work.faces, completed.faces + 12);
            assert_eq!(work.texels, completed.texels + 2 * 2046);
            return Ok(());
        }
        previous = work;
    }
    Err("both probes should publish within the shared texel budget".into())
}

#[test]
fn reflection_probe_guides_respect_depth_and_reuse_reflected_lighting() -> TestResult {
    use live_reflections_ui::LiveReflectionsDemo;

    const NAME: &str = "examples/puzzle3d/live_reflections.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("LiveReflectionsDemo")?;
    let mut app = LiveReflectionsDemo::new();
    app.set_probe_x(1.9);
    dynamic.set("probe-x", Value::Float(1.9))?;
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut preview_gpu) = (renderer()?, renderer()?);
    let mut draw = || -> TestResult<(Vec<u8>, [usize; 2], [u64; 4])> {
        let png = aot.render_animated(&mut gpu)?;
        assert!(png == interpreted.render_animated(&mut preview_gpu)?);
        let raster = xrack_assets::decode_png(png)?;
        let scene = raster.rgba[..532 * 270 * 4].to_vec();
        let mut guides = [0; 2];
        for &[red, green, blue, _] in scene.as_chunks::<4>().0 {
            guides[0] += usize::from(red < 55 && green > 225 && blue > 246);
            guides[1] += usize::from(red > 248 && (173..=212).contains(&green) && blue < 65);
        }
        let work = |renderer: &Renderer| {
            let stats = renderer.scene_draw_stats();
            [
                stats.reflection_cubemap_updates,
                stats.reflection_debug_draws,
                stats.multisample_resolves,
                stats.supersample_resolves,
            ]
        };
        assert_eq!(work(&gpu), work(&preview_gpu));
        Ok((scene, guides, work(&gpu)))
    };

    let (plain, colors, first) = draw()?;
    assert_eq!(colors, [0, 0]);
    let mut app = weak.upgrade().ok_or("missing probe guide fixture")?;
    app.set_debug_view(true);
    dynamic.set("debug-view", Value::Bool(true))?;
    let (with_guides, colors, enabled) = draw()?;
    assert!(colors[0] > 50 && colors[1] > 1, "{colors:?}");
    assert_eq!(enabled, [first[0], first[1] + 1, first[2], first[3]]);
    app.set_debug_view(false);
    dynamic.set("debug-view", Value::Bool(false))?;
    let (restored, hidden, disabled) = draw()?;
    assert!(
        restored == plain,
        "hiding guides restores the original viewport"
    );
    assert_eq!((hidden, disabled), ([0, 0], enabled));

    app.set_debug_view(true);
    app.set_probe_box_x(0.8);
    dynamic.set("debug-view", Value::Bool(true))?;
    dynamic.set("probe-box-x", Value::Float(0.8))?;
    let (shifted, shifted_colors, shifted_work) = draw()?;
    assert!(shifted != with_guides && shifted_colors[0] > 50);
    assert_eq!(
        shifted_colors[1], colors[1],
        "box offset keeps the capture marker in place"
    );
    assert_eq!(shifted_work[0], enabled[0]);

    app.set_probe_x(0.0);
    dynamic.set("probe-x", Value::Float(0.0))?;
    let (_, occluded, first_depth) = draw()?;
    assert!(occluded[0] > 50);
    assert_eq!(occluded[1], 0, "the sphere obscures its probe center");
    app.set_antialias(true);
    dynamic.set("antialias", Value::Bool(true))?;
    let (_, multisampled, aa) = draw()?;
    assert!(multisampled[0] > 50);
    assert_eq!(multisampled[1], 0);
    assert!(aa[2] > first_depth[2]);
    app.set_guide_resolution_scale(1.5);
    dynamic.set("guide-resolution-scale", Value::Float(1.5))?;
    let (_, supersampled, ssaa) = draw()?;
    assert!(supersampled[0] > 50);
    assert_eq!(supersampled[1], 0);
    assert!(ssaa[3] > aa[3]);
    Ok(())
}

#[test]
fn instance_table_orientation_and_scale_preserve_reflections_and_reject_shear() -> TestResult {
    use xrack_runtime::{InstanceTable3D, Quaternion3D, Vector3D};

    // A packed table stores three affine rows, linear RGBA, and four custom fields.
    let sample = |shear: f32| -> TestResult<_> {
        let floats = [
            -2.0, shear, 0.0, 1.0, 0.0, 3.0, 0.0, 2.0, 0.0, 0.0, 4.0, 3.0, 1.0, 1.0, 1.0, 1.0, 0.0,
            0.0, 0.0, 0.0,
        ];
        let bytes: Vec<_> = floats.into_iter().flat_map(f32::to_le_bytes).collect();
        Ok(InstanceTable3D::from_packed(&bytes)
            .ok_or("invalid packed table")?
            .instance(0))
    };
    let mirrored = sample(0.0)?;
    assert!(mirrored.decomposable());
    assert_eq!(mirrored.orientation(), Quaternion3D::IDENTITY);
    assert_eq!(mirrored.scale(), Vector3D::new(-2.0, 3.0, 4.0));

    let sheared = sample(0.5)?;
    assert!(sheared.valid);
    assert!(!sheared.decomposable());
    assert_eq!(sheared.axis_y, Vector3D::new(0.5, 3.0, 0.0));
    assert_eq!(sheared.orientation(), Quaternion3D::IDENTITY);
    assert_eq!(sheared.scale(), Vector3D::default());
    Ok(())
}
