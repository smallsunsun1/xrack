use crate::*;

#[test]
fn independent_skybox_uses_hardware_cube_mips_without_changing_surface_lighting() -> TestResult {
    use skybox_ui::SkyboxDemo;

    const SOURCE: &str = "examples/puzzle3d/skybox.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let dynamic = program.create("SkyboxDemo")?;
    let generated = SkyboxDemo::new();
    let weak = generated.as_weak();
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let create_renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut preview_gpu) = (create_renderer()?, create_renderer()?);
    #[derive(Clone, Copy)]
    struct View {
        cube: bool,
        texture_mode: i64,
        capture: bool,
        capture_skybox_mode: i64,
        skybox_only: bool,
        local_probe: bool,
        capture_sky: bool,
        painted: bool,
        lighting: bool,
        visible: bool,
        yaw: f64,
        pitch: f64,
        roll: f64,
        gain: f64,
        blur: f64,
    }
    let base = View {
        cube: true,
        texture_mode: 0,
        capture: false,
        capture_skybox_mode: 0,
        skybox_only: false,
        local_probe: false,
        capture_sky: false,
        painted: false,
        lighting: true,
        visible: true,
        yaw: 0.0,
        pitch: 0.0,
        roll: 0.0,
        gain: 1.0,
        blur: 0.0,
    };
    let mut draw = |state: View| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing skybox instance")?;
        app.set_cube(state.cube);
        app.set_texture_mode(state.texture_mode);
        app.set_capture(state.capture);
        app.set_capture_skybox_mode(state.capture_skybox_mode);
        app.set_skybox_only(state.skybox_only);
        app.set_local_probe(state.local_probe);
        app.set_capture_sky(state.capture_sky);
        app.set_painted(state.painted);
        app.set_lighting(state.lighting);
        app.set_show_sky(state.visible);
        app.set_turn(state.yaw);
        app.set_tilt(state.pitch);
        app.set_roll(state.roll);
        app.set_gain(state.gain);
        app.set_blur(state.blur);
        for (property, value) in [
            ("cube", Value::Bool(state.cube)),
            ("texture-mode", Value::Int(state.texture_mode)),
            ("capture", Value::Bool(state.capture)),
            ("capture-skybox-mode", Value::Int(state.capture_skybox_mode)),
            ("skybox-only", Value::Bool(state.skybox_only)),
            ("local-probe", Value::Bool(state.local_probe)),
            ("capture-sky", Value::Bool(state.capture_sky)),
            ("painted", Value::Bool(state.painted)),
            ("lighting", Value::Bool(state.lighting)),
            ("show-sky", Value::Bool(state.visible)),
            ("turn", Value::Float(state.yaw)),
            ("tilt", Value::Float(state.pitch)),
            ("roll", Value::Float(state.roll)),
            ("gain", Value::Float(state.gain)),
            ("blur", Value::Float(state.blur)),
        ] {
            dynamic.set(property, value)?;
        }
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(png.as_slice() == interpreted.render(&mut preview_gpu)?);
        let work = |gpu: &Renderer| {
            [
                gpu.scene_environment_uploads(),
                gpu.scene_draw_stats().procedural_sky_generations,
                gpu.scene_mesh_uploads(),
            ]
        };
        assert_eq!(work(&gpu), work(&preview_gpu));
        let raster = xrack_assets::decode_png(&png)?;
        assert_eq!(raster.size, [420, 256]);
        Ok((
            raster.rgba.as_chunks::<4>().0[..420 * 202].to_vec(),
            work(&gpu),
            gpu.scene_draw_stats(),
        ))
    };
    let sky = |frame: &[[u8; 4]]| {
        (12..73)
            .flat_map(|y| frame[y * 420 + 137..y * 420 + 283].iter().copied())
            .collect::<Vec<_>>()
    };
    let surfaces = |frame: &[[u8; 4]]| {
        (100..123)
            .flat_map(|y| {
                frame[y * 420 + 154..y * 420 + 172]
                    .iter()
                    .chain(&frame[y * 420 + 250..y * 420 + 268])
                    .copied()
            })
            .collect::<Vec<_>>()
    };
    let (initial, counts, _) = draw(base)?;
    let meshes = counts[2];
    assert_eq!(counts, [2, 0, meshes]);
    let center = 46 * 420 + 210;
    assert!(initial[center][2] > initial[center][1]);
    let (turned, work, _) = draw(View { yaw: 90.0, ..base })?;
    assert_eq!(work, counts);
    assert!(turned[center][1] > turned[center][2]);
    assert_eq!(surfaces(&turned), surfaces(&initial));
    let (dimmed, work, _) = draw(View { gain: 0.4, ..base })?;
    assert_eq!(work, counts);
    assert!(dimmed[center][2] < initial[center][2]);
    for edited in [
        View {
            pitch: 51.0,
            ..base
        },
        View { roll: 65.0, ..base },
        View { blur: 0.8, ..base },
        View {
            visible: false,
            ..base
        },
        View {
            cube: false,
            ..base
        },
    ] {
        let (image, work, _) = draw(edited)?;
        assert_eq!(work, counts);
        assert_ne!(sky(&image), sky(&initial));
        assert_eq!(surfaces(&image), surfaces(&initial));
    }

    let (painted, work, _) = draw(View {
        painted: true,
        ..base
    })?;
    assert_eq!(work, counts, "a sharp analytic background needs no cubemap");
    assert_ne!(sky(&painted), sky(&initial));
    assert_eq!(surfaces(&painted), surfaces(&initial));
    let (blurred, work, _) = draw(View {
        painted: true,
        blur: 0.65,
        ..base
    })?;
    assert_eq!(work, [2, 1, meshes]);
    assert_ne!(sky(&blurred), sky(&painted));
    assert_eq!(surfaces(&blurred), surfaces(&initial));
    let (_, work, _) = draw(View {
        painted: true,
        blur: 0.3,
        ..base
    })?;
    assert_eq!(work, [2, 1, meshes]);
    let (unlit, work, _) = draw(View {
        lighting: false,
        ..base
    })?;
    assert_eq!(work, [2, 1, meshes]);
    assert_eq!(sky(&unlit), sky(&initial));
    assert_ne!(surfaces(&unlit), surfaces(&initial));

    let authored = View {
        texture_mode: 1,
        painted: true,
        ..base
    };
    let (direct, work, stats) = draw(authored)?;
    let texture_work = |stats: xrack_renderer_wgpu::SceneDrawStats| {
        [
            stats.scene_image_uploads,
            stats.material_mip_levels_uploaded,
        ]
    };
    let sharp = |[r, g, b, _]: [u8; 4]| r.min(b) > g.saturating_add(75);
    let gold = |[r, g, b, _]: [u8; 4]| r > g && g > b.saturating_add(44);
    assert!(sharp(direct[center]), "{:?}", direct[center]);
    assert_eq!(work, [2, 1, meshes]);
    assert_eq!(texture_work(stats), [1, 1]);
    assert_eq!(surfaces(&direct), surfaces(&initial));

    let (blurred, work, stats) = draw(View {
        blur: 1.0,
        ..authored
    })?;
    assert!(gold(blurred[center]), "{:?}", blurred[center]);
    assert_eq!(work, [2, 1, meshes]);
    assert_eq!(texture_work(stats), [1, 1]);
    assert_eq!(surfaces(&blurred), surfaces(&initial));

    let (rotated, _, stats) = draw(View {
        yaw: 90.0,
        ..authored
    })?;
    assert_ne!(rotated[center], direct[center]);
    assert_eq!(texture_work(stats), [1, 1]);
    assert_eq!(surfaces(&rotated), surfaces(&initial));
    let (invalid, _, stats) = draw(View {
        texture_mode: 2,
        ..authored
    })?;
    assert_eq!(invalid, painted, "2D keys fall back to the next sky source");
    assert_eq!(texture_work(stats), [1, 1]);
    let (named, _, stats) = draw(View {
        capture: true,
        ..authored
    })?;
    assert!(sharp(named[center]), "{:?}", named[center]);
    assert_eq!(texture_work(stats), [1, 1]);

    let sky_only = View {
        capture: true,
        visible: false,
        capture_skybox_mode: 1,
        skybox_only: true,
        ..authored
    };
    let (sky_pass, _, stats) = draw(sky_only)?;
    assert!(sharp(sky_pass[center]), "{:?}", sky_pass[center]);
    assert_eq!(texture_work(stats), [1, 1]);
    let (no_sky, _, _) = draw(View {
        capture_skybox_mode: 2,
        ..sky_only
    })?;
    assert!(!sharp(no_sky[center]));
    assert_ne!(sky(&no_sky), sky(&sky_pass));

    let live = View {
        local_probe: true,
        capture_sky: true,
        ..authored
    };
    let (reflected, _, with_sky) = draw(live)?;
    assert_eq!(with_sky.reflection_last_face_size, 32);
    assert_eq!(with_sky.reflection_capture_faces, 6);
    assert_eq!(texture_work(with_sky), [1, 1]);
    let (plain, _, without_sky) = draw(View {
        capture_sky: false,
        ..live
    })?;
    assert_eq!(without_sky.reflection_last_face_size, 1);
    assert_eq!(without_sky.reflection_capture_faces, 12);
    assert_ne!(surfaces(&reflected), surfaces(&plain));
    assert_eq!(reflected[center], plain[center]);
    assert_eq!(texture_work(without_sky), [1, 1]);
    Ok(())
}

#[test]
fn sky_texture_inputs_share_uploads_and_invalidate_radiance() -> TestResult {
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
        Renderer::with_device(device)?,
    );
    let mut draw = || -> TestResult<_> {
        let png = aot.render(&mut gpu)?;
        assert!(
            png == interpreted.render(&mut preview_gpu)?,
            "sky texture backend mismatch"
        );
        let frame = xrack_assets::decode_png(png)?;
        let work = |renderer: &Renderer| {
            let stats = renderer.scene_draw_stats();
            [
                stats.scene_image_uploads,
                stats.procedural_sky_generations,
                stats.screen_sky_dispatches,
                stats.sky_shader_pipeline_builds,
            ]
        };
        assert_eq!(work(&gpu), work(&preview_gpu));
        let pixels = frame.rgba.as_chunks::<4>().0;
        Ok(([12, 153, 327].map(|x| pixels[480 * 116 + x]), work(&gpu)))
    };
    app.set_flat(true);
    dynamic.set("flat", Value::Bool(true))?;
    app.set_sky_mode(1);
    dynamic.set("sky-mode", Value::Int(1))?;
    app.set_texture_set(1);
    dynamic.set("texture-set", Value::Int(1))?;
    let (planar, first) = draw()?;
    assert_eq!(
        first,
        [1, 1, 1, 2],
        "one uploaded image supplies both shader paths"
    );

    app.set_alternate_map(true);
    dynamic.set("alternate-map", Value::Bool(true))?;
    let (replacement, work) = draw()?;
    assert_ne!(planar[0], replacement[0]);
    assert_ne!(planar[1..], replacement[1..]);
    assert_eq!(
        work,
        [2, 2, 2, 2],
        "radiance changes without a pipeline rebuild"
    );
    app.set_sky_mode(2);
    dynamic.set("sky-mode", Value::Int(2))?;
    let (half, resized) = draw()?;
    assert_eq!(half, replacement);
    assert_eq!(resized, [2, 2, 3, 2]);

    app.set_texture_set(2);
    dynamic.set("texture-set", Value::Int(2))?;
    let (cube, work) = draw()?;
    assert_ne!(cube[0], half[0]);
    assert_eq!(work, [3, 3, 4, 4]);
    app.set_texture_set(3);
    dynamic.set("texture-set", Value::Int(3))?;
    let (volume, work) = draw()?;
    assert_ne!(volume[0], cube[0]);
    assert_eq!(work, [4, 4, 5, 6]);
    app.set_texture_set(4);
    dynamic.set("texture-set", Value::Int(4))?;
    let (combined, work) = draw()?;
    assert_ne!(combined[0], volume[0]);
    assert_eq!(
        work,
        [4, 5, 6, 8],
        "the mixed layout reuses all three uploads"
    );
    app.set_light_sky(false);
    dynamic.set("light-sky", Value::Bool(false))?;
    let (backdrop, unchanged) = draw()?;
    assert_eq!(backdrop[0], combined[0]);
    assert_ne!(backdrop[1..], combined[1..]);
    assert_eq!(unchanged, work);
    Ok(())
}

#[test]
fn scene_texture_resolution_is_independent_of_projection_and_device_scale() -> TestResult {
    use texture_size_ui::TextureSizeDemo;
    use xrack_runtime::{Length, Point2D, scene3d::ProjectedPoint3D};

    const NAME: &str = "examples/puzzle3d/texture_size.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("TextureSizeDemo")?;
    let app = TextureSizeDemo::new();
    assert_eq!([app.get_actual_width(), app.get_actual_height()], [0, 0]);
    assert_eq!(dynamic.get("actual-width")?, Value::Int(0));
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    #[derive(Clone, Copy, Debug)]
    struct Settings {
        extent: [i64; 2],
        width: f64,
        quality: f64,
        dpi: f32,
        ssaa: f64,
        msaa: bool,
        square: bool,
        effects: bool,
        in_bar: bool,
    }
    struct Frame {
        image: xrack_assets::Raster,
        marker: ProjectedPoint3D,
        extent: [u32; 2],
        raster: [u32; 2],
        pixels: u64,
        passes: [u64; 6],
        uploads: [u64; 2],
    }
    let mut render = |options: Settings| -> TestResult<Frame> {
        let mut app = weak.upgrade().ok_or("missing texture-size demo")?;
        let cursor = Point2D::new(
            Length(if options.in_bar {
                20.0
            } else {
                options.width * 0.5
            }),
            Length(120.0),
        );
        app.set_pixels_wide(options.extent[0]);
        app.set_pixels_high(options.extent[1]);
        app.set_view_width(options.width);
        app.set_quality(options.quality);
        app.set_ssaa(options.ssaa);
        app.set_msaa(options.msaa);
        app.set_square_camera(options.square);
        app.set_effects(options.effects);
        app.set_cursor(cursor);
        for (name, value) in [
            ("pixels-wide", Value::Int(options.extent[0])),
            ("pixels-high", Value::Int(options.extent[1])),
            ("view-width", Value::Float(options.width)),
            ("quality", Value::Float(options.quality)),
            ("ssaa", Value::Float(options.ssaa)),
            ("msaa", Value::Bool(options.msaa)),
            ("square-camera", Value::Bool(options.square)),
            ("effects", Value::Bool(options.effects)),
            ("cursor", Value::Point2D(cursor)),
        ] {
            dynamic.set(name, value)?;
        }
        let marker = app.get_marker();
        assert!(marker.inside, "{options:?}");
        assert_eq!(
            marker.point,
            Point2D::new(Length(options.width * 0.5), Length(120.0))
        );
        assert_eq!(dynamic.get("marker")?, Value::ProjectedPoint3D(marker));
        assert_eq!(app.get_picked(), if options.in_bar { "" } else { "token" });
        assert_eq!(dynamic.get("picked")?, Value::String(app.get_picked()));
        let before = renderer.scene_draw_stats();
        let png = aot.render_scaled(&mut renderer, options.dpi)?.to_vec();
        let after = renderer.scene_draw_stats();
        assert!(
            png.as_slice() == interpreted.render_scaled(&mut renderer, options.dpi)?,
            "{options:?}"
        );
        let [width, height] = after.last_texture_size.map(i64::from);
        assert_eq!(
            [app.get_actual_width(), app.get_actual_height()],
            [width, height]
        );
        assert_eq!(dynamic.get("actual-width")?, Value::Int(width));
        assert_eq!(dynamic.get("actual-height")?, Value::Int(height));
        let (view, layout) = inspect(&aot)?;
        assert_eq!(layout.bounds.width, options.width as f32);
        assert_eq!(layout.bounds.height, 240.0);
        assert_eq!(view.boolean("multisampling", false), options.msaa);
        assert_eq!(
            renderer.scene_draw_stats().last_texture_size,
            after.last_texture_size
        );
        Ok(Frame {
            image: xrack_assets::decode_png(&png)?,
            marker,
            extent: after.last_texture_size,
            raster: after.last_raster_size,
            pixels: after.raster_pixels - before.raster_pixels,
            passes: [
                after.multisample_resolves - before.multisample_resolves,
                after.supersample_resolves - before.supersample_resolves,
                after.hdr_resolves - before.hdr_resolves,
                after.bloom_stages() - before.bloom_stages(),
                after.depth_of_field_passes - before.depth_of_field_passes,
                after.occlusion_evaluations - before.occlusion_evaluations,
            ],
            uploads: [
                renderer.scene_mesh_uploads(),
                renderer.scene_instance_uploads(),
            ],
        })
    };
    let base = Settings {
        extent: [0; 2],
        width: 480.0,
        quality: 1.0,
        dpi: 1.0,
        ssaa: 1.0,
        msaa: false,
        square: false,
        effects: false,
        in_bar: false,
    };
    let auto = render(base)?;
    assert_eq!(auto.image.size, [480, 302]);
    assert_eq!(auto.extent, [480, 240]);
    assert_eq!(auto.raster, auto.extent);
    assert_eq!(auto.pixels, 115_200);
    let half = render(Settings {
        quality: 0.5,
        ..base
    })?;
    assert_eq!(half.extent, [240, 120]);
    assert_eq!(half.pixels * 4, auto.pixels);
    assert_eq!(half.passes, [0; 6]);
    assert_eq!(half.marker, auto.marker);
    assert!(half.image.rgba != auto.image.rgba);

    let fixed = Settings {
        extent: [192, 96],
        ..base
    };
    let native = render(fixed)?;
    let retina = render(Settings { dpi: 2.0, ..fixed })?;
    assert_eq!(retina.image.size, [960, 604]);
    assert_eq!(
        (retina.extent, retina.raster, retina.pixels),
        ([192, 96], [192, 96], 18_432)
    );
    assert_eq!(native.extent, retina.extent);
    assert_eq!(native.marker, retina.marker);
    assert_eq!(native.passes, [0; 6]);
    let resized = render(Settings {
        dpi: 2.0,
        width: 376.0,
        ..fixed
    })?;
    assert_eq!(resized.extent, retina.extent);
    assert_eq!(resized.marker.point.x, Length(188.0));
    let mixed = render(Settings {
        extent: [192, 0],
        dpi: 2.0,
        quality: 0.5,
        ..base
    })?;
    assert_eq!(mixed.extent, [192, 240]);
    let mixed_height = render(Settings {
        extent: [0, 96],
        quality: 0.5,
        ..base
    })?;
    assert_eq!(mixed_height.extent, [240, 96]);
    assert_eq!(mixed.marker, auto.marker);

    let msaa = render(Settings {
        msaa: true,
        ..fixed
    })?;
    assert_eq!(msaa.passes, [1, 0, 0, 0, 0, 0]);
    assert_eq!(msaa.extent, native.extent);
    let ssaa = render(Settings {
        ssaa: 2.0,
        msaa: true,
        ..fixed
    })?;
    assert_eq!((ssaa.extent, ssaa.raster), ([192, 96], [384, 192]));
    assert_eq!(ssaa.passes, [0, 1, 0, 0, 0, 0]);

    let effects = render(Settings {
        extent: [192, 144],
        effects: true,
        ..base
    })?;
    assert_eq!(effects.extent, [192, 144]);
    assert_eq!(effects.passes[..3], [0, 0, 1]);
    assert!(effects.passes[3] > 0);
    assert_eq!(effects.passes[4..], [3, 1]);
    let square = render(Settings {
        square: true,
        in_bar: true,
        ..base
    })?;
    assert_eq!(square.extent, [240, 240]);
    let square_fixed = render(Settings {
        square: true,
        in_bar: true,
        ..fixed
    })?;
    assert_eq!(square_fixed.extent, [192, 96]);
    assert_eq!(square_fixed.marker, square.marker);
    let bar_pixel = 4 * (120 * 480 + 20);
    assert_eq!(
        square_fixed.image.rgba[bar_pixel..bar_pixel + 4],
        [0x26, 0x34, 0x49, 0xff]
    );
    let limited = render(Settings {
        extent: [i64::MAX, i64::MAX],
        ..base
    })?;
    assert!(limited.pixels <= auto.pixels + 4_194_304);
    assert_eq!(limited.extent[0], limited.extent[1]);
    assert_eq!(limited.uploads, auto.uploads);

    let mut app = weak.upgrade().ok_or("missing texture-size demo")?;
    app.set_view_visible(false);
    dynamic.set("view-visible", Value::Bool(false))?;
    aot.render(&mut renderer)?;
    interpreted.render(&mut renderer)?;
    assert_eq!([app.get_actual_width(), app.get_actual_height()], [0; 2]);
    assert_eq!(dynamic.get("actual-width")?, Value::Int(0));
    assert_eq!(dynamic.get("actual-height")?, Value::Int(0));

    app.set_view_visible(true);
    app.set_pixels_wide(0);
    app.set_pixels_high(0);
    dynamic.set("view-visible", Value::Bool(true))?;
    dynamic.set("pixels-wide", Value::Int(0))?;
    dynamic.set("pixels-high", Value::Int(0))?;
    aot.render(&mut renderer)?;
    interpreted.render(&mut renderer)?;
    assert_eq!(
        [app.get_actual_width(), app.get_actual_height()],
        [480, 240]
    );
    app.set_inline_view(true);
    dynamic.set("inline-view", Value::Bool(true))?;
    let before = renderer.scene_draw_stats().viewport_inline_renders;
    aot.render(&mut renderer)?;
    interpreted.render(&mut renderer)?;
    assert_eq!(
        renderer.scene_draw_stats().viewport_inline_renders,
        before + 2
    );
    assert_eq!([app.get_actual_width(), app.get_actual_height()], [0; 2]);
    assert_eq!(dynamic.get("actual-width")?, Value::Int(0));
    assert_eq!(dynamic.get("actual-height")?, Value::Int(0));
    Ok(())
}

#[test]
fn ktx_cubemaps_preserve_faces_and_light_both_backends() -> TestResult {
    use cube_environment_ui::CubeEnvironmentDemo;

    const NAME: &str = "examples/puzzle3d/cube_environment.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("CubeEnvironmentDemo")?;
    let mut app = CubeEnvironmentDemo::new();
    app.set_show_model(false);
    dynamic.set("show-model", Value::Bool(false))?;
    let weak = app.as_weak();
    let mut generated = PreviewScene::new(Box::new(app));
    let mut live = PreviewScene::new(Box::new(dynamic.clone()));
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let center = (112 * 448 + 224) * 4;
    let mut frame = || -> TestResult<_> {
        let png = generated.render(&mut gpu)?.to_vec();
        assert_eq!(png.as_slice(), live.render(&mut gpu)?);
        let image = xrack_assets::decode_png(&png)?;
        let viewport = image.rgba[..image.size[0] as usize * 224 * 4].to_vec();
        let rgb: [u8; 3] = viewport[center..center + 3].try_into()?;
        Ok((viewport, rgb, gpu.scene_environment_uploads()))
    };
    let mut app = weak.upgrade().ok_or("missing cube environment demo")?;
    let first = frame()?;
    app.set_version_two(true);
    dynamic.set("version-two", Value::Bool(true))?;
    let second = frame()?;
    assert!(
        first.0 == second.0,
        "KTX up-oriented faces and KTX2 down-oriented faces match"
    );

    for (yaw, pitch, bright) in [
        (0.0, 0.0, [true, false, true]),
        (90.0, 0.0, [true, false, false]),
        (180.0, 0.0, [false, true, true]),
        (270.0, 0.0, [false, true, false]),
        (0.0, 90.0, [true, true, false]),
        (0.0, -90.0, [false, false, true]),
    ] {
        app.set_angle(yaw);
        app.set_tilt(pitch);
        dynamic.set("angle", Value::Float(yaw))?;
        dynamic.set("tilt", Value::Float(pitch))?;
        let sky = frame()?;
        for (channel, bright) in sky.1.into_iter().zip(bright) {
            assert!(
                if bright { channel > 120 } else { channel < 85 },
                "{yaw} {pitch}: {:?}",
                sky.1
            );
        }
        assert_eq!(
            sky.2, second.2,
            "skybox orientation reuses the cube texture"
        );
    }

    app.set_tilt(0.0);
    app.set_show_model(true);
    dynamic.set("tilt", Value::Float(0.0))?;
    dynamic.set("show-model", Value::Bool(true))?;
    let lit = frame()?;
    app.set_light_from_cube(false);
    dynamic.set("light-from-cube", Value::Bool(false))?;
    let dark = frame()?;
    assert!(lit.1[1] > dark.1[1] + 40);
    app.set_local_probe(true);
    dynamic.set("local-probe", Value::Bool(true))?;
    let reflected = frame()?;
    assert!(reflected.1[1] > dark.1[1] + 40);
    assert_ne!(lit.1, reflected.1);
    assert_eq!(
        reflected.2, second.2,
        "the skybox and local probe share the prepared cube"
    );
    Ok(())
}

#[test]
fn separate_cubemap_faces_are_tracked_and_rebased_in_source_and_exported_mlir() -> TestResult {
    use std::path::{Path, PathBuf};
    use xrack_compiler::{compile_with_inputs, export_mlir_to, parse_document};

    const NAME: &str = "examples/puzzle3d/reflection_cubemap.xr";
    let source = std::fs::read_to_string(NAME)?;
    let root = Path::new(NAME)
        .parent()
        .ok_or("missing cubemap fixture directory")?;
    let mut assets: Vec<_> = [
        "channel-swatch.png",
        "shader-cube.ktx2",
        "direction-cube.ktx",
    ]
    .into_iter()
    .map(|file| root.join("models").join(file))
    .collect();
    assets.extend(
        ["posx", "negx", "posy", "negy", "posz", "negz"].map(|face| {
            root.join("models/cubemap_faces")
                .join(format!("sky_{face}.png"))
        }),
    );
    assets.push(root.join("models/cubemap_faces/sky_posz.hdr"));

    let (_, inputs) = compile_with_inputs(&source, NAME, None, Some(&assets))?;
    for asset in &assets {
        assert!(inputs.contains(&asset.canonicalize()?), "{asset:?}");
    }
    let import = r#"import { ReflectionCubemapDemo } from "../examples/puzzle3d/reflection_cubemap.xr";
        export component App inherits ReflectionCubemapDemo {}"#;
    let (_, inputs) = compile_with_inputs(import, "tests/cubemap-import.xr", None, Some(&assets))?;
    for asset in &assets {
        assert!(inputs.contains(&asset.canonicalize()?), "{asset:?}");
    }

    let output = PathBuf::from("tests/virtual-cubemap.mlir");
    let document = parse_document(&source, NAME, None)?;
    let text = export_mlir_to(&document, NAME, Some(&assets), &output)?;
    assert!(text.contains("xr.texture_mip_url"));
    let module = xrack_compiler::mlir::process(&text)?;
    let program = xrack_interpreter::Program::from_module_with_file_resources(
        &module,
        "tests/virtual-cubemap.mlir",
        None,
    )?
    .0;
    assert!(program.create("ReflectionCubemapDemo").is_ok());

    let error = compile_with_inputs(&source, NAME, None, Some(&assets[..assets.len() - 1]))
        .err()
        .ok_or("expected undeclared cubemap face to fail")?
        .to_string();
    assert!(
        error.contains("sky_posz.hdr") && error.contains("not declared"),
        "{error}"
    );
    let invalid = source.replace("cubemap_faces/sky_negy.png", "exit.png");
    assets.push(root.join("models/exit.png"));
    let error = compile_with_inputs(&invalid, NAME, None, Some(&assets))
        .err()
        .ok_or("expected mismatched cubemap face to fail")?
        .to_string();
    assert!(
        error.contains("cubemap face")
            && error.contains("exit.png")
            && error.contains("expected 8x8, got 2x2"),
        "{error}"
    );
    let invalid = source.replace(
        r#"@texture-url("models/channel-swatch.png")"#,
        r#"@texture-url("models/channel-swatch.png", generate-mipmaps)"#,
    );
    let error = compile_with_inputs(&invalid, NAME, None, Some(&assets))
        .err()
        .ok_or("expected 2D texture to reject cubemap mip option")?
        .to_string();
    assert!(
        error.contains("generate-mipmaps requires a cubemap"),
        "{error}"
    );
    Ok(())
}

#[test]
fn volume_texture_interpolates_xyz_and_reuses_uploads() -> TestResult {
    use volume_texture_ui::VolumeTextureDemo;

    const NAME: &str = "examples/puzzle3d/volume_texture.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("VolumeTextureDemo")?;
    let app = VolumeTextureDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut aot_gpu, mut live_gpu) = (renderer()?, renderer()?);
    if aot_gpu.device.limits().max_texture_dimension_3d < 2 {
        return Ok(());
    }
    let mut frame = || -> TestResult<_> {
        let png = aot.render(&mut aot_gpu)?;
        assert_eq!(png, interpreted.render(&mut live_gpu)?);
        let stats = aot_gpu.scene_draw_stats();
        assert_eq!(
            stats.scene_image_uploads,
            live_gpu.scene_draw_stats().scene_image_uploads
        );
        let image = xrack_assets::decode_png(png)?;
        let sample = |x: usize| -> TestResult<[u8; 3]> {
            let offset = (100 * 448 + x) * 4;
            Ok(image.rgba[offset..offset + 3].try_into()?)
        };
        let material = sample(112)?;
        let post = sample(336)?;
        assert!(
            material
                .into_iter()
                .zip(post)
                .all(|(a, b)| a.abs_diff(b) <= 2),
            "material {material:?}, effect {post:?}"
        );
        let work = [
            stats.scene_image_uploads,
            stats.mesh_vertex_bytes_uploaded,
            stats.custom_material_pipeline_builds,
            stats.custom_effect_pipelines,
            stats.material_mip_levels_uploaded,
        ];
        Ok((post, work, sample(16)?))
    };
    let mut app = weak.upgrade().ok_or("missing volume demo")?;
    assert_eq!(app.get_current().depth(), 2);
    let initial = frame()?;
    assert_eq!(
        (initial.0, initial.1[0]),
        ([255, 0, 0], 2),
        "the volume and the 2D fallback each upload once across both stages"
    );
    let coordinates = |app: &mut VolumeTextureDemo, [u, v, w]: [f64; 3]| -> TestResult {
        app.set_u(u);
        app.set_v(v);
        app.set_w(w);
        dynamic.set("u", Value::Float(u))?;
        dynamic.set("v", Value::Float(v))?;
        dynamic.set("w", Value::Float(w))?;
        Ok(())
    };
    for (position, color) in [
        ([0.25, 0.75, 0.25], [0, 255, 0]),
        ([0.25, 0.25, 0.75], [0, 0, 255]),
        ([0.75, 0.75, 0.75], [255, 255, 255]),
    ] {
        coordinates(&mut app, position)?;
        let (observed, work, _) = frame()?;
        assert_eq!((observed, work), (color, initial.1));
    }
    coordinates(&mut app, [0.5; 3])?;
    let midpoint = frame()?;
    assert!(
        midpoint
            .0
            .into_iter()
            .all(|value| (187..=189).contains(&value)),
        "{midpoint:?}"
    );
    assert_eq!(midpoint.1, initial.1);

    coordinates(&mut app, [0.75, 0.25, 0.25])?;
    let before = app.get_current();
    app.invoke_set_byte(4, 128);
    dynamic.invoke("set-byte", &[Value::Int(4), Value::Int(128)])?;
    let mut edited_work = initial.1;
    edited_work[0] += 1;
    let (edited, work, _) = frame()?;
    assert_eq!((edited, work), ([128, 0, 0], edited_work));
    assert_eq!(
        before.image().ok_or("missing original volume")?.rgba()[4],
        255
    );
    app.set_enabled(false);
    dynamic.set("enabled", Value::Bool(false))?;
    let fallback = frame()?;
    assert_ne!(fallback.0, [128, 0, 0]);
    assert_eq!(fallback.1[0], 3);

    app.set_enabled(true);
    app.set_preset(true);
    dynamic.set("enabled", Value::Bool(true))?;
    dynamic.set("preset", Value::Bool(true))?;
    assert_eq!(app.get_current().depth(), 1);
    let (packed, work, _) = frame()?;
    assert_eq!(packed, [23, 147, 251]);
    assert_eq!(work[..2], [4, initial.1[1]]);

    app.set_preset(false);
    app.set_show_sky(true);
    dynamic.set("preset", Value::Bool(false))?;
    dynamic.set("show-sky", Value::Bool(true))?;
    let (_, base, _) = frame()?;
    let wrap = |app: &mut VolumeTextureDemo, mode: &str| -> TestResult {
        app.set_wrap_depth(mode.into());
        dynamic.set("wrap-depth", Value::String(mode.into()))?;
        Ok(())
    };
    for (mode, w, expected) in [
        ("clamp", 1.25, [255, 0, 255]),
        ("repeat", 1.25, [128, 0, 0]),
        ("mirror", 1.75, [128, 0, 0]),
        ("repeat", 1.0, [205, 0, 188]),
    ] {
        wrap(&mut app, mode)?;
        coordinates(&mut app, [0.75, 0.25, w])?;
        let (effect, work, sky) = frame()?;
        assert!(
            effect
                .into_iter()
                .zip(expected)
                .all(|(a, b)| a.abs_diff(b) <= 2),
            "{mode} {w}: {effect:?} vs {expected:?}"
        );
        assert!(
            sky.into_iter().zip(effect).all(|(a, b)| a.abs_diff(b) <= 2),
            "sky {sky:?} vs effect {effect:?}"
        );
        assert_eq!(work, base, "changing wrap only updates sampler state");
    }
    coordinates(&mut app, [0.75, 0.25, 0.63])?;
    app.set_filter("nearest".into());
    dynamic.set("filter", Value::String("nearest".into()))?;
    let (nearest, work, _) = frame()?;
    assert_eq!(nearest, [255, 0, 255]);
    assert_eq!(work, base);
    app.set_filter("linear".into());
    dynamic.set("filter", Value::String("linear".into()))?;

    let set_lod = |app: &mut VolumeTextureDemo, lod: f64, filter: &str| -> TestResult {
        app.set_lod(lod);
        app.set_mip_filter(filter.into());
        dynamic.set("lod", Value::Float(lod))?;
        dynamic.set("mip-filter", Value::String(filter.into()))?;
        Ok(())
    };
    app.set_min_filter("nearest".into());
    dynamic.set("min-filter", Value::String("nearest".into()))?;
    set_lod(&mut app, 0.0, "none")?;
    let (magnified, work, sky) = frame()?;
    assert!((222..=230).contains(&magnified[2]), "{magnified:?}");
    assert!(
        sky.into_iter()
            .zip(magnified)
            .all(|(a, b)| a.abs_diff(b) <= 2),
        "sky {sky:?} vs effect {magnified:?}"
    );
    assert_eq!(work, base);
    set_lod(&mut app, 0.25, "none")?;
    let (minified, work, sky) = frame()?;
    assert_eq!((minified, sky, work), ([255, 0, 255], [255, 0, 255], base));
    app.set_min_filter(String::new());
    dynamic.set("min-filter", Value::String(String::new()))?;
    coordinates(&mut app, [0.75, 0.25, 0.25])?;
    set_lod(&mut app, 1.0, "none")?;
    let (limited, work, _) = frame()?;
    assert_eq!((limited, work), ([128, 0, 0], base));
    set_lod(&mut app, 1.0, "linear")?;
    let (mip, mip_work, sky) = frame()?;
    let close = |actual: [u8; 3], expected: [u8; 3]| {
        assert!(
            actual
                .into_iter()
                .zip(expected)
                .all(|(a, b)| a.abs_diff(b) <= 2),
            "{actual:?} vs {expected:?}"
        );
    };
    close(mip, [170, 188, 188]);
    close(sky, mip);
    assert_eq!(
        mip_work,
        [base[0] + 1, base[1], base[2], base[3], base[4] + 1]
    );
    set_lod(&mut app, 0.5, "linear")?;
    let (mixed, work, sky) = frame()?;
    assert_ne!(mixed, mip);
    assert_ne!(mixed, limited);
    close(sky, mixed);
    assert_eq!(work, mip_work);
    set_lod(&mut app, 0.75, "nearest")?;
    let (rounded, work, _) = frame()?;
    close(rounded, mip);
    assert_eq!(work, mip_work);

    app.set_color_space("linear".into());
    dynamic.set("color-space", Value::String("linear".into()))?;
    let (data_mip, work, sky) = frame()?;
    close(data_mip, [177, 188, 188]);
    close(sky, data_mip);
    assert_eq!(work[0], mip_work[0] + 1);
    assert_eq!(work[4], mip_work[4] + 1);
    app.set_color_space("srgb".into());
    dynamic.set("color-space", Value::String("srgb".into()))?;
    let (color_mip, final_work, _) = frame()?;
    close(color_mip, mip);
    assert_eq!(
        work, final_work,
        "both color interpretations keep their uploaded mip chains"
    );
    Ok(())
}

#[test]
fn procedural_texture_tracks_pixels_across_render_paths() -> TestResult {
    use procedural_texture_ui::ProceduralTextureDemo;

    const NAME: &str = "examples/puzzle3d/procedural_texture.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ProceduralTextureDemo")?;
    let app = ProceduralTextureDemo::new();
    let weak = app.as_weak();
    let mut generated = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let mut aot_gpu = renderer()?;
    let mut interpreter_gpu = renderer()?;
    aot_gpu.set_viewport_statistics_enabled(true);
    interpreter_gpu.set_viewport_statistics_enabled(true);
    let mut frame = || -> TestResult<_> {
        let png = generated.render(&mut aot_gpu)?;
        assert_eq!(png, interpreted.render(&mut interpreter_gpu)?);
        let stats = aot_gpu.scene_draw_stats();
        let other = interpreter_gpu.scene_draw_stats();
        assert_eq!(stats.scene_image_uploads, other.scene_image_uploads);
        let assets = |renderer: &Renderer| -> TestResult<Vec<_>> {
            let report = renderer
                .viewport_statistics()
                .ok_or("missing resource report")?;
            Ok(report
                .views
                .iter()
                .map(|view| view.assets.clone())
                .collect())
        };
        let binding_reports = assets(&aot_gpu)?;
        assert_eq!(binding_reports, assets(&interpreter_gpu)?);
        let image = xrack_assets::decode_png(png)?;
        let sample = |x: usize, y: usize| -> TestResult<[u8; 3]> {
            let offset = (y * image.size[0] as usize + x) * 4;
            Ok(image.rgba[offset..offset + 3].try_into()?)
        };
        let left = (32..144)
            .flat_map(|y| (22..138).map(move |x| (x, y)))
            .map(|(x, y)| sample(x, y))
            .collect::<Result<Vec<_>, _>>()?;
        Ok((
            left,
            sample(240, 88)?,
            sample(360, 44)?,
            sample(440, 140)?,
            stats.scene_image_uploads,
            stats.mesh_vertex_bytes_uploaded,
            binding_reports,
        ))
    };
    let mut app = weak.upgrade().ok_or("missing procedural texture demo")?;
    let before = app.get_current();
    assert!(before.is_valid());
    assert_eq!(before.width(), 2);
    let initial = frame()?;
    assert_eq!(initial.1, [238, 28, 36]);
    assert_eq!(initial.2, initial.1);
    assert_eq!(initial.3, initial.1);
    assert!(
        initial.0.contains(&initial.1),
        "the mapped material shows the initial color"
    );
    assert_eq!(initial.4, 1, "all three views share one uploaded image");
    for view in &initial.6[..2] {
        assert_eq!(view.textures.len(), 1, "{view:?}");
        assert_eq!(view.textures[0].extent, [2, 2, 1]);
        assert_eq!(view.textures[0].bytes, 16);
        assert_eq!(view.meshes.len(), 1);
    }
    assert!(initial.6[2].textures.is_empty());
    assert!(
        frame()?
            .6
            .iter()
            .all(|view| view.textures.is_empty() && view.meshes.is_empty())
    );
    assert_eq!(frame()?.4, 1, "identical frames reuse the image");
    let set = |app: &mut ProceduralTextureDemo, index: i64, value: i64| -> TestResult {
        app.invoke_set_byte(index, value);
        dynamic.invoke("set-byte", &[Value::Int(index), Value::Int(value)])?;
        Ok(())
    };
    set(&mut app, 0, 28)?;
    set(&mut app, 1, 215)?;
    let edited = frame()?;
    assert_eq!(edited.1, [28, 215, 36]);
    assert_eq!(edited.2, edited.1);
    assert_eq!(
        edited.3, initial.1,
        "writing one texel leaves another unchanged"
    );
    assert!(
        edited.0.contains(&edited.1),
        "the mapped material samples the same revision"
    );
    assert_eq!(edited.4, 2);
    assert_eq!(edited.5, initial.5, "a pixel edit reuses vertex buffers");
    assert_eq!(
        before.image().ok_or("missing original pixels")?.rgba()[0],
        238
    );
    assert_ne!(app.get_current(), before);

    set(&mut app, 3, 0)?;
    let alpha = frame()?;
    assert_eq!(alpha.1, [0, 0, 0]);
    assert_eq!(
        alpha.2,
        [33, 51, 74],
        "a transparent texel preserves the view background"
    );
    assert_eq!(alpha.3, initial.3);
    assert_eq!(alpha.4, 3);
    set(&mut app, 0, 256)?;
    assert!(!app.get_valid());
    assert_eq!(dynamic.get("valid")?, Value::Bool(false));
    assert_eq!(frame()?.4, 3, "invalid pixels do not trigger a GPU upload");

    app.set_preset(true);
    dynamic.set("preset", Value::Bool(true))?;
    let packed = frame()?;
    assert_eq!(packed.1, [27, 89, 246]);
    assert_eq!(packed.2, packed.1);
    assert_eq!(packed.4, 4);
    assert_eq!(app.get_pixel_width(), 1);
    assert_eq!(dynamic.get("pixel-width")?, Value::Int(1));
    Ok(())
}

#[test]
fn named_capture_mips_share_storage_and_filter_across_all_shader_consumers() -> TestResult {
    use capture_mipmaps_ui::CaptureMipmapsDemo;

    const PATH: &str = "examples/puzzle3d/capture_mipmaps.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(PATH)?, PATH, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, PATH, None)?;
    let dynamic = program.create("CaptureMipmapsDemo")?;
    let app = CaptureMipmapsDemo::new();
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
        let pixels = [42, 128, 213].map(|x| {
            let offset = (256 * 64 + x) * 4;
            std::array::from_fn(|channel| image.rgba[offset + channel])
        });
        let counts = |gpu: &Renderer| {
            let stats = gpu.scene_draw_stats();
            [
                stats.scene_capture_passes,
                stats.scene_capture_mip_passes,
                stats.scene_capture_bytes_allocated,
                stats.custom_material_pipeline_builds,
            ]
        };
        let work = counts(&gpu);
        assert_eq!(work, counts(&interpreter_gpu));
        Ok((pixels, work))
    };
    let near = |pixels: [[u8; 4]; 3], expected: [u8; 4]| {
        for pixel in pixels {
            assert!(
                pixel
                    .into_iter()
                    .zip(expected)
                    .all(|(a, b)| a.abs_diff(b) <= 2),
                "{pixel:?} vs {expected:?}"
            );
        }
    };

    let (base, work) = frame()?;
    near(base, [255, 0, 0, 255]);
    assert_eq!(work[..3], [3, 0, 3 * 256 * 128 * 8]);
    let mut app = weak.upgrade().ok_or("missing capture mipmap demo")?;
    app.set_mipmaps(true);
    dynamic.set("mipmaps", true.into())?;
    let (average, derived) = frame()?;
    near(average, [188, 0, 188, 255]);
    let mip_bytes: u64 = (0..=8)
        .map(|level| (256u64 >> level).max(1) * (128u64 >> level).max(1) * 8)
        .sum();
    assert_eq!(derived, [work[0] + 3, 8, work[2] + mip_bytes, work[3]]);
    assert_eq!(frame()?.1, derived);

    app.set_lod(7.5);
    dynamic.set("lod", 7.5.into())?;
    let (blended, selected) = frame()?;
    near(blended, [225, 0, 137, 255]);
    assert_eq!(
        selected,
        [derived[0] + 2, derived[1], derived[2], derived[3]]
    );
    assert_eq!(frame()?.1, selected);

    app.set_green(true);
    dynamic.set("green", true.into())?;
    let (changed, updated) = frame()?;
    near(changed, [225, 137, 0, 255]);
    assert_eq!(
        updated,
        [selected[0] + 3, selected[1] + 8, selected[2], selected[3]]
    );
    assert_eq!(frame()?.1, updated);

    app.set_gradients(true);
    dynamic.set("gradients", true.into())?;
    let (filtered, gradients) = frame()?;
    near(filtered, [188, 188, 0, 255]);
    assert_eq!(
        gradients,
        [updated[0] + 2, updated[1], updated[2], updated[3]]
    );

    app.set_mipmaps(false);
    app.set_frequency(4.0);
    dynamic.set("mipmaps", false.into())?;
    dynamic.set("frequency", 4.0.into())?;
    let (minified, nearest) = frame()?;
    near(minified, [0, 255, 0, 255]);
    assert_eq!(nearest[1], gradients[1]);

    app.set_frequency(0.125);
    dynamic.set("frequency", 0.125.into())?;
    let (magnified, magnification) = frame()?;
    near(magnified, [165, 207, 0, 255]);
    assert_eq!(
        magnification,
        [nearest[0] + 2, nearest[1], nearest[2], nearest[3]]
    );

    app.set_frequency(4.0);
    app.set_nearest_min(false);
    dynamic.set("frequency", 4.0.into())?;
    dynamic.set("nearest-min", false.into())?;
    let (linear, resampled) = frame()?;
    near(linear, [165, 207, 0, 255]);
    assert_eq!(
        resampled,
        [
            magnification[0] + 2,
            magnification[1],
            magnification[2],
            magnification[3]
        ]
    );
    assert_eq!(frame()?.1, resampled);

    app.set_mipmaps(true);
    app.set_green(false);
    app.set_oblique(true);
    for (field, value) in [("mipmaps", true), ("green", false), ("oblique", true)] {
        dynamic.set(field, value.into())?;
    }
    let (coarse, oblique) = frame()?;
    near(coarse, [188, 0, 188, 255]);
    assert_eq!(oblique[1], resampled[1] + 8);

    app.set_max_anisotropy(16);
    dynamic.set("max-anisotropy", 16i64.into())?;
    let (vertical, anisotropic) = frame()?;
    near(vertical, [255, 0, 0, 255]);
    assert_eq!(
        anisotropic,
        [oblique[0] + 2, oblique[1], oblique[2], oblique[3]]
    );

    app.set_horizontal(true);
    dynamic.set("horizontal", true.into())?;
    let (horizontal, rotated) = frame()?;
    near(horizontal, [225, 0, 137, 255]);
    assert_eq!(
        rotated,
        [
            anisotropic[0] + 2,
            anisotropic[1],
            anisotropic[2],
            anisotropic[3]
        ]
    );

    app.set_max_anisotropy(99);
    dynamic.set("max-anisotropy", 99i64.into())?;
    assert_eq!(frame()?, (horizontal, rotated));
    Ok(())
}

#[test]
fn capture_augment_textures_resolve_dependencies_and_refresh_only_consumers() -> TestResult {
    use augment_texture_inputs_ui::AugmentTextureInputsDemo;

    const PATH: &str = "examples/puzzle3d/augment_texture_inputs.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(PATH)?, PATH, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, PATH, None)?;
    let dynamic = program.create("AugmentTextureInputsDemo")?;
    let app = AugmentTextureInputsDemo::new();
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
    let slots = gpu
        .device
        .limits()
        .max_sampled_textures_per_shader_stage
        .saturating_sub(13)
        .min(4);
    let mut frame = || -> TestResult<([u8; 4], [u64; 5])> {
        let png = aot.render(&mut gpu)?;
        assert!(png == interpreted.render(&mut interpreter_gpu)?);
        let image = xrack_assets::decode_png(png)?;
        let offset = (300 * 56 + 150) * 4;
        let pixel = std::array::from_fn(|channel| image.rgba[offset + channel]);
        let counts = |gpu: &Renderer| {
            let stats = gpu.scene_draw_stats();
            [
                stats.scene_capture_passes,
                stats.item_texture_captures,
                stats.scene_image_uploads,
                stats.custom_material_pipeline_builds,
                stats.scene_capture_feedback_edges,
            ]
        };
        let work = counts(&gpu);
        assert_eq!(work, counts(&interpreter_gpu));
        Ok((pixel, work))
    };

    assert_eq!(frame()?, ([68, 68, 68, 255], [1, 0, 0, 0, 0]));
    let mut app = weak.upgrade().ok_or("missing capture texture demo")?;
    app.set_read_data(true);
    dynamic.set("read-data", true.into())?;
    let (active, work) = frame()?;
    assert_eq!(
        active,
        [
            if slots >= 1 { 255 } else { 0 },
            if slots >= 2 { 255 } else { 0 },
            if slots >= 4 { 227 } else { 0 },
            255,
        ]
    );
    assert_eq!(
        work,
        [
            2 + u64::from(slots >= 1) + u64::from(slots >= 4),
            u64::from(slots >= 2),
            u64::from(slots >= 3),
            1,
            0,
        ]
    );
    assert_eq!(frame()?, (active, work));
    if slots < 4 {
        return Ok(());
    }

    app.set_dim_red(true);
    dynamic.set("dim-red", true.into())?;
    let (upstream, changed) = frame()?;
    assert_eq!(upstream, [192, 255, 227, 255]);
    assert_eq!(changed, [work[0] + 2, work[1], work[2], work[3], 0]);

    app.set_dim_green(true);
    dynamic.set("dim-green", true.into())?;
    let (live, refreshed) = frame()?;
    assert_eq!(live, [192, 160, 227, 255]);
    assert_eq!(
        refreshed,
        [changed[0] + 1, changed[1] + 1, changed[2], changed[3], 0]
    );
    assert_eq!(frame()?, (live, refreshed));

    app.set_cycle(true);
    dynamic.set("cycle", true.into())?;
    let (cycle, removed) = frame()?;
    assert_eq!(cycle, [0, 160, 227, 255]);
    assert_eq!(removed[4], 1);
    assert_eq!(frame()?, (cycle, removed));
    Ok(())
}

#[test]
fn ktx1_gpu_blocks_and_ktx2_zstandard_match_in_both_backends() -> TestResult {
    use ktx_compression_ui::KtxCompressionDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const SOURCE: &str = "examples/puzzle3d/ktx_compression.xr";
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
    let dynamic = program.create("KtxCompressionDemo")?;
    let generated = KtxCompressionDemo::new();
    let mut app = generated
        .as_weak()
        .upgrade()
        .ok_or("missing KTX compression demo")?;
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let (mut gpu, mut preview_gpu) = (
        Renderer::with_device(device.clone())?,
        Renderer::with_device(device)?,
    );
    let bc = gpu
        .device
        .features()
        .contains(wgpu::Features::TEXTURE_COMPRESSION_BC);
    let mut render = || -> TestResult<_> {
        let png = aot.render(&mut gpu)?;
        assert!(
            png == interpreted.render(&mut preview_gpu)?,
            "compressed KTX backend mismatch"
        );
        Ok((
            xrack_assets::decode_png(png)?,
            gpu.scene_draw_stats().material_block_bytes_uploaded,
        ))
    };
    let pixel = |image: &xrack_assets::Raster, x: usize, y: usize| -> [u8; 3] {
        let index = (y * image.size[0] as usize + x) * 4;
        [
            image.rgba[index],
            image.rgba[index + 1],
            image.rgba[index + 2],
        ]
    };
    let (base, uploads) = render()?;
    assert_eq!(uploads, if bc { 160 } else { 0 });
    // Nearest sampling makes all four normalized colors exact for both formats.
    let expected = [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 0]];
    for center in [79, 224, 369] {
        let actual = [
            (center - 26, 82),
            (center + 26, 82),
            (center - 26, 132),
            (center + 26, 132),
        ]
        .map(|(x, y)| pixel(&base, x, y));
        assert_eq!(actual, expected);
    }
    app.set_minify(true);
    dynamic.set("minify", Value::Bool(true))?;
    let (tiny, reused) = render()?;
    assert_eq!(reused, uploads);
    assert_eq!(pixel(&tiny, 224, 107), [255, 0, 255]);
    assert_eq!(pixel(&tiny, 369, 107), [255, 0, 255]);

    app.set_rgba(true);
    dynamic.set("rgba", Value::Bool(true))?;
    let (rgba, reused) = render()?;
    assert_eq!(reused, uploads);
    assert_eq!(pixel(&rgba, 369, 107), [255, 0, 255]);
    Ok(())
}

#[test]
fn ktx_2d_orientation_and_authored_mips_match_in_both_backends() -> TestResult {
    use ktx_orientation_ui::KtxOrientationDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const SOURCE: &str = "examples/puzzle3d/ktx_orientation.xr";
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
    let dynamic = program.create("KtxOrientationDemo")?;
    let generated = KtxOrientationDemo::new();
    let mut app = generated
        .as_weak()
        .upgrade()
        .ok_or("missing KTX orientation demo")?;
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let (mut gpu, mut preview_gpu) = (
        Renderer::with_device(device.clone())?,
        Renderer::with_device(device)?,
    );
    let mut render = || -> TestResult<_> {
        let png = aot.render(&mut gpu)?;
        assert!(
            png == interpreted.render(&mut preview_gpu)?,
            "KTX backend mismatch"
        );
        Ok(xrack_assets::decode_png(png)?)
    };
    let pixel = |image: &xrack_assets::Raster, x: usize, y: usize| -> [u8; 3] {
        let index = (y * image.size[0] as usize + x) * 4;
        [
            image.rgba[index],
            image.rgba[index + 1],
            image.rgba[index + 2],
        ]
    };
    for block in [false, true] {
        app.set_minify(false);
        dynamic.set("minify", Value::Bool(false))?;
        app.set_block(block);
        dynamic.set("block", Value::Bool(block))?;
        let normal = render()?;
        for center in [79, 224, 369] {
            let samples = [
                (center - 26, 82),
                (center + 26, 82),
                (center - 26, 132),
                (center + 26, 132),
            ]
            .map(|(x, y)| pixel(&normal, x, y));
            assert_eq!(
                samples,
                [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 0]],
                "block={block}, center={center}",
            );
        }
        app.set_minify(true);
        dynamic.set("minify", Value::Bool(true))?;
        let mip = render()?;
        assert_eq!(pixel(&mip, 224, 107), [255, 0, 255], "KTX 1 authored mip");
        assert_eq!(pixel(&mip, 369, 107), [255, 0, 255], "KTX 2 authored mip");
        assert_ne!(pixel(&mip, 79, 107), [255, 0, 255], "PNG generated mip");
    }

    use xrack_runtime::scene3d::{MeshBlockFormat, MeshImage, TextureColorSpace};
    let original = std::fs::read("examples/puzzle3d/models/basis-card-uastc.ktx2")?;
    let oriented = std::fs::read("examples/puzzle3d/models/oriented-basis.ktx2")?;
    assert!(MeshImage::from_basis_ktx2(&oriented).is_err());
    let original = MeshImage::from_basis_ktx2(&original)?;
    let oriented = MeshImage::from_standalone_basis_ktx2(&oriented)?;
    let stride = original.size()[0] as usize * 4;
    assert!(
        original
            .rgba()
            .chunks_exact(stride)
            .rev()
            .eq(oriented.rgba().chunks_exact(stride))
    );
    let basis = oriented.basis().ok_or("missing Basis texture")?;
    assert!(basis.transcode_blocks(MeshBlockFormat::Bc7).is_none());
    let original_mips = original.prepare_mips(TextureColorSpace::Srgb);
    let mut oriented_mips = oriented.prepare_mips(TextureColorSpace::Srgb);
    let mut original_mips = original_mips;
    for [width, height] in original.mip_extents() {
        let stride = width as usize * 4;
        let length = stride * height as usize;
        let (source, remainder) = original_mips.split_at(length);
        original_mips = remainder;
        let (destination, remainder) = oriented_mips.split_at(length);
        oriented_mips = remainder;
        assert!(
            source
                .chunks_exact(stride)
                .rev()
                .eq(destination.chunks_exact(stride))
        );
    }
    Ok(())
}

#[test]
fn ktx2_material_blocks_keep_the_authored_mips_in_both_backends() -> TestResult {
    use block_textures_ui::BlockTextureDemo;
    use wgpu::Features;
    use xrack_renderer_wgpu::RenderDevice;

    const SOURCE: &str = "examples/puzzle3d/block_textures.xr";
    let source = std::fs::read_to_string(SOURCE)?;
    let prepared = xrack_compiler::prepare_preview(&source, SOURCE, Default::default())?;
    let (program, inputs) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        SOURCE,
        None,
    )?;
    for source in [
        "block-bc3",
        "block-etc2",
        "block-astc",
        "block-bc3-unaligned",
    ] {
        assert!(
            inputs
                .iter()
                .any(|path| path.ends_with(format!("{source}.ktx2")))
        );
    }
    let app = BlockTextureDemo::new();
    let weak = app.as_weak();
    let dynamic = program.create("BlockTextureDemo")?;
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut app = weak.upgrade().ok_or("missing block texture demo")?;
    let features = gpu.device.features();
    let mut uploads = 0;
    for (encoding, supported, bytes) in [
        (0, Features::TEXTURE_COMPRESSION_BC, 5488),
        (1, Features::TEXTURE_COMPRESSION_ETC2, 2744),
        (2, Features::TEXTURE_COMPRESSION_ASTC, 5488),
        (3, Features::empty(), 0),
    ] {
        app.set_encoding(encoding);
        dynamic.set("encoding", Value::Int(encoding))?;
        if features.contains(supported) {
            uploads += bytes;
        }
        for (height, mips, x, y, channel) in [
            (2.0, true, 64, 48, Some(0)),
            (64.0, true, 63, 63, Some(1)),
            (64.0, false, 63, 63, None),
        ] {
            app.set_camera_height(height);
            app.set_sample_mips(mips);
            dynamic.set("camera-height", Value::Float(height))?;
            dynamic.set("sample-mips", Value::Bool(mips))?;
            let png = aot.render(&mut gpu)?;
            assert!(
                png == interpreted.render(&mut preview_gpu)?,
                "{encoding}, {height}, {mips}"
            );
            let image = xrack_assets::decode_png(png)?;
            let index = (y * image.size[0] as usize + x) * 4;
            let pixel = &image.rgba[index..index + 4];
            if let Some(channel) = channel {
                assert!(
                    pixel[channel] > 230,
                    "{encoding}, {height}, {mips}, {pixel:?}"
                );
            } else {
                assert!(
                    pixel[1] < 25 && pixel[0].max(pixel[2]) > 230,
                    "{encoding}, {pixel:?}"
                );
            }
            assert_eq!(
                gpu.scene_draw_stats().material_block_bytes_uploaded,
                uploads
            );
            assert_eq!(
                preview_gpu.scene_draw_stats().material_block_bytes_uploaded,
                uploads
            );
        }
    }
    Ok(())
}

#[test]
fn base_and_live_maps_hold_their_uv_slots_across_meshes_in_both_backends() -> TestResult {
    use stable_uv_slots_ui::StableUvSlots;
    use xrack_renderer_wgpu::RenderDevice;

    const SOURCE: &str = "examples/puzzle3d/stable_uv_slots.xr";
    const UV1: &str = "examples/puzzle3d/models/uv1-mask-source.gltf";
    const UV0: &str = "examples/puzzle3d/models/uv0-mask-receiver.gltf";
    let imported = |path| xrack_scene_import::load_mesh_file(path, Default::default());
    let source = imported(UV1)?.asset;
    let receiver = imported(UV0)?.asset;
    assert_eq!(source.material("UV1 mask", "").base_color_map.uv_set(), 1);
    assert_eq!(
        receiver
            .material("UV0 receiver", "")
            .base_color_map
            .uv_set(),
        0
    );
    assert_eq!(
        source.asset().ok_or("missing source")?.geometry_meshes()[0].vertices(),
        receiver
            .asset()
            .ok_or("missing receiver")?
            .geometry_meshes()[0]
            .vertices(),
        "base texture selection does not repack the two geometry streams"
    );

    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let dynamic = program.create("StableUvSlots")?;
    let generated = StableUvSlots::new();
    let mut app = generated.as_weak().upgrade().ok_or("missing UV demo")?;
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let (mut gpu, mut preview_gpu) = (
        Renderer::with_device(device.clone())?,
        Renderer::with_device(device)?,
    );
    let mut render = |stage: &str| -> TestResult<_> {
        let png = aot.render(&mut gpu)?;
        assert_eq!(png, interpreted.render(&mut preview_gpu)?, "{stage}");
        let frame = xrack_assets::decode_png(png)?;
        let pixels = frame.rgba.as_chunks::<4>().0;
        let width = frame.size[0] as usize;
        let samples = [90, 150, 296, 356, 502, 562].map(|x| pixels[117 * width + x]);
        assert_eq!(gpu.scene_mesh_uploads(), preview_gpu.scene_mesh_uploads());
        Ok((samples, gpu.scene_mesh_uploads()))
    };
    let assert_hits = |app: &StableUvSlots, left: &str, right: &str| -> TestResult {
        assert_eq!(app.get_left_hit(), left);
        assert_eq!(app.get_right_hit(), right);
        assert_eq!(dynamic.get("left-hit")?, left.to_owned().into());
        assert_eq!(dynamic.get("right-hit")?, right.to_owned().into());
        assert_eq!(app.get_live_hit().item_source(), "live-uv-test");
        assert_eq!(
            dynamic.get("live-position")?,
            app.get_live_position().into()
        );
        Ok(())
    };
    let (uv1, uploads) = render("UV1 source and receiver")?;
    assert_eq!(app.get_source_uv(), 1);
    assert_eq!(dynamic.get("source-uv")?, 1_i64.into());
    assert_eq!(uv1[..2], uv1[2..4], "{uv1:?}");
    assert!(
        uv1[1][1] > 175 && uv1[1][2] > 210 && uv1[0] != uv1[1],
        "{uv1:?}"
    );
    assert!(uv1[4][1] > uv1[4][0] && uv1[5][0] > uv1[5][1], "{uv1:?}");
    assert_hits(&app, "", "receiver-panel")?;
    let from_uv1 = app.get_live_position().x.0;
    assert!(from_uv1 > 60.0, "{from_uv1}");

    app.set_uv_one(false);
    dynamic.set("uv-one", false.into())?;
    let (uv0, reused) = render("explicit UV0, same image and vertices")?;
    assert_eq!(uv0[..2], uv1[..2]);
    assert_eq!(uv0[2..4], [uv1[3], uv1[2]]);
    assert_eq!(uv0[4..], [uv1[5], uv1[4]]);
    assert_eq!(reused, uploads);
    assert_hits(&app, "receiver-panel", "")?;
    let from_uv0 = app.get_live_position().x.0;
    assert!(
        from_uv0 < 40.0 && (from_uv0 + from_uv1 - 100.0).abs() < 0.01,
        "{from_uv0}, {from_uv1}"
    );

    app.set_uv_one(true);
    dynamic.set("uv-one", true.into())?;
    assert_eq!(render("restore UV1")?, (uv1, uploads));
    Ok(())
}

#[test]
fn mesh_texture_catalog_preserves_image_and_sampler_in_both_backends() -> TestResult {
    use texture_catalog_ui::TextureCatalogDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const SOURCE: &str = "examples/puzzle3d/texture_catalog.xr";
    const ASSET: &str = "examples/puzzle3d/models/texture-catalog-panel.gltf";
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
    let dynamic = program.create("TextureCatalogDemo")?;
    let generated = TextureCatalogDemo::new();
    let mut app = generated
        .as_weak()
        .upgrade()
        .ok_or("missing texture catalog component")?;
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let (mut gpu, mut preview_gpu) = (
        Renderer::with_device(device.clone())?,
        Renderer::with_device(device)?,
    );
    let mut draw = |stage: &str| -> TestResult<_> {
        let png = aot.render(&mut gpu)?;
        let interpreted_png = interpreted.render(&mut preview_gpu)?;
        let image = xrack_assets::decode_png(png)?;
        if png != interpreted_png {
            let preview = xrack_assets::decode_png(interpreted_png)?;
            let first = image
                .rgba
                .chunks_exact(4)
                .zip(preview.rgba.chunks_exact(4))
                .enumerate()
                .find(|(_, (compiled, dynamic))| compiled != dynamic);
            let first = first.map(|(pixel, (compiled, dynamic))| {
                let width = image.size[0] as usize;
                (pixel % width, pixel / width, compiled, dynamic)
            });
            if let Some(path) = std::env::var_os("TEST_UNDECLARED_OUTPUTS_DIR") {
                let path = std::path::PathBuf::from(path);
                std::fs::write(path.join("texture-catalog-aot.png"), png)?;
                std::fs::write(
                    path.join("texture-catalog-interpreter.png"),
                    interpreted_png,
                )?;
            }
            return Err(format!("texture catalog backend mismatch in {stage}: {first:?}").into());
        }
        let samples = [110, 142, 305, 337].map(|x| {
            let offset = (image.size[0] as usize * 107 + x) * 4;
            [
                image.rgba[offset],
                image.rgba[offset + 1],
                image.rgba[offset + 2],
            ]
        });
        Ok((samples, gpu.scene_draw_stats().scene_image_uploads))
    };

    let selectors = ["stripes", "soft-stripes", "#2", "#3"];
    assert_eq!(app.get_texture_names(), selectors);
    assert_eq!(
        dynamic.get("texture-names")?,
        Value::StringList(selectors.map(str::to_owned).into())
    );
    let (nearest, uploads) = draw("nearest")?;
    assert_eq!(nearest[..2], nearest[2..]);
    assert!(nearest[0][0] > 220 && nearest[1][2] > 220, "{nearest:?}");
    assert_eq!(uploads, 1, "material and catalog share the same AOT image");

    app.set_soft(true);
    dynamic.set("soft", Value::Bool(true))?;
    let (linear, reused) = draw("linear")?;
    assert_eq!(linear[..2], nearest[..2]);
    assert!(
        linear[2][2] > nearest[2][2].saturating_add(25),
        "{linear:?}"
    );
    assert!(
        linear[3][0] > nearest[3][0].saturating_add(25),
        "{linear:?}"
    );
    assert_eq!(reused, uploads);

    let loaded = xrack_scene_import::load_mesh_file(ASSET, Default::default())?.asset;
    assert_eq!(loaded.texture_selectors().snapshot(), selectors);
    assert!(!loaded.texture("duplicate").is_valid());
    assert!(!loaded.texture("unloaded").is_valid());
    assert_eq!(
        loaded.texture("#2").rgba(),
        loaded.texture("stripes").rgba()
    );
    assert_ne!(loaded.texture("stripes"), loaded.texture("soft-stripes"));
    dynamic.set("external-asset", Value::MeshAsset3D(loaded.clone()))?;
    app.set_external_asset(loaded);
    assert_eq!(draw("supplied asset")?.0, linear);
    Ok(())
}

#[test]
fn material_texture_channels_share_render_picking_and_depth_rules() -> TestResult {
    use material_channels_ui::MaterialChannelsDemo;

    const NAME: &str = "examples/puzzle3d/material_channels.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("MaterialChannelsDemo")?;
    let generated = MaterialChannelsDemo::new();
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
    struct Frame {
        pixel: [u8; 4],
        hit: String,
        depth_draws: u64,
        meshes: u64,
        mip_levels: u64,
        shadow_passes: u64,
        shadow_region: Vec<u8>,
    }
    let mut render =
        |base: &str, shading: &str, channel: &str, shadows: bool| -> TestResult<Frame> {
            let mut app = weak.upgrade().ok_or("missing material channels demo")?;
            app.set_base_channel(base.into());
            app.set_shading(shading.into());
            app.set_shading_channel(channel.into());
            app.set_shadows(shadows);
            for (name, value) in [
                ("base-channel", base),
                ("shading", shading),
                ("shading-channel", channel),
            ] {
                dynamic.set(name, Value::String(value.into()))?;
            }
            dynamic.set("shadows", Value::Bool(shadows))?;

            let before = gpu.scene_draw_stats();
            let png = aot.render(&mut gpu)?.to_vec();
            assert!(
                png == interpreted.render(&mut preview_gpu)?,
                "different GPU output with {base}/{shading}/{channel} and shadows={shadows}"
            );
            let raster = xrack_assets::decode_png(&png)?;
            assert_eq!(raster.size, [600, 372]);
            let pixel = (160 * 600 + 300) * 4;
            let hit = app.get_center_hit();
            assert_eq!(dynamic.get("center-hit")?, Value::String(hit.clone()));
            let stats = gpu.scene_draw_stats();
            Ok(Frame {
                pixel: std::array::from_fn(|channel| raster.rgba[pixel + channel]),
                hit: hit.to_string(),
                depth_draws: stats.material_depth_prepass_draws
                    - before.material_depth_prepass_draws,
                meshes: gpu.scene_mesh_uploads(),
                mip_levels: stats.material_mip_levels_uploaded,
                shadow_passes: gpu.scene_shadow_passes(),
                shadow_region: if shadows {
                    raster
                        .rgba
                        .chunks_exact(2400)
                        .take(320)
                        .flat_map(|row| row[..4 * 200].iter().chain(&row[4 * 400..]).copied())
                        .collect()
                } else {
                    Vec::new()
                },
            })
        };

    let rgb = render("rgb", "base", "r", false)?;
    assert_eq!(rgb.pixel, [0x22, 0x33, 0x4b, 255]);
    assert_eq!(rgb.hit, "");
    assert!(rgb.mip_levels > 0);
    for (channel, expected) in [("r", 218), ("g", 92), ("b", 26), ("a", 99)] {
        let frame = render(channel, "base", "r", false)?;
        assert_eq!(frame.hit, "panel");
        assert!(frame.depth_draws > 0);
        for value in &frame.pixel[..3] {
            assert!(
                value.abs_diff(expected) <= 1,
                "{channel}: {:?}",
                frame.pixel
            );
        }
        assert_eq!(
            (frame.meshes, frame.mip_levels),
            (rgb.meshes, rgb.mip_levels)
        );
    }

    let red = render("r", "emissive", "r", false)?;
    let green = render("r", "emissive", "g", false)?;
    assert!(
        red.pixel[0] > green.pixel[0] + 50,
        "{:?} vs {:?}",
        red.pixel,
        green.pixel
    );
    assert_eq!(red.mip_levels, green.mip_levels);

    let metallic = render("r", "pbr", "r", false)?;
    let dielectric = render("r", "pbr", "a", false)?;
    assert_ne!(metallic.pixel, dielectric.pixel);
    assert_eq!(
        (metallic.meshes, metallic.mip_levels),
        (dielectric.meshes, dielectric.mip_levels)
    );

    let empty = render("rgb", "base", "r", true)?;
    let shadowed = render("r", "base", "r", true)?;
    assert!(shadowed.shadow_passes > empty.shadow_passes);
    assert!(
        shadowed
            .shadow_region
            .iter()
            .zip(&empty.shadow_region)
            .any(|(&a, &b)| a.abs_diff(b) > 5)
    );
    let same_shadow = render("g", "base", "r", true)?;
    assert_eq!(same_shadow.shadow_passes, shadowed.shadow_passes);
    assert!(same_shadow.shadow_region == shadowed.shadow_region);
    Ok(())
}

#[test]
fn scene_item_textures_refresh_in_place_and_reuse_gpu_meshes() -> TestResult {
    use item_texture_ui::ItemTextureDemo;
    use xrack_renderer_wgpu::SceneDrawStats;
    use xrack_runtime::Length;

    const NAME: &str = "examples/puzzle3d/item_texture.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ItemTextureDemo")?;
    let app = ItemTextureDemo::new();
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

    #[derive(Clone, Copy, Debug)]
    struct State {
        active: bool,
        heading: f64,
        visible: bool,
        duplicate: bool,
        width: f64,
        name: &'static str,
        mapping: i64,
    }
    struct Frame {
        image: xrack_assets::Raster,
        stats: SceneDrawStats,
        meshes: u64,
    }
    impl Frame {
        fn pixel(&self, x: usize, y: usize) -> [u8; 4] {
            self.image.rgba.as_chunks::<4>().0[y * 600 + x]
        }
    }

    let mut draw = |state: State| -> TestResult<Frame> {
        let mut app = weak.upgrade().ok_or("missing 2D item source demo")?;
        app.set_active(state.active);
        app.set_camera_turn(state.heading);
        app.set_source_visible(state.visible);
        app.set_duplicate(state.duplicate);
        app.set_panel_width(Length(state.width));
        app.set_texture_name(state.name.into());
        app.set_mapping(state.mapping);
        for (name, value) in [
            ("active", Value::Bool(state.active)),
            ("camera-turn", Value::Float(state.heading)),
            ("source-visible", Value::Bool(state.visible)),
            ("duplicate", Value::Bool(state.duplicate)),
            ("panel-width", Value::Length(Length(state.width))),
            ("texture-name", Value::String(state.name.into())),
            ("mapping", Value::Int(state.mapping)),
        ] {
            dynamic.set(name, value)?;
        }
        assert_eq!(dynamic.get("picked")?, Value::String(app.get_picked()));
        let rendered = aot.render(&mut gpu)?.to_vec();
        assert!(
            rendered == interpreted.render(&mut preview_gpu)?,
            "{state:?}"
        );
        let image = xrack_assets::decode_png(&rendered)?;
        assert_eq!(image.size, [600, 389]);
        Ok(Frame {
            image,
            stats: gpu.scene_draw_stats(),
            meshes: gpu.scene_mesh_uploads(),
        })
    };
    let state = State {
        active: false,
        heading: 0.0,
        visible: true,
        duplicate: false,
        width: 174.0,
        name: "dashboard",
        mapping: 0,
    };
    let first = draw(state)?;
    assert_eq!(first.stats.item_texture_allocations, 1);
    assert_eq!(first.stats.item_texture_captures, 1);
    assert_eq!(first.pixel(177, 145), [113, 67, 57, 255]);
    assert_eq!(first.pixel(423, 145), first.pixel(177, 145));
    let repeated = draw(state)?;
    assert_eq!(
        repeated.stats.item_texture_captures,
        first.stats.item_texture_captures
    );
    assert_eq!(
        repeated.stats.viewport_renders,
        first.stats.viewport_renders
    );
    assert!(repeated.stats.item_texture_reuses > first.stats.item_texture_reuses);

    for mapping in 1..=3 {
        let mapped = draw(State { mapping, ..state })?;
        assert_ne!(
            mapped.image.rgba[..600 * 224 * 4],
            first.image.rgba[..600 * 224 * 4]
        );
        assert_eq!(mapped.meshes, first.meshes);
        assert_eq!(
            mapped.stats.item_texture_allocations,
            first.stats.item_texture_allocations
        );
        assert_eq!(
            mapped.stats.item_texture_captures,
            first.stats.item_texture_captures
        );
    }

    let activated = State {
        active: true,
        ..state
    };
    let changed = draw(activated)?;
    assert_eq!(changed.pixel(177, 145), [56, 92, 115, 255]);
    assert_eq!(changed.pixel(423, 145), changed.pixel(177, 145));
    assert_eq!(
        changed.stats.item_texture_captures,
        first.stats.item_texture_captures + 1
    );
    assert_eq!(
        changed.stats.item_texture_allocations,
        first.stats.item_texture_allocations
    );
    assert_eq!(changed.meshes, first.meshes);

    let tilted = draw(State {
        heading: 8.0,
        ..activated
    })?;
    assert_eq!(
        tilted.stats.item_texture_captures,
        changed.stats.item_texture_captures
    );
    assert!(tilted.stats.viewport_renders > changed.stats.viewport_renders);
    assert!(tilted.image.rgba[..600 * 224 * 4] != changed.image.rgba[..600 * 224 * 4]);
    let wide = draw(State {
        width: 194.0,
        ..activated
    })?;
    assert_eq!(
        wide.stats.item_texture_allocations,
        changed.stats.item_texture_allocations + 1
    );
    assert_eq!(wide.meshes, changed.meshes);

    let ambiguous = draw(State {
        duplicate: true,
        ..activated
    })?;
    assert_eq!(ambiguous.pixel(177, 145), [255; 4]);
    let restore = draw(activated)?;
    assert_eq!(restore.pixel(177, 145), changed.pixel(177, 145));
    let hidden = draw(State {
        visible: false,
        ..activated
    })?;
    assert_eq!(hidden.pixel(177, 145), [255; 4]);
    let unused = draw(State {
        name: "unregistered",
        ..activated
    })?;
    assert_eq!(unused.pixel(177, 145), [255; 4]);
    assert_eq!(
        unused.stats.item_texture_captures,
        hidden.stats.item_texture_captures
    );
    Ok(())
}

#[test]
fn texture_input_routes_buttons_ranges_and_touch_by_surface() -> TestResult {
    use item_texture_ui::ItemTextureDemo;
    use xrack_runtime::{KeyEvent, PointerButton, PointerEvent};

    const NAME: &str = "examples/puzzle3d/item_texture.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ItemTextureDemo")?;
    let app = ItemTextureDemo::new();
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
    fn render(
        aot: &mut PreviewScene,
        interpreted: &mut PreviewScene,
        gpu: &mut Renderer,
        preview_gpu: &mut Renderer,
    ) -> TestResult<(Vec<u8>, xrack_renderer_wgpu::SceneDrawStats)> {
        let before = aot.render(gpu)?.to_vec();
        assert!(before == interpreted.render(preview_gpu)?);
        Ok((before, gpu.scene_draw_stats()))
    }
    let mut state = weak.upgrade().ok_or("missing item texture input demo")?;
    let check = |state: &ItemTextureDemo, activations, downs, ups, cancels| -> TestResult {
        for (name, actual, expected) in [
            ("activations", state.get_activations(), activations),
            ("downs", state.get_downs(), downs),
            ("ups", state.get_ups(), ups),
            ("cancels", state.get_cancels(), cancels),
        ] {
            assert_eq!(dynamic.get(name)?, Value::Int(expected));
            assert_eq!(actual, expected, "{name}");
        }
        Ok(())
    };

    let on_face = |center: f32, u: f32, v: f32| Point {
        x: center + (u - 0.5) * (224.0 / 4.2) * 2.5,
        y: 112.0 + (v - 0.5) * (224.0 / 4.2) * 1.62,
    };
    let left = 300.0 - 2.3 * (224.0 / 4.2);
    let right = 300.0 + 2.3 * (224.0 / 4.2);
    let left_button = on_face(left, 0.48, 0.44);
    let right_button = on_face(right, 0.48, 0.44);
    let range_start = on_face(left, 0.24, 0.733);
    let range_end = on_face(left, 0.84, 0.733);
    let badge = on_face(left, 32.0 / 174.0, 18.0 / 102.0);
    let outside = Point { x: 305.0, y: 20.0 };
    let mouse = PointerContact {
        id: 1,
        primary: true,
        event: PointerEvent {
            button: PointerButton::Primary,
            ..Default::default()
        },
    };
    let touch = PointerContact {
        id: 2,
        primary: true,
        event: PointerEvent {
            is_touch: true,
            ..mouse.event
        },
    };
    let (initial, initial_stats) = render(&mut aot, &mut interpreted, &mut gpu, &mut preview_gpu)?;
    for view in [&mut aot, &mut interpreted] {
        assert!(view.press_contact(mouse, left_button, false));
    }
    let (pressed, pressed_stats) = render(&mut aot, &mut interpreted, &mut gpu, &mut preview_gpu)?;
    assert!(
        xrack_assets::decode_png(&pressed)?.rgba[..600 * 224 * 4]
            != xrack_assets::decode_png(&initial)?.rgba[..600 * 224 * 4],
        "3D shows the source's pressed state"
    );
    assert_eq!(
        initial_stats.item_texture_allocations,
        pressed_stats.item_texture_allocations
    );
    check(&state, 0, 0, 0, 0)?;

    for view in [&mut aot, &mut interpreted] {
        view.finish_contact(mouse, left_button, true, false);
    }
    check(&state, 1, 0, 0, 0)?;
    let _ = render(&mut aot, &mut interpreted, &mut gpu, &mut preview_gpu)?;
    for view in [&mut aot, &mut interpreted] {
        assert!(view.press_contact(mouse, left_button, false));
        view.move_contact(mouse, right_button);
        view.finish_contact(mouse, right_button, true, false);
        view.press_contact(touch, right_button, false);
        view.finish_contact(touch, right_button, true, false);
    }
    check(&state, 2, 0, 0, 0)?;
    let _ = render(&mut aot, &mut interpreted, &mut gpu, &mut preview_gpu)?;

    for view in [&mut aot, &mut interpreted] {
        assert!(view.press_contact(mouse, range_start, false));
        view.move_contact(mouse, range_end);
        view.finish_contact(mouse, range_end, true, false);
    }
    let level = state.get_level();
    assert_eq!(dynamic.get("level")?, Value::Float(level));
    assert!(level > 78.0 && level <= 100.0, "{level}");
    let _ = render(&mut aot, &mut interpreted, &mut gpu, &mut preview_gpu)?;

    for view in [&mut aot, &mut interpreted] {
        assert!(view.press_contact(touch, badge, false));
        view.finish_contact(touch, badge, true, false);
        assert!(view.press_contact(mouse, badge, false));
        view.move_contact(mouse, outside);
        view.finish_contact(mouse, outside, true, false);
    }
    check(&state, 2, 2, 1, 1)?;
    for (property, coordinate, expected) in [
        ("contact-x", state.get_contact_x(), 22.0),
        ("contact-y", state.get_contact_y(), 7.0),
    ] {
        assert_eq!(dynamic.get(property)?, Value::Length(coordinate));
        assert!(
            (coordinate.0 - expected).abs() < 0.05,
            "{property}: {coordinate:?}"
        );
    }

    state.set_blocker(true);
    dynamic.set("blocker", Value::Bool(true))?;
    let _ = render(&mut aot, &mut interpreted, &mut gpu, &mut preview_gpu)?;
    for view in [&mut aot, &mut interpreted] {
        view.click(left_button);
    }
    assert_eq!(
        state.get_activations(),
        2,
        "a visible non-pickable occluder covers the panel"
    );
    state.set_blocker(false);
    dynamic.set("blocker", Value::Bool(false))?;
    state.set_input_enabled(false);
    dynamic.set("input-enabled", Value::Bool(false))?;
    let _ = render(&mut aot, &mut interpreted, &mut gpu, &mut preview_gpu)?;
    for view in [&mut aot, &mut interpreted] {
        view.click(left_button);
        view.click(Point { x: 100.0, y: 270.0 });
    }
    assert_eq!(state.get_activations(), 3, "the real 2D button also works");
    assert_eq!(dynamic.get("activations")?, Value::Int(3));
    state.set_input_enabled(true);
    dynamic.set("input-enabled", Value::Bool(true))?;
    state.set_offscreen_only(true);
    dynamic.set("offscreen-only", Value::Bool(true))?;
    let (material_only, _) = render(&mut aot, &mut interpreted, &mut gpu, &mut preview_gpu)?;
    let rgba = xrack_assets::decode_png(&material_only)?.rgba;
    let pixel = |x, y| rgba.as_chunks::<4>().0[600 * y + x];
    assert_eq!(pixel(25usize, 239usize), [23, 35, 50, 255]);
    assert_eq!(pixel(10usize, 10usize), [37, 61, 82, 255]);
    assert_eq!(pixel(177usize, 145usize), [56, 92, 115, 255]);

    for view in [&mut aot, &mut interpreted] {
        view.click(Point { x: 100.0, y: 270.0 });
        view.click(Point { x: 100.0, y: 43.0 });
    }
    assert_eq!(
        state.get_activations(),
        3,
        "the panel has no direct window hit region"
    );
    for view in [&mut aot, &mut interpreted] {
        view.click(left_button);
    }
    assert_eq!(state.get_activations(), 4);
    let _ = render(&mut aot, &mut interpreted, &mut gpu, &mut preview_gpu)?;
    let focused_id = |preview: &PreviewScene| {
        let (scene, _, path) = preview.inspect_frame()?;
        scene.at_path(path?)?.element_id().map(str::to_owned)
    };
    assert_eq!(focused_id(&aot).as_deref(), Some("panel-power"));
    assert_eq!(focused_id(&aot), focused_id(&interpreted));
    let space = KeyEvent {
        key: " ".into(),
        ..Default::default()
    };
    for (preview, renderer) in [(&mut aot, &mut gpu), (&mut interpreted, &mut preview_gpu)] {
        let _ = preview.keyboard(renderer, &space, true);
        let _ = preview.keyboard(renderer, &space, false);
    }
    assert_eq!(state.get_activations(), 5);
    assert_eq!(dynamic.get("activations")?, Value::Int(5));

    state.set_input_enabled(false);
    dynamic.set("input-enabled", Value::Bool(false))?;
    let _ = render(&mut aot, &mut interpreted, &mut gpu, &mut preview_gpu)?;
    assert_ne!(focused_id(&aot).as_deref(), Some("panel-power"));
    assert_eq!(focused_id(&aot), focused_id(&interpreted));

    state.set_input_enabled(true);
    dynamic.set("input-enabled", Value::Bool(true))?;
    let [u, v] = [44.0 / 174.0, 16.0 / 102.0];
    let mut touches = 2;
    for (mapping, first, second) in [
        (1, on_face(left, v, u), None),
        (
            2,
            on_face(left, u / 2.0, v),
            Some(on_face(left, (u + 1.0) / 2.0, v)),
        ),
        (
            3,
            on_face(left, u / 2.0, v),
            Some(on_face(left, 1.0 - u / 2.0, v)),
        ),
    ] {
        state.set_mapping(mapping);
        dynamic.set("mapping", Value::Int(mapping))?;
        let (png, _) = render(&mut aot, &mut interpreted, &mut gpu, &mut preview_gpu)?;
        let image = xrack_assets::decode_png(&png)?;
        for point in [Some(first), second].into_iter().flatten() {
            let pixel = image.rgba.as_chunks::<4>().0[600 * point.y as usize + point.x as usize];
            assert!(
                (100..=130).contains(&pixel[0]) && pixel[1] > 225 && pixel[2] > 195,
                "{mapping}: {pixel:?}"
            );
            for view in [&mut aot, &mut interpreted] {
                assert!(view.press_contact(touch, point, false));
                view.finish_contact(touch, point, true, false);
            }
            touches += 1;
        }
        check(&state, 5, touches, touches - 1, 1)?;
    }
    assert!((state.get_contact_x().0 - 34.0).abs() < 0.05);
    assert!((state.get_contact_y().0 - 5.0).abs() < 0.05);

    let first_tile = on_face(left, u / 2.0, v);
    let second_tile = on_face(left, 1.0 - u / 2.0, v);
    for view in [&mut aot, &mut interpreted] {
        assert!(view.press_contact(touch, first_tile, false));
        view.move_contact(touch, second_tile);
        view.finish_contact(touch, second_tile, true, false);
    }
    check(&state, 5, touches + 1, touches - 1, 2)?;
    state.set_mapping(0);
    dynamic.set("mapping", Value::Int(0))?;
    state.set_clip_right_panel(true);
    dynamic.set("clip-right-panel", true.into())?;
    let _ = render(&mut aot, &mut interpreted, &mut gpu, &mut preview_gpu)?;
    for view in [&mut aot, &mut interpreted] {
        view.click(right_button);
    }
    check(&state, 5, touches + 1, touches - 1, 2)?;
    for view in [&mut aot, &mut interpreted] {
        view.click(left_button);
    }
    check(&state, 6, touches + 1, touches - 1, 2)?;
    Ok(())
}

#[test]
fn scale_rotate_gesture_stays_on_one_texture_surface_and_uses_panel_pixels() -> TestResult {
    use item_texture_ui::ItemTextureDemo;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::{Length, Point2D, PointerButton, PointerEvent};

    const NAME: &str = "examples/puzzle3d/item_texture.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ItemTextureDemo")?;
    let app = ItemTextureDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let (mut gpu, mut other) = (
        Renderer::with_device(device.clone())?,
        Renderer::with_device(device)?,
    );
    let mut app = weak.upgrade().ok_or("missing gesture demo")?;
    app.set_gestures_enabled(true);
    app.set_offscreen_only(true);
    dynamic.set("gestures-enabled", Value::Bool(true))?;
    dynamic.set("offscreen-only", Value::Bool(true))?;

    struct Views<'a> {
        aot: &'a mut PreviewScene,
        interpreted: &'a mut PreviewScene,
        gpu: &'a mut Renderer,
        other: &'a mut Renderer,
    }
    impl Views<'_> {
        fn frame(&mut self) -> TestResult<Vec<u8>> {
            let image = self.aot.render_animated(self.gpu)?.to_vec();
            assert!(image == self.interpreted.render_animated(self.other)?);
            Ok(image)
        }

        fn press(&mut self, contact: PointerContact, point: Point) {
            assert_eq!(
                self.aot.press_contact(contact, point, false),
                self.interpreted.press_contact(contact, point, false)
            );
        }

        fn move_to(&mut self, contact: PointerContact, point: Point) {
            assert_eq!(
                self.aot.move_contact(contact, point),
                self.interpreted.move_contact(contact, point)
            );
        }

        fn lift(&mut self, contact: PointerContact, point: Point) {
            assert_eq!(
                self.aot.finish_contact(contact, point, true, false),
                self.interpreted.finish_contact(contact, point, true, false)
            );
        }
    }
    let mut views = Views {
        aot: &mut aot,
        interpreted: &mut interpreted,
        gpu: &mut gpu,
        other: &mut other,
    };

    let contact = |id, primary| PointerContact {
        id,
        primary,
        event: PointerEvent {
            is_touch: true,
            button: PointerButton::Primary,
            ..Default::default()
        },
    };
    let [first, second] = [contact(1, true), contact(2, false)];
    let on_face = |side: f32, x: f32, y: f32| Point {
        x: 300.0 + (side * 2.3 + (x / 174.0 - 0.5) * 2.5) * (224.0 / 4.2),
        y: 112.0 + (y / 102.0 - 0.5) * 1.62 * (224.0 / 4.2),
    };
    let assert_near = |got: f64, expected: f64| {
        assert!((got - expected).abs() < 0.001, "{got} vs {expected}");
    };
    let metrics = |app: &ItemTextureDemo| -> TestResult {
        for (key, value) in [
            ("gesture-starts", Value::Int(app.get_gesture_starts())),
            ("gesture-ends", Value::Int(app.get_gesture_ends())),
            ("gesture-cancels", Value::Int(app.get_gesture_cancels())),
            (
                "gesture-pointer-downs",
                Value::Int(app.get_gesture_pointer_downs()),
            ),
            (
                "gesture-pointer-cancels",
                Value::Int(app.get_gesture_pointer_cancels()),
            ),
            (
                "gesture-pointer-clicks",
                Value::Int(app.get_gesture_pointer_clicks()),
            ),
            ("gesture-active", Value::Bool(app.get_gesture_active())),
            ("gesture-center", Value::Point2D(app.get_gesture_center())),
            ("gesture-scale", Value::Float(app.get_gesture_scale())),
            ("gesture-angle", Value::Float(app.get_gesture_angle())),
        ] {
            assert_eq!(dynamic.get(key)?, value, "{key}");
        }
        Ok(())
    };

    let before = views.frame()?;
    let [left, initial, moved] = [
        on_face(-1.0, 58.0, 30.0),
        on_face(-1.0, 108.0, 30.0),
        on_face(-1.0, 118.0, 60.0),
    ];
    views.press(first, left);
    assert_eq!(app.get_gesture_pointer_downs(), 1);
    views.press(second, initial);
    assert_eq!(app.get_gesture_starts(), 1);
    assert_eq!(
        app.get_gesture_pointer_cancels(),
        1,
        "the pinch takes over the first touch"
    );
    views.move_to(second, moved);
    metrics(&app)?;
    assert!(app.get_gesture_active());
    assert_near(app.get_gesture_scale(), 60.0_f64.hypot(30.0) / 50.0);
    assert_near(app.get_gesture_angle(), 30.0_f64.atan2(60.0).to_degrees());
    assert_near(app.get_gesture_center().x.0, 88.0);
    assert_near(app.get_gesture_center().y.0, 45.0);
    assert!(
        views.frame()? != before,
        "the 3D texture should show the transformed artwork"
    );
    views.lift(second, moved);
    views.lift(first, left);
    metrics(&app)?;
    assert_eq!(
        (
            app.get_gesture_ends(),
            app.get_gesture_cancels(),
            app.get_gesture_pointer_clicks()
        ),
        (1, 0, 0)
    );
    assert!(!app.get_gesture_active());
    assert_eq!(
        app.get_gesture_center(),
        Point2D::new(Length(0.0), Length(0.0))
    );

    let other_face = on_face(1.0, 108.0, 30.0);
    views.press(first, left);
    views.press(second, other_face);
    assert_eq!(
        app.get_gesture_starts(),
        1,
        "copies of the same source cannot be paired"
    );
    views.lift(second, other_face);
    views.lift(first, left);

    app.set_mapping(3);
    dynamic.set("mapping", Value::Int(3))?;
    views.frame()?;
    let [mirror_a, mirror_b, mirror_move] = [
        on_face(-1.0, 120.0, 35.0),
        on_face(-1.0, 150.0, 35.0),
        on_face(-1.0, 156.0, 65.0),
    ];
    let starting_scale = app.get_gesture_scale();
    let starting_angle = app.get_gesture_angle();
    views.press(first, mirror_a);
    views.press(second, mirror_b);
    views.move_to(second, mirror_move);
    metrics(&app)?;
    assert_eq!(app.get_gesture_starts(), 2);
    assert_near(app.get_gesture_scale(), starting_scale * 1.3);
    assert_near(
        app.get_gesture_angle(),
        starting_angle - 30.0_f64.atan2(72.0).to_degrees(),
    );
    assert_near(app.get_gesture_center().x.0, 72.0);
    assert_near(app.get_gesture_center().y.0, 50.0);
    let new_tile = on_face(-1.0, 67.0, 65.0);
    let clicks = app.get_gesture_pointer_clicks();
    views.move_to(second, new_tile);
    views.lift(second, new_tile);
    views.lift(first, mirror_a);
    metrics(&app)?;
    assert_eq!((app.get_gesture_ends(), app.get_gesture_cancels()), (1, 1));
    assert_eq!(app.get_gesture_pointer_clicks(), clicks);
    assert!(!app.get_gesture_active());

    app.set_mapping(0);
    dynamic.set("mapping", Value::Int(0))?;
    views.frame()?;
    views.press(first, left);
    views.press(second, initial);
    assert_eq!(app.get_gesture_starts(), 3);
    app.set_blocker(true);
    dynamic.set("blocker", Value::Bool(true))?;
    views.frame()?;
    views.frame()?;
    metrics(&app)?;
    assert_eq!((app.get_gesture_ends(), app.get_gesture_cancels()), (1, 2));
    assert!(!app.get_gesture_active());
    views.lift(second, initial);
    views.lift(first, left);

    app.set_blocker(false);
    dynamic.set("blocker", Value::Bool(false))?;
    views.frame()?;
    let trackpad_position = on_face(-1.0, 87.0, 54.0);
    fn run_trackpad<C: xrack_runtime::Component>(
        ui: &mut C,
        view: &PreviewScene,
        point: Point,
        center: impl FnOnce(&C) -> TestResult<Point2D>,
    ) -> TestResult<Point2D> {
        use xrack_layout::{
            Interaction,
            scale_rotate_gestures::{Context, Gestures, TouchPhase, TrackpadDelta},
        };
        let (scene, layout, _) = view
            .inspect_frame()
            .ok_or("missing prepared gesture scene")?;
        let mut input = Interaction::default();
        input.pointer_move(scene, layout, point);
        let context = Context {
            scene,
            layout,
            input: &input,
        };
        let mut gesture = Gestures::default();
        for (phase, amount) in [(TouchPhase::Started, 0.0), (TouchPhase::Moved, 0.25)] {
            for event in gesture
                .trackpad(&context, (), phase, TrackpadDelta::Scale(amount))
                .into_iter()
                .flatten()
            {
                event.apply(ui, scene);
            }
        }
        assert!(gesture.is_active());
        let result = center(ui)?;
        for event in gesture
            .trackpad(&context, (), TouchPhase::Ended, TrackpadDelta::Scale(0.0))
            .into_iter()
            .flatten()
        {
            event.apply(ui, scene);
        }
        assert!(!gesture.is_active());
        Ok(result)
    }
    let scale = app.get_gesture_scale();
    let center = run_trackpad(&mut app, views.aot, trackpad_position, |app| {
        Ok(app.get_gesture_center())
    })?;
    let other_center = run_trackpad(
        &mut dynamic.clone(),
        views.interpreted,
        trackpad_position,
        |ui| {
            let Value::Point2D(center) = ui.get("gesture-center")? else {
                return Err("missing trackpad center".into());
            };
            Ok(center)
        },
    )?;
    assert_eq!(center, other_center);
    assert_near(center.x.0, 87.0);
    assert_near(center.y.0, 54.0);
    metrics(&app)?;
    assert_eq!((app.get_gesture_starts(), app.get_gesture_ends()), (4, 2));
    assert_near(app.get_gesture_scale(), scale * 1.25);
    Ok(())
}

#[test]
fn world_ray_hits_interactive_texture_pixels_with_view_layers_and_opaque_blockers() -> TestResult {
    use item_texture_ui::RayItemTextureDemo;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::{Length, Point3D, Vector3D};

    const NAME: &str = "examples/puzzle3d/item_texture.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("RayItemTextureDemo")?;
    let generated = RayItemTextureDemo::new();
    let weak = generated.as_weak();
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let (mut gpu, mut other) = (
        Renderer::with_device(device.clone())?,
        Renderer::with_device(device)?,
    );
    let mut app = weak.upgrade().ok_or("missing ray item demo")?;
    assert!(!app.get_ray_result().valid);
    assert!(dynamic.get("ray-result")? == Value::Hit3D(Default::default()));

    let mut render = |app: &RayItemTextureDemo,
                      aot: &mut PreviewScene,
                      interpreted: &mut PreviewScene|
     -> TestResult<_> {
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(png == interpreted.render(&mut other)?);
        let hit = app.get_ray_result();
        assert_eq!(dynamic.get("ray-result")?, Value::Hit3D(hit.clone()));
        assert_eq!(
            dynamic.get("local-result")?,
            Value::Point2D(app.get_local_result())
        );
        assert_eq!(app.get_local_result(), hit.item_position());
        Ok(hit)
    };
    let near = |actual: f64, expected: f64| {
        assert!((actual - expected).abs() < 0.03, "{actual} vs {expected}");
    };
    let hit = render(&app, &mut aot, &mut interpreted)?;
    assert!(hit.valid && hit.object_id == "right" && hit.row_index == 2);
    assert_eq!(hit.item_source(), "ray-dashboard");
    near(hit.distance, 7.0);
    near(hit.position.z, 0.0);
    near(hit.item_position().x.0, 113.1);
    near(hit.item_position().y.0, 20.4);

    let probe_button = Point { x: 90.0, y: 253.0 };
    aot.click(probe_button);
    interpreted.click(probe_button);
    assert_eq!(app.get_clicked_hit(), hit);
    assert_eq!(dynamic.get("clicked-hit")?, Value::Hit3D(hit.clone()));

    app.set_scissor(true);
    app.set_camera_far(3.0);
    dynamic.set("scissor", Value::Bool(true))?;
    dynamic.set("camera-far", Value::Float(3.0))?;
    assert_eq!(
        render(&app, &mut aot, &mut interpreted)?,
        hit,
        "world queries keep the same ray when pixels are clipped"
    );
    app.set_view_layers(1);
    dynamic.set("view-layers", Value::Int(1))?;
    assert!(
        !render(&app, &mut aot, &mut interpreted)?.valid,
        "the right panel is on layer 2"
    );
    let left = Point3D::new(-1.925, 0.486, 7.0);
    app.set_ray_origin(left);
    dynamic.set("ray-origin", Value::Point3D(left))?;
    let left_hit = render(&app, &mut aot, &mut interpreted)?;
    assert_eq!(left_hit.object_id, "left");
    near(left_hit.item_position().x.0, 113.1);
    let right = Point3D::new(2.675, 0.486, 7.0);
    app.set_ray_origin(right);
    app.set_view_layers(3);
    dynamic.set("ray-origin", Value::Point3D(right))?;
    dynamic.set("view-layers", Value::Int(3))?;

    for (limit, expected) in [(6.95, false), (7.05, true), (-1.0, false), (8.0, true)] {
        app.set_ray_limit(limit);
        dynamic.set("ray-limit", Value::Float(limit))?;
        assert_eq!(
            render(&app, &mut aot, &mut interpreted)?.valid,
            expected,
            "limit {limit}"
        );
    }
    for direction in [Vector3D::new(0.0, 0.0, 0.0), Vector3D::new(0.0, 0.0, 1.0)] {
        app.set_ray_direction(direction);
        dynamic.set("ray-direction", Value::Vector3D(direction))?;
        assert!(!render(&app, &mut aot, &mut interpreted)?.valid);
    }
    let forward = Vector3D::new(0.0, 0.0, -1.0);
    app.set_ray_direction(forward);
    dynamic.set("ray-direction", Value::Vector3D(forward))?;
    assert_eq!(render(&app, &mut aot, &mut interpreted)?, hit);

    app.set_camera_far(12.0);
    dynamic.set("camera-far", Value::Float(12.0))?;
    for (mapping, expected) in [(2, 52.2), (3, 121.8)] {
        app.set_mapping(mapping);
        dynamic.set("mapping", Value::Int(mapping))?;
        let wrapped = render(&app, &mut aot, &mut interpreted)?;
        near(wrapped.item_position().x.0, expected);
        near(wrapped.item_position().y.0, 20.4);
    }
    app.set_panel_width(Length(348.0));
    dynamic.set("panel-width", Value::Length(Length(348.0)))?;
    near(
        render(&app, &mut aot, &mut interpreted)?
            .item_position()
            .x
            .0,
        243.6,
    );

    for (name, invalid, set) in [
        (
            "blocker",
            true,
            RayItemTextureDemo::set_blocker as fn(&mut RayItemTextureDemo, bool),
        ),
        ("duplicate", true, RayItemTextureDemo::set_duplicate),
        (
            "texture-input",
            false,
            RayItemTextureDemo::set_texture_input,
        ),
        (
            "panel-visible",
            false,
            RayItemTextureDemo::set_panel_visible,
        ),
    ] {
        set(&mut app, invalid);
        dynamic.set(name, Value::Bool(invalid))?;
        let miss = render(&app, &mut aot, &mut interpreted)?;
        assert!(
            !miss.valid && miss.item_source().is_empty(),
            "{name} must invalidate the hit"
        );
        set(&mut app, !invalid);
        dynamic.set(name, Value::Bool(!invalid))?;
        assert!(
            render(&app, &mut aot, &mut interpreted)?.valid,
            "restoring {name}"
        );
    }
    Ok(())
}

#[test]
fn viewport_item_hit_reports_the_same_local_pixels_as_texture_input() -> TestResult {
    use item_texture_ui::ItemTextureDemo;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::{Length, Point2D, PointerButton, PointerEvent};

    const NAME: &str = "examples/puzzle3d/item_texture.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ItemTextureDemo")?;
    let app = ItemTextureDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let (mut gpu, mut other) = (
        Renderer::with_device(device.clone())?,
        Renderer::with_device(device)?,
    );
    let mut app = weak.upgrade().ok_or("missing texture example")?;
    let is_valid = |app: &ItemTextureDemo| app.get_panel_hit().valid;
    assert!(!is_valid(&app), "unlaid viewport must miss");
    assert!(dynamic.get("panel-hit")? == Value::Hit3D(Default::default()));
    let pixel = |side: f64, x, y| {
        Point2D::new(
            Length(300.0 + (side * 2.3 + (x / 174.0 - 0.5) * 2.5) * (224.0 / 4.2)),
            Length(112.0 + (y / 102.0 - 0.5) * 1.62 * (224.0 / 4.2)),
        )
    };
    let point = pixel(-1.0, 29.0, 17.0);
    app.set_probe_point(point);
    app.set_offscreen_only(true);
    dynamic.set("probe-point", Value::Point2D(point))?;
    dynamic.set("offscreen-only", Value::Bool(true))?;
    let mut check = |app: &ItemTextureDemo,
                     aot: &mut PreviewScene,
                     interpreted: &mut PreviewScene|
     -> TestResult<_> {
        let aot_png = aot.render(&mut gpu)?.to_vec();
        let preview_png = interpreted.render(&mut other)?;
        assert!(aot_png == preview_png);
        let hit = app.get_panel_hit();
        assert_eq!(dynamic.get("panel-hit")?, Value::Hit3D(hit.clone()));
        assert_eq!(
            dynamic.get("panel-local")?,
            Value::Point2D(app.get_panel_local())
        );
        assert_eq!(app.get_panel_local(), hit.item_position());
        Ok(hit)
    };
    let approx = |point: Point2D, x: f64, y: f64| {
        assert!(
            (point.x.0 - x).abs() < 0.03 && (point.y.0 - y).abs() < 0.03,
            "{point:?} vs [{x}, {y}]"
        );
    };
    let hit = check(&app, &mut aot, &mut interpreted)?;
    assert!(
        hit.valid
            && hit.object_id == "left"
            && hit.row_index == 1
            && hit.item_source() == "dashboard"
    );
    approx(hit.item_position(), 29.0, 17.0);

    let contact = PointerContact {
        id: 17,
        primary: true,
        event: PointerEvent {
            is_touch: true,
            button: PointerButton::Primary,
            ..Default::default()
        },
    };
    let screen = Point {
        x: point.x.0 as f32,
        y: point.y.0 as f32,
    };
    for view in [&mut aot, &mut interpreted] {
        assert!(view.press_contact(contact, screen, false));
        view.finish_contact(contact, screen, false, false);
    }
    assert_eq!(app.get_downs(), 1);
    assert_eq!(dynamic.get("downs")?, Value::Int(1));
    assert_eq!(
        dynamic.get("contact-x")?,
        Value::Length(app.get_contact_x())
    );
    assert_eq!(
        dynamic.get("contact-y")?,
        Value::Length(app.get_contact_y())
    );
    approx(
        Point2D::new(app.get_contact_x(), app.get_contact_y()),
        19.0,
        6.0,
    );

    app.set_panel_width(Length(348.0));
    dynamic.set("panel-width", Value::Length(Length(348.0)))?;
    approx(
        check(&app, &mut aot, &mut interpreted)?.item_position(),
        58.0,
        17.0,
    );
    app.set_panel_width(Length(174.0));
    dynamic.set("panel-width", Value::Length(Length(174.0)))?;

    let test_point = pixel(1.0, 113.1, 20.4); // UV (0.65, 0.20) on the right face.
    app.set_probe_point(test_point);
    dynamic.set("probe-point", Value::Point2D(test_point))?;
    for (mode, expected_x) in [(2, 52.2), (3, 121.8)] {
        app.set_mapping(mode);
        dynamic.set("mapping", Value::Int(mode))?;
        let wrapped = check(&app, &mut aot, &mut interpreted)?;
        assert_eq!(wrapped.object_id, "right");
        approx(wrapped.item_position(), expected_x, 20.4);
    }
    app.set_mapping(0);
    dynamic.set("mapping", Value::Int(0))?;

    app.set_clip_right_panel(true);
    dynamic.set("clip-right-panel", Value::Bool(true))?;
    assert!(!check(&app, &mut aot, &mut interpreted)?.valid);
    app.set_probe_point(point);
    dynamic.set("probe-point", Value::Point2D(point))?;
    assert!(check(&app, &mut aot, &mut interpreted)?.valid);

    app.set_blocker(true);
    dynamic.set("blocker", Value::Bool(true))?;
    assert!(
        !check(&app, &mut aot, &mut interpreted)?.valid,
        "an unpickable surface can occlude input"
    );
    app.set_blocker(false);
    dynamic.set("blocker", Value::Bool(false))?;
    for (name, invalid, set) in [
        (
            "source-visible",
            false,
            ItemTextureDemo::set_source_visible as fn(&mut ItemTextureDemo, bool),
        ),
        ("input-enabled", false, ItemTextureDemo::set_input_enabled),
        ("duplicate", true, ItemTextureDemo::set_duplicate),
    ] {
        set(&mut app, invalid);
        dynamic.set(name, Value::Bool(invalid))?;
        let miss = check(&app, &mut aot, &mut interpreted)?;
        assert!(
            !miss.valid && miss.item_source().is_empty(),
            "{name} must invalidate a prior hit"
        );
        set(&mut app, !invalid);
        dynamic.set(name, Value::Bool(!invalid))?;
        assert!(
            check(&app, &mut aot, &mut interpreted)?.valid,
            "restoring {name}"
        );
    }
    Ok(())
}

#[test]
fn scene_texture_scroll_preserves_local_positions_and_nested_routes() -> TestResult {
    use item_texture_ui::ItemTextureDemo;
    use std::time::{Duration, Instant};
    use xrack_runtime::{Length, PointerButton, PointerEvent, WheelEvent};

    const NAME: &str = "examples/puzzle3d/item_texture.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ItemTextureDemo")?;
    let app = ItemTextureDemo::new();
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
    let mut app = weak.upgrade().ok_or("missing texture wheel example")?;
    app.set_scroll_console(true);
    app.set_offscreen_only(true);
    app.set_accept_wheel(true);
    for (name, value) in [
        ("scroll-console", true),
        ("offscreen-only", true),
        ("accept-wheel", true),
    ] {
        dynamic.set(name, Value::Bool(value))?;
    }

    struct SceneInputs<'a> {
        aot: &'a mut PreviewScene,
        interpreted: &'a mut PreviewScene,
        gpu: &'a mut Renderer,
        preview_gpu: &'a mut Renderer,
    }
    impl SceneInputs<'_> {
        fn draw(&mut self) -> TestResult<Vec<u8>> {
            let png = self.aot.render(self.gpu)?.to_vec();
            assert!(png == self.interpreted.render(self.preview_gpu)?);
            Ok(png)
        }

        fn wheel(&mut self, point: Point, delta: f64) {
            let event = WheelEvent {
                delta_y: Length(delta),
                ..Default::default()
            };
            self.aot.wheel_event_with_renderer(self.gpu, point, event);
            self.interpreted
                .wheel_event_with_renderer(self.preview_gpu, point, event);
        }
    }
    let mut inputs = SceneInputs {
        aot: &mut aot,
        interpreted: &mut interpreted,
        gpu: &mut gpu,
        preview_gpu: &mut preview_gpu,
    };
    let on_face = |direction: f32, x: f32, y: f32| Point {
        x: 300.0 + (direction * 2.3 + (x / 174.0 - 0.5) * 2.5) * (224.0 / 4.2),
        y: 112.0 + (y / 102.0 - 0.5) * 1.62 * (224.0 / 4.2),
    };
    let inner = on_face(-1.0, 75.0, 20.0);
    let slider_left = on_face(-1.0, 75.0, 79.0);
    let slider_right = on_face(1.0, 75.0, 79.0);
    let assert_offsets = |app: &ItemTextureDemo, expected: [f64; 3]| -> TestResult {
        for (name, actual, value) in [
            ("inner-offset", app.get_inner_offset(), expected[0]),
            ("outer-offset", app.get_outer_offset(), expected[1]),
            ("viewport-offset", app.get_viewport_offset(), expected[2]),
        ] {
            assert_eq!(dynamic.get(name)?, Value::Length(actual));
            assert!(
                (actual.0 - value).abs() < 0.05,
                "{name}: {actual:?} vs {value}"
            );
        }
        Ok(())
    };
    let baseline = inputs.draw()?;
    inputs.wheel(inner, 72.0);
    let _ = inputs.draw()?;
    assert_eq!(app.get_wheel_events(), 1);
    for (name, actual, expected) in [
        ("wheel-x", app.get_wheel_x(), 75.0),
        ("wheel-y", app.get_wheel_y(), 20.0),
        ("wheel-delta", app.get_wheel_delta(), 72.0),
    ] {
        assert_eq!(dynamic.get(name)?, Value::Length(actual));
        assert!((actual.0 - expected).abs() < 0.05, "{name}: {actual:?}");
    }
    assert_offsets(&app, [0.0; 3])?;
    app.set_accept_wheel(false);
    dynamic.set("accept-wheel", Value::Bool(false))?;
    let _ = inputs.draw()?;
    inputs.wheel(inner, 72.0);
    assert!(inputs.draw()? != baseline);
    assert_offsets(&app, [-28.0, -44.0, 0.0])?;
    inputs.wheel(inner, 100.0);
    let _ = inputs.draw()?;
    assert_offsets(&app, [-28.0, -100.0, -44.0])?;

    let reset = |app: &mut ItemTextureDemo| -> TestResult {
        app.set_inner_offset(Length(0.0));
        app.set_outer_offset(Length(0.0));
        app.set_viewport_offset(Length(0.0));
        for name in ["inner-offset", "outer-offset", "viewport-offset"] {
            dynamic.set(name, Value::Length(Length(0.0)))?;
        }
        Ok(())
    };
    reset(&mut app)?;
    let _ = inputs.draw()?;
    inputs.wheel(slider_left, -28.0);
    assert_eq!(app.get_level(), 17.0);
    assert_eq!(dynamic.get("level")?, Value::Float(17.0));
    inputs.wheel(slider_left, -14.0);
    inputs.wheel(slider_right, -14.0);
    assert_eq!(
        app.get_level(),
        17.0,
        "fractional steps stay on their own surface"
    );
    inputs.wheel(slider_right, -14.0);
    assert_eq!(app.get_level(), 18.0);
    assert_eq!(dynamic.get("level")?, Value::Float(18.0));
    assert_offsets(&app, [0.0; 3])?;

    app.set_blocker(true);
    dynamic.set("blocker", Value::Bool(true))?;
    let _ = inputs.draw()?;
    let events = app.get_wheel_events();
    inputs.wheel(inner, 20.0);
    let _ = inputs.draw()?;
    assert_eq!(app.get_wheel_events(), events);
    assert_eq!(dynamic.get("wheel-events")?, Value::Int(events));
    assert_offsets(&app, [0.0, 0.0, -20.0])?;

    reset(&mut app)?;
    let _ = inputs.draw()?;
    inputs.wheel(Point { x: 110.0, y: 18.0 }, 20.0);
    let _ = inputs.draw()?;
    assert_eq!(app.get_wheel_events(), events);
    assert_offsets(&app, [0.0, 0.0, -20.0])?;

    app.set_blocker(false);
    dynamic.set("blocker", Value::Bool(false))?;
    let start = on_face(-1.0, 98.0, 48.0);
    let jitter = on_face(-1.0, 98.0, 44.0);
    let end = on_face(-1.0, 98.0, 4.0);
    let face_scale = (224.0 / 4.2) * 1.62 / 102.0;
    let outer = 44.0 - 8.0 / face_scale - 28.0;
    let touch = PointerContact {
        id: 1,
        primary: true,
        event: PointerEvent {
            is_touch: true,
            button: PointerButton::Primary,
            ..Default::default()
        },
    };
    let middle = PointerContact {
        id: 2,
        event: PointerEvent {
            is_touch: false,
            button: PointerButton::Middle,
            ..touch.event
        },
        ..touch
    };
    for contact in [touch, middle] {
        reset(&mut app)?;
        let _ = inputs.draw()?;
        let allocations = inputs.gpu.scene_draw_stats().item_texture_allocations;
        for view in [&mut *inputs.aot, &mut *inputs.interpreted] {
            assert!(view.press_contact(contact, start, !contact.event.is_touch));
            view.move_contact(contact, jitter);
        }
        let _ = inputs.draw()?;
        assert_offsets(&app, [0.0; 3])?;
        for view in [&mut *inputs.aot, &mut *inputs.interpreted] {
            assert!(view.move_contact(contact, end));
            view.finish_contact(contact, end, false, false);
        }
        let _ = inputs.draw()?;
        assert_offsets(&app, [-28.0, -outer, 0.0])?;
        assert_eq!(
            inputs.gpu.scene_draw_stats().item_texture_allocations,
            allocations
        );
        let later = Instant::now() + Duration::from_millis(25);
        inputs.aot.advance_at(inputs.gpu, later);
        inputs.interpreted.advance_at(inputs.preview_gpu, later);
        assert!(app.get_outer_offset().0 < -outer - 1.0);
        assert!(
            matches!(dynamic.get("outer-offset")?, Value::Length(offset) if offset.0 < -outer - 1.0)
        );
        assert_eq!(app.get_viewport_offset(), Length(0.0));
        assert_eq!(dynamic.get("viewport-offset")?, Value::Length(Length(0.0)));
    }

    // Crossing onto the duplicated material cannot retarget the drag or start a fling.
    reset(&mut app)?;
    let _ = inputs.draw()?;
    let other_face = on_face(1.0, 98.0, 88.0);
    for view in [&mut *inputs.aot, &mut *inputs.interpreted] {
        assert!(view.press_contact(touch, start, false));
        assert!(view.move_contact(touch, end));
        view.move_contact(touch, other_face);
        view.move_contact(touch, start);
        view.finish_contact(touch, start, true, false);
    }
    let later = Instant::now() + Duration::from_millis(25);
    inputs.aot.advance_at(inputs.gpu, later);
    inputs.interpreted.advance_at(inputs.preview_gpu, later);
    assert_offsets(&app, [-28.0, -outer, 0.0])?;
    assert_eq!(app.get_activations(), 0);
    assert_eq!(dynamic.get("activations")?, Value::Int(0));
    reset(&mut app)?;
    let _ = inputs.draw()?;
    for view in [&mut *inputs.aot, &mut *inputs.interpreted] {
        assert!(view.press_contact(touch, start, false));
        view.finish_contact(touch, start, true, false);
    }
    let _ = inputs.draw()?;
    assert_eq!(app.get_activations(), 1);
    assert_eq!(dynamic.get("activations")?, Value::Int(1));
    Ok(())
}

#[test]
fn scene_effect_history_matches_between_backends_and_reuses_two_textures() -> TestResult {
    use effect_history_ui::EffectHistoryDemo;

    const NAME: &str = "examples/puzzle3d/effect_history.xr";
    const BACKGROUND: [u8; 4] = [36, 57, 78, 255];
    const LEFT: u32 = 170;
    const RIGHT: u32 = 310;

    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("EffectHistoryDemo")?;
    let app = EffectHistoryDemo::new();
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
    let mut draw = || -> TestResult<(xrack_assets::Raster, [u64; 2], bool)> {
        let png = aot.render(&mut gpu)?;
        assert!(png == interpreted.render(&mut preview_gpu)?);
        let work = |gpu: &Renderer| {
            [
                gpu.scene_draw_stats().custom_effect_passes,
                gpu.scene_draw_stats().custom_effect_history_allocations,
            ]
        };
        assert_eq!(work(&gpu), work(&preview_gpu));
        assert_eq!(gpu.needs_redraw(), preview_gpu.needs_redraw());
        Ok((
            xrack_assets::decode_png(png)?,
            work(&gpu),
            gpu.needs_redraw(),
        ))
    };
    let pixel = |image: &xrack_assets::Raster, x: u32| -> [u8; 4] {
        let offset = ((121 * image.size[0] + x) * 4) as usize;
        image.rgba[offset..offset + 4]
            .try_into()
            .expect("RGBA texel")
    };
    let mut app = weak.upgrade().ok_or("missing history demo")?;
    let (initial, work, pending) = draw()?;
    assert_eq!(work, [1, 1]);
    assert!(!pending);
    assert_ne!(pixel(&initial, LEFT), BACKGROUND);
    assert_eq!(pixel(&initial, RIGHT), BACKGROUND);
    assert_eq!(
        draw()?.1,
        work,
        "a cached idle view does not advance feedback"
    );

    app.set_object_x(1.4);
    dynamic.set("object-x", Value::Float(1.4))?;
    let (moved, work, _) = draw()?;
    let ghost = pixel(&moved, LEFT)[0];
    assert!(ghost > BACKGROUND[0] + 30);
    assert_ne!(pixel(&moved, RIGHT), BACKGROUND);
    assert_eq!(work, [2, 2]);

    app.set_animate_history(true);
    dynamic.set("animate-history", Value::Bool(true))?;
    let (fade, work, pending) = draw()?;
    assert!(pixel(&fade, LEFT)[0] < ghost);
    assert_eq!(work, [3, 2]);
    assert!(pending);
    let (further, work, pending) = draw()?;
    assert!(pixel(&further, LEFT)[0] < pixel(&fade, LEFT)[0]);
    assert_eq!(work, [4, 2]);
    assert!(pending);

    app.set_animate_history(false);
    app.set_history_revision(1);
    dynamic.set("animate-history", Value::Bool(false))?;
    dynamic.set("history-revision", Value::Int(1))?;
    let (reset, work, pending) = draw()?;
    assert_eq!(pixel(&reset, LEFT), BACKGROUND);
    assert_eq!(work, [5, 3]);
    assert!(!pending);

    app.set_object_x(-1.4);
    dynamic.set("object-x", Value::Float(-1.4))?;
    let (moved, _, _) = draw()?;
    assert_ne!(pixel(&moved, RIGHT), BACKGROUND);
    app.set_view_width(xrack_runtime::Length(440.0));
    dynamic.set("view-width", Value::Length(xrack_runtime::Length(440.0)))?;
    let (resized, work, _) = draw()?;
    assert_eq!(pixel(&resized, RIGHT), BACKGROUND);
    assert_eq!(work, [7, 5]);
    app.set_object_x(1.4);
    dynamic.set("object-x", Value::Float(1.4))?;
    let (moved, work, _) = draw()?;
    assert_ne!(pixel(&moved, 150), BACKGROUND);
    assert_eq!(work, [8, 6]);
    app.set_history_format("rgba8".into());
    dynamic.set("history-format", Value::String("rgba8".into()))?;
    let (converted, work, _) = draw()?;
    assert_eq!(pixel(&converted, 150), BACKGROUND);
    assert_eq!(work, [9, 7]);

    app.set_history_format("rgba32f".into());
    dynamic.set("history-format", Value::String("rgba32f".into()))?;
    let (wide_start, work, _) = draw()?;
    assert_eq!(pixel(&wide_start, 150), BACKGROUND);
    assert_eq!(work, [10, 8]);
    app.set_object_x(-1.4);
    dynamic.set("object-x", Value::Float(-1.4))?;
    let (wide_ghost, work, _) = draw()?;
    assert_eq!(work, [11, 9]);
    let right = 290;
    assert!(pixel(&wide_ghost, right)[0] > BACKGROUND[0]);
    assert!(pixel(&wide_ghost, right)[0] < pixel(&wide_start, right)[0]);
    Ok(())
}

#[test]
fn material_texture_inputs_share_uploads_and_refresh_live_items_in_both_backends() -> TestResult {
    use material_texture_inputs_ui::MaterialTextureInputsDemo;

    const NAME: &str = "examples/puzzle3d/material_texture_inputs.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, inputs) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    for asset in [
        "effects/material_texture_inputs.wgsl",
        "models/channel-swatch.png",
    ] {
        assert!(inputs.iter().any(|path| path.ends_with(asset)), "{asset}");
    }
    let dynamic = program.create("MaterialTextureInputsDemo")?;
    let app = MaterialTextureInputsDemo::new();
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
    let mut draw = || -> TestResult<([[u8; 4]; 3], [u64; 5])> {
        let png = aot.render(&mut gpu)?;
        assert!(png == interpreted.render(&mut preview_gpu)?);
        let work = |gpu: &Renderer| {
            let stats = gpu.scene_draw_stats();
            [
                stats.custom_material_pipeline_builds,
                stats.mesh_vertex_bytes_uploaded,
                stats.scene_image_uploads,
                stats.item_texture_captures,
                stats.item_texture_allocations,
            ]
        };
        assert_eq!(work(&gpu), work(&preview_gpu));
        let raster = xrack_assets::decode_png(png)?;
        let pixels = [84, 240, 396].map(|x| {
            let i = (120 * 480 + x) * 4;
            raster.rgba[i..i + 4].try_into().expect("RGBA texel")
        });
        Ok((pixels, work(&gpu)))
    };
    let near = |actual: [u8; 4], expected: [u8; 4]| {
        assert!(
            actual
                .into_iter()
                .zip(expected)
                .all(|(a, b)| a.abs_diff(b) <= 3),
            "{actual:?} vs {expected:?}",
        );
    };
    let mut app = weak.upgrade().ok_or("missing material texture demo")?;
    let (initial, compiled) = draw()?;
    near(initial[0], [218, 92, 26, 255]);
    near(initial[1], [238, 162, 90, 255]);
    near(initial[2], [64, 160, 208, 255]);
    assert_eq!(compiled[0], 1);
    assert_eq!(compiled[2], 1, "both color spaces share a GPU upload");
    assert_eq!(compiled[3], 1);

    app.set_cool(false);
    dynamic.set("cool", Value::Bool(false))?;
    let (changed, reused) = draw()?;
    assert_eq!(&changed[..2], &initial[..2]);
    near(changed[2], [208, 128, 96, 255]);
    assert_eq!(&reused[..3], &compiled[..3]);
    assert_eq!(reused[3], compiled[3] + 1);
    assert_eq!(reused[4], compiled[4]);

    app.set_file_enabled(false);
    app.set_live_enabled(false);
    dynamic.set("file-enabled", Value::Bool(false))?;
    dynamic.set("live-enabled", Value::Bool(false))?;
    let (disabled, reused) = draw()?;
    assert_eq!(disabled, [disabled[0]; 3]);
    assert_ne!(disabled[0], initial[0]);
    assert_eq!(&reused[..3], &compiled[..3]);
    Ok(())
}

#[test]
fn window_texture_preloads_share_the_render_cache_in_both_backends() -> TestResult {
    use resource_preload_ui::TexturePreloadDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const NAME: &str = "examples/puzzle3d/resource_preload.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("TexturePreloadDemo")?;
    let app = TexturePreloadDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let (mut gpu, mut other) = (
        Renderer::with_device(device.clone())?,
        Renderer::with_device(device)?,
    );
    let mut app = weak.upgrade().ok_or("missing texture preload demo")?;
    app.set_warm_geometry(true);
    dynamic.set("warm-geometry", true.into())?;

    assert!(!app.get_ready());
    assert_eq!(dynamic.get("ready")?, Value::Bool(false));
    assert_eq!(
        aot.render_animated(&mut gpu)?,
        interpreted.render_animated(&mut other)?
    );
    for renderer in [&gpu, &other] {
        let stats = renderer.scene_draw_stats();
        assert_eq!(stats.preloaded_meshes, 1);
        assert_eq!(
            (stats.preloaded_textures, stats.scene_image_uploads),
            (1, 1)
        );
        assert_eq!(stats.viewport_renders, 0);
    }
    assert!(!app.get_ready());
    assert_eq!(dynamic.get("ready")?, Value::Bool(false));

    // Replace the pending generated image before it reaches the upload queue.
    app.set_alternate(true);
    dynamic.set("alternate", true.into())?;
    assert_eq!(
        aot.render_animated(&mut gpu)?,
        interpreted.render_animated(&mut other)?
    );
    for renderer in [&gpu, &other] {
        let stats = renderer.scene_draw_stats();
        assert_eq!((stats.preloaded_meshes, stats.preloaded_textures), (1, 3));
    }
    assert!(!app.get_ready());
    assert_eq!(dynamic.get("ready")?, Value::Bool(false));
    assert_eq!(
        aot.render_animated(&mut gpu)?,
        interpreted.render_animated(&mut other)?
    );
    for renderer in [&gpu, &other] {
        let stats = renderer.scene_draw_stats();
        assert_eq!(
            (stats.preloaded_textures, stats.scene_image_uploads),
            (4, 4)
        );
        assert_eq!(stats.viewport_renders, 0);
    }
    assert!(app.get_ready());
    assert_eq!(dynamic.get("ready")?, Value::Bool(true));

    // Both RGBA resources and the cubemap must use the same allocations as the effects.
    app.set_show_textures(true);
    dynamic.set("show-textures", true.into())?;
    for flat in [false, true] {
        app.set_flat(flat);
        dynamic.set("flat", flat.into())?;
        let rendered = aot.render_animated(&mut gpu)?.to_vec();
        assert_eq!(rendered, interpreted.render_animated(&mut other)?);
        let raster = xrack_assets::decode_png(&rendered)?;
        let center = |x: usize| raster.rgba.as_chunks::<4>().0[82 * 360 + x];
        let [_, green, blue, _] = center(180);
        assert!(green > 120 && blue > 120, "missing generated 2D texture");
        let [red, green, _, _] = center(300);
        assert!(green > red.saturating_add(60), "missing volume texture");
        assert_ne!(center(60), [0x18, 0x25, 0x35, 0xff], "missing file texture");
        assert_eq!(gpu.scene_draw_stats().scene_image_uploads, 4);
        assert_eq!(other.scene_draw_stats().scene_image_uploads, 4);
    }

    assert!(app.get_viewports_ready());
    assert_eq!(dynamic.get("viewports-ready")?, Value::Bool(true));
    for _ in 0..2 {
        assert_eq!(
            aot.render_animated(&mut gpu)?,
            interpreted.render_animated(&mut other)?
        );
    }
    assert!(!gpu.needs_redraw() && !other.needs_redraw());

    app.set_show_textures(false);
    dynamic.set("show-textures", false.into())?;
    app.set_warm(false);
    dynamic.set("warm", false.into())?;
    assert_eq!(
        aot.render_animated(&mut gpu)?,
        interpreted.render_animated(&mut other)?
    );
    assert!(!app.get_ready());
    assert_eq!(dynamic.get("ready")?, Value::Bool(false));

    // The superseded image was never uploaded. Requesting it now uploads once.
    app.set_alternate(false);
    app.set_warm(true);
    dynamic.set("alternate", false.into())?;
    dynamic.set("warm", true.into())?;
    assert_eq!(
        aot.render_animated(&mut gpu)?,
        interpreted.render_animated(&mut other)?
    );
    assert_eq!(gpu.scene_draw_stats().preloaded_textures, 5);
    assert_eq!(other.scene_draw_stats().preloaded_textures, 5);
    assert!(app.get_ready());
    Ok(())
}
