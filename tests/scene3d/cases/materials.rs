use crate::*;

#[test]
fn material_debug_views_use_resolved_channels_and_reuse_scene_resources() -> TestResult {
    use material_debug_ui::MaterialDebugDemo;
    const SOURCE: &str = "examples/puzzle3d/material_debug.xr";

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
    let dynamic = program.create("MaterialDebugDemo")?;
    let app = MaterialDebugDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(xrack_renderer_wgpu::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let (mut gpu, mut preview_gpu) = (
        Renderer::with_device(device.clone())?,
        Renderer::with_device(device)?,
    );
    let mut draw = |mode, effects, reference, glass| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing material debug demo")?;
        app.set_mode(mode);
        app.set_effects(effects);
        app.set_reference(reference);
        app.set_glass(glass);
        for (name, value) in [
            ("mode", Value::Int(mode)),
            ("effects", Value::Bool(effects)),
            ("reference", Value::Bool(reference)),
            ("glass", Value::Bool(glass)),
        ] {
            dynamic.set(name, value)?;
        }
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(
            png == interpreted.render(&mut preview_gpu)?,
            "material diagnostic {mode}"
        );
        let stats = |gpu: &Renderer| {
            let work = gpu.scene_draw_stats();
            [
                gpu.scene_mesh_uploads(),
                gpu.scene_instance_uploads(),
                gpu.scene_shadow_passes(),
                work.scene_capture_passes,
                work.bloom_stages(),
                work.viewport_cache_hits,
                work.scene_image_uploads,
            ]
        };
        assert_eq!(stats(&gpu), stats(&preview_gpu));
        let image = xrack_assets::decode_png(&png)?;
        assert_eq!(image.size, [480, 500]);
        Ok((
            image.rgba.as_chunks::<4>().0[..480 * 250].to_vec(),
            stats(&gpu),
        ))
    };
    let stock = |pixels: &[[u8; 4]]| pixels[480 * 125 + 153];
    let custom = |pixels: &[[u8; 4]]| pixels[480 * 125 + 328];
    let (beauty, work) = draw(0, false, false, false)?;
    let mut views = Vec::new();
    for mode in 1..=12 {
        let (pixels, after) = draw(mode, false, false, false)?;
        assert_eq!(
            after[..4],
            work[..4],
            "switching to material diagnostic {mode}"
        );
        assert_eq!(after[4], 0);
        views.push(pixels);
    }
    let (_, warm) = draw(12, false, false, false)?;
    assert!(warm[5] > work[5]);
    let view = |mode: usize| &views[mode - 1];
    let close = |pixel: [u8; 4], rgb: [u8; 3]| {
        assert!(
            pixel[..3].iter().zip(rgb).all(|(&a, b)| a.abs_diff(b) <= 2),
            "{pixel:?} vs {rgb:?}"
        );
        assert_eq!(pixel[3], 255);
    };
    close(stock(view(1)), [192, 128, 64]);
    close(stock(view(2)), [64; 3]);
    close(stock(view(3)), [0; 3]);
    close(custom(view(3)), [107; 3]); // scene_material overrides metallic.
    close(stock(view(4)), [0; 3]);
    assert!(custom(view(4))[2] > 90);
    assert!(
        view(5)
            .iter()
            .any(|[r, g, b, _]| r == g && g == b && *r < 245)
    );
    close(stock(view(6)), [128, 128, 255]);
    let direction =
        |pixel: [u8; 4]| [pixel[0], pixel[1], pixel[2]].map(|v| f32::from(v) / 127.5 - 1.0);
    let dot = |a: [f32; 3], b: [f32; 3]| a.into_iter().zip(b).map(|(a, b)| a * b).sum::<f32>();
    let t = direction(stock(view(7)));
    let b = direction(stock(view(8)));
    assert!(
        (dot(t, t) - 1.0).abs() < 0.03 && (dot(b, b) - 1.0).abs() < 0.03 && dot(t, b).abs() < 0.03,
        "normal-map basis {t:?}, {b:?}"
    );
    close(stock(view(9)), [56; 3]);
    let linear = |pixel: [u8; 4]| {
        xrack_runtime::scene3d::linear_color(xrack_runtime::Color(u32::from_be_bytes(pixel)))
    };
    let diffuse = linear(stock(view(10)));
    let specular = linear(stock(view(11)));
    assert!(diffuse[0] > 0.1 && specular[0] > 0.0);
    for ((beauty, diffuse), specular) in linear(stock(&beauty))
        .into_iter()
        .zip(diffuse)
        .zip(specular)
    {
        assert!(
            (beauty - diffuse - specular).abs() < 0.012,
            "{beauty} = {diffuse} + {specular}"
        );
    }
    assert!(
        view(12)
            .iter()
            .any(|[r, g, b, _]| r == g && g == b && *r < 100),
        "occluder casts a visible shadow"
    );

    let (color, debug) = draw(1, true, false, false)?;
    assert_eq!(view(1), &color);
    assert_eq!(debug[4], 0, "the debug colors bypass bloom");
    let (_, glow) = draw(0, true, false, false)?;
    assert!(glow[4] > 0);
    let (_, captured) = draw(1, false, true, false)?;
    assert!(captured[3] > 0);
    let (_, retained) = draw(2, false, true, false)?;
    assert_eq!(
        retained[3], captured[3],
        "named lit captures ignore viewport diagnostics"
    );
    let (glass, _) = draw(1, false, false, true)?;
    assert_eq!(stock(&glass), stock(view(1))); // Away from the translucent card.
    let pixel = 480 * 158 + 153;
    let [r, _, b, a] = glass[pixel];
    let [plain_red, _, plain_blue, _] = view(1)[pixel];
    assert!(
        r + 20 < plain_red && r > 42 && b > plain_blue + 20 && b < 224 && a == 255,
        "the translucent blue material blends over the stock base color: {:?}",
        glass[pixel],
    );
    let mut app = weak.upgrade().ok_or("missing independent maps demo")?;
    app.set_use_packed_map(true);
    dynamic.set("use-packed-map", Value::Bool(true))?;
    let (packed_roughness, _) = draw(2, false, false, false)?;
    let (packed_metalness, packed) = draw(3, false, false, false)?;
    close(stock(&packed_roughness), [80; 3]);
    close(stock(&packed_metalness), [64; 3]);

    app.set_use_metalness_map(true);
    dynamic.set("use-metalness-map", Value::Bool(true))?;
    let (one_metal, metal) = draw(3, false, false, false)?;
    let (still_packed, _) = draw(2, false, false, false)?;
    let sides = |pixels: &[[u8; 4]]| [119, 185].map(|x| pixels[480 * 125 + x]);
    for (actual, value) in sides(&one_metal).into_iter().zip([77, 179]) {
        close(actual, [value; 3]);
    }
    close(stock(&still_packed), [80; 3]);
    assert_eq!(metal[..3], packed[..3]);
    assert_eq!(metal[6], packed[6] + 1);

    app.set_use_roughness_map(true);
    dynamic.set("use-roughness-map", Value::Bool(true))?;
    let (roughness, both) = draw(2, false, false, false)?;
    close(stock(&roughness), [112; 3]);
    assert_eq!(both[..3], packed[..3]);
    assert_eq!(both[6], metal[6] + 1);

    app.set_metalness_offset(0.5);
    dynamic.set("metalness-offset", Value::Float(0.5))?;
    let (shifted, shifted_work) = draw(3, false, false, false)?;
    assert_eq!(
        sides(&shifted),
        [sides(&one_metal)[1], sides(&one_metal)[0]]
    );
    let (still_roughness, _) = draw(2, false, false, false)?;
    assert_eq!(stock(&still_roughness), stock(&roughness));
    assert_eq!(shifted_work[..3], both[..3]);
    assert_eq!(shifted_work[6], both[6]);

    app.set_metalness_offset(0.0);
    dynamic.set("metalness-offset", Value::Float(0.0))?;
    app.set_second_metalness_uv(true);
    dynamic.set("second-metalness-uv", Value::Bool(true))?;
    let (uv1, work_uv1) = draw(3, false, false, false)?;
    assert_eq!(sides(&uv1), [sides(&one_metal)[0]; 2]);
    assert_eq!(work_uv1[6], both[6]);

    app.set_metalness_channel("r".into());
    dynamic.set("metalness-channel", Value::String("r".into()))?;
    let (red, red_work) = draw(3, false, false, false)?;
    close(stock(&red), [51; 3]);
    app.set_metalness_channel("b".into());
    dynamic.set("metalness-channel", Value::String("b".into()))?;
    let (back_to_blue, blue_work) = draw(3, false, false, false)?;
    assert_eq!(sides(&back_to_blue), sides(&uv1));
    assert_eq!(red_work[6], both[6] + 1);
    assert_eq!(blue_work[6], red_work[6]);

    app.set_roughness_channel("r".into());
    dynamic.set("roughness-channel", Value::String("r".into()))?;
    let (red_roughness, _) = draw(2, false, false, false)?;
    close(stock(&red_roughness), [16; 3]);
    app.set_roughness_channel("g".into());
    dynamic.set("roughness-channel", Value::String("g".into()))?;
    app.set_use_metalness_map(false);
    dynamic.set("use-metalness-map", Value::Bool(false))?;
    app.set_use_roughness_map(false);
    dynamic.set("use-roughness-map", Value::Bool(false))?;
    let (restored_roughness, _) = draw(2, false, false, false)?;
    let (restored_metalness, restored) = draw(3, false, false, false)?;
    close(stock(&restored_roughness), [80; 3]);
    close(stock(&restored_metalness), [64; 3]);
    assert_eq!(restored[..3], packed[..3]);
    app.set_reflection_sky(true);
    dynamic.set("reflection-sky", Value::Bool(true))?;
    let (world_specular, world) = draw(11, false, false, false)?;
    let (world_diffuse, _) = draw(10, false, false, false)?;

    app.set_material_reflection(true);
    dynamic.set("material-reflection", Value::Bool(true))?;
    let (mapped, mapped_work) = draw(11, false, false, false)?;
    let (mapped_diffuse, _) = draw(10, false, false, false)?;
    assert_ne!(stock(&world_specular), stock(&mapped));
    assert_eq!(custom(&world_specular), custom(&mapped));
    assert_eq!(stock(&world_diffuse), stock(&mapped_diffuse));
    assert_eq!(mapped_work[..3], world[..3]);

    app.set_reflection_offset(0.375);
    dynamic.set("reflection-offset", Value::Float(0.375))?;
    let (rotated, rotated_work) = draw(11, false, false, false)?;
    assert_ne!(stock(&rotated), stock(&mapped));
    assert_eq!(custom(&rotated), custom(&mapped));
    assert_eq!(rotated_work[..3], mapped_work[..3]);
    assert_eq!(rotated_work[6], mapped_work[6]);

    app.set_reflection_item("studio-swatch".into());
    dynamic.set("reflection-item", Value::String("studio-swatch".into()))?;
    let (warm, live_work) = draw(11, false, false, false)?;
    assert_ne!(stock(&warm), stock(&rotated));
    app.set_warm_reflection(false);
    dynamic.set("warm-reflection", Value::Bool(false))?;
    let (cool, cool_work) = draw(11, false, false, false)?;
    assert_ne!(stock(&warm), stock(&cool));
    assert_eq!(custom(&warm), custom(&cool));
    assert_eq!(cool_work[..3], live_work[..3]);
    assert_eq!(cool_work[6], live_work[6]);

    app.set_reflection_item("missing-source".into());
    dynamic.set("reflection-item", Value::String("missing-source".into()))?;
    let (fallback, _) = draw(11, false, false, false)?;
    assert_eq!(stock(&fallback), stock(&rotated));
    app.set_use_packed_map(false);
    dynamic.set("use-packed-map", Value::Bool(false))?;
    let (neutral, neutral_work) = draw(9, false, false, false)?;
    close(stock(&neutral), [56; 3]);
    let set_tint = |app: &mut MaterialDebugDemo, tint| -> TestResult {
        app.set_specular_tint(tint);
        dynamic.set("specular-tint", Value::Float(tint))?;
        Ok(())
    };
    let srgb = |value: f32| {
        let encoded = if value <= 0.0031308 {
            value * 12.92
        } else {
            1.055 * value.powf(1.0 / 2.4) - 0.055
        };
        (encoded * 255.0).round() as u8
    };
    let albedo = xrack_runtime::scene3d::linear_color(xrack_runtime::Color(0xc08040ff));
    for tint in [0.5, 1.0, 2.0] {
        set_tint(&mut app, tint)?;
        let (f0, work) = draw(9, false, false, false)?;
        let tint = tint.min(1.0) as f32;
        close(
            stock(&f0),
            albedo.map(|base| srgb(0.04 * (1.0 - tint + tint * base))),
        );
        assert_eq!(work[..3], neutral_work[..3]);
        assert_eq!(work[6], neutral_work[6]);
    }

    app.set_base_metalness(1.0);
    dynamic.set("base-metalness", Value::Float(1.0))?;
    let (tinted_metal, _) = draw(9, false, false, false)?;
    set_tint(&mut app, 0.0)?;
    let (neutral_metal, _) = draw(9, false, false, false)?;
    assert_eq!(stock(&tinted_metal), stock(&neutral_metal));

    let emission = xrack_runtime::scene3d::Vector3D::new(0.75, -0.25, 0.25);
    app.set_emissive_factor(emission);
    dynamic.set("emissive-factor", Value::Vector3D(emission))?;
    let (glow, same_resources) = draw(4, false, false, false)?;
    close(stock(&glow), [srgb(0.75), 0, srgb(0.25)]);
    app.set_emission_strength(0.5);
    dynamic.set("emission-strength", Value::Float(0.5))?;
    let (dimmer, work) = draw(4, false, false, false)?;
    close(stock(&dimmer), [srgb(0.375), 0, srgb(0.125)]);
    assert_eq!(same_resources[..3], work[..3]);
    assert_eq!(same_resources[6], work[6]);

    app.set_base_metalness(0.0);
    dynamic.set("base-metalness", Value::Float(0.0))?;
    let (bare, bare_work) = draw(9, false, false, false)?;
    let (bare_lit, _) = draw(11, false, false, false)?;
    app.set_film_strength(1.0);
    dynamic.set("film-strength", Value::Float(1.0))?;
    app.set_film_thickness(0.0);
    dynamic.set("film-thickness", Value::Float(0.0))?;
    let (zero, _) = draw(9, false, false, false)?;
    assert_eq!(stock(&bare), stock(&zero));
    app.set_film_thickness(400.0);
    dynamic.set("film-thickness", Value::Float(400.0))?;
    let (thick, thick_work) = draw(9, false, false, false)?;
    let (film_lit, _) = draw(11, false, false, false)?;
    assert_ne!(stock(&bare), stock(&thick));
    assert_ne!(stock(&bare_lit), stock(&film_lit));
    assert_eq!(thick_work[..3], bare_work[..3]);
    assert_eq!(thick_work[6], bare_work[6]);
    app.set_film_thickness(100.0);
    dynamic.set("film-thickness", Value::Float(100.0))?;
    let (thin, _) = draw(9, false, false, false)?;
    assert_ne!(stock(&thick), stock(&thin));
    app.set_film_ior(1.6);
    dynamic.set("film-ior", Value::Float(1.6))?;
    let (changed_ior, _) = draw(9, false, false, false)?;
    assert_ne!(stock(&thin), stock(&changed_ior));

    app.set_film_ior(1.3);
    dynamic.set("film-ior", Value::Float(1.3))?;
    app.set_film_thickness(400.0);
    dynamic.set("film-thickness", Value::Float(400.0))?;
    app.set_film_maps(true);
    dynamic.set("film-maps", Value::Bool(true))?;
    let (mapped_film, mapped_work) = draw(9, false, false, false)?;
    assert_eq!(sides(&mapped_film), [sides(&bare)[0], sides(&thick)[1]]);
    app.set_film_thickness(200.0);
    dynamic.set("film-thickness", Value::Float(200.0))?;
    let (mapped_thinner, mapped_thinner_work) = draw(9, false, false, false)?;
    assert_ne!(sides(&mapped_thinner)[1], sides(&mapped_film)[1]);
    assert_eq!(mapped_work[..3], mapped_thinner_work[..3]);
    assert_eq!(mapped_work[6], mapped_thinner_work[6]);
    app.set_film_thickness_channel("b".into());
    dynamic.set("film-thickness-channel", Value::String("b".into()))?;
    let (blue_thickness, _) = draw(9, false, false, false)?;
    assert_eq!(sides(&blue_thickness), [sides(&bare)[0], sides(&thin)[1]]);

    app.set_film_strength(0.0);
    dynamic.set("film-strength", Value::Float(0.0))?;
    app.set_film_imported(true);
    dynamic.set("film-imported", Value::Bool(true))?;
    let (imported, _) = draw(9, false, false, false)?;
    assert_eq!(sides(&imported), sides(&blue_thickness));
    for preview in [&aot, &interpreted] {
        let Some(xrack_runtime::PropertyRef::SceneObjects(scene)) =
            inspect(preview)?.0.properties.get("model")
        else {
            return Err("missing material debug scene".into());
        };
        let film = scene
            .objects()
            .iter()
            .find(|object| object.id == "stock")
            .and_then(|object| object.mesh.materials().first())
            .and_then(|material| material.pbr.as_ref())
            .and_then(|pbr| pbr.iridescence.as_ref())
            .ok_or("missing imported thin film")?;
        assert_eq!(
            (film.factor, film.ior, film.thickness_nm),
            (1.0, 1.3, [400.0, 100.0])
        );
        assert!(film.factor_texture.is_some() && film.thickness_texture.is_some());
    }
    Ok(())
}

#[test]
fn viewport_wireframe_preserves_materials_and_reuses_geometry() -> TestResult {
    use material_debug_ui::MaterialDebugDemo;

    const SOURCE: &str = "examples/puzzle3d/material_debug.xr";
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
    let dynamic = program.create("MaterialDebugDemo")?;
    let app = MaterialDebugDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(xrack_renderer_wgpu::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut draw = |mode, wireframe, reference, effects| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing material debug demo")?;
        app.set_mode(mode);
        app.set_wireframe(wireframe);
        app.set_reference(reference);
        app.set_effects(effects);
        for (name, value) in [
            ("mode", Value::Int(mode)),
            ("wireframe", Value::Bool(wireframe)),
            ("reference", Value::Bool(reference)),
            ("effects", Value::Bool(effects)),
        ] {
            dynamic.set(name, value)?;
        }
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(
            png == interpreted.render(&mut preview_gpu)?,
            "viewport raster mode {wireframe}, material channel {mode}"
        );
        let image = xrack_assets::decode_png(&png)?;
        let counters = |gpu: &Renderer| {
            let stats = gpu.scene_draw_stats();
            [
                stats.mesh_vertex_bytes_uploaded,
                stats.mesh_index_bytes_uploaded,
                stats.mesh_wireframe_uploads,
                gpu.scene_instance_uploads(),
                gpu.scene_shadow_passes(),
                stats.occlusion_depth_draws,
                stats.scene_capture_passes,
                stats.motion_vector_draws,
            ]
        };
        let work = counters(&gpu);
        assert_eq!(work, counters(&preview_gpu));
        Ok((image.rgba.as_chunks::<4>().0[..480 * 250].to_vec(), work))
    };
    let count_color = |pixels: &[[u8; 4]], expected: [u8; 3]| {
        (72..184)
            .flat_map(|y| (103..203).map(move |x| pixels[480 * y + x]))
            .filter(|pixel| {
                pixel[..3]
                    .iter()
                    .zip(expected)
                    .all(|(&a, b)| a.abs_diff(b) <= 2)
            })
            .count()
    };

    let (solid, filled) = draw(1, false, false, false)?;
    let (line, edges) = draw(1, true, false, false)?;
    let base_color = [192, 128, 64];
    let solid_coverage = count_color(&solid, base_color);
    let line_coverage = count_color(&line, base_color);
    assert!(
        solid_coverage > 7000 && (40..solid_coverage / 6).contains(&line_coverage),
        "filled material pixels {solid_coverage}, wireframe pixels {line_coverage}"
    );
    assert_eq!(
        edges[3..7],
        filled[3..7],
        "only the viewport switches raster mode"
    );
    assert_eq!(edges[1], filled[1]);
    if std::env::var_os("XRACK_FORCE_SHADER_WIREFRAME").is_some_and(|value| value == "1") {
        assert!(
            edges[2] > filled[2] && edges[0] > filled[0],
            "{filled:?} -> {edges:?}"
        );
    } else if edges[2] == filled[2] {
        assert_eq!(edges[0], filled[0], "native lines reuse vertex buffers");
    }
    assert_eq!(draw(1, true, false, false)?.1, edges);
    let (normals, channels) = draw(6, true, false, false)?;
    assert!(count_color(&normals, [128, 128, 255]) >= 40);
    assert_eq!(channels, edges);
    let (restored, reused) = draw(1, false, false, false)?;
    assert_eq!(restored, solid);
    assert_eq!(reused, edges);

    let (_, captured) = draw(1, false, true, false)?;
    assert!(captured[6] > reused[6]);
    let (_, retained) = draw(1, true, true, false)?;
    assert_eq!(
        retained[6], captured[6],
        "the named color capture stays filled"
    );
    let (_, temporal) = draw(0, true, false, true)?;
    let (_, next) = draw(0, true, false, true)?;
    assert!(
        temporal[7] > 0 && next[7] > temporal[7],
        "motion samples rasterize lines"
    );
    assert_eq!(
        next[..4],
        edges[..4],
        "motion samples reuse both vertex streams"
    );
    Ok(())
}

#[test]
fn ordinary_material_maps_choose_native_or_portable_anisotropy_without_uploads() -> TestResult {
    use material_map_anisotropy_ui::MaterialMapAnisotropyDemo;

    const PATH: &str = "examples/puzzle3d/material_map_anisotropy.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(PATH)?, PATH, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, PATH, None)?;
    let dynamic = program.create("MaterialMapAnisotropyDemo")?;
    let app = MaterialMapAnisotropyDemo::new();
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
    let native = gpu
        .adapter
        .get_downlevel_capabilities()
        .flags
        .contains(wgpu::DownlevelFlags::ANISOTROPIC_FILTERING);
    let mut frame = || -> TestResult<([[u8; 4]; 2], [u64; 4])> {
        let png = aot.render(&mut gpu)?;
        assert!(png == interpreted.render(&mut interpreter_gpu)?);
        let image = xrack_assets::decode_png(png)?;
        let pixels = [64, 192].map(|x| {
            let offset = (256 * 64 + x) * 4;
            std::array::from_fn(|channel| image.rgba[offset + channel])
        });
        let counts = |gpu: &Renderer| {
            let stats = gpu.scene_draw_stats();
            [
                stats.scene_image_uploads,
                stats.material_mip_levels_uploaded,
                stats.material_anisotropic_samplers,
                stats.custom_material_pipeline_builds,
            ]
        };
        let work = counts(&gpu);
        assert_eq!(work, counts(&interpreter_gpu));
        Ok((pixels, work))
    };

    let (isotropic, uploaded) = frame()?;
    for pixel in isotropic {
        assert!(
            pixel[0].abs_diff(188) <= 4 && pixel[2].abs_diff(188) <= 4,
            "{pixel:?}"
        );
    }
    assert_eq!(uploaded, [1, 8, 0, 0]);
    let mut app = weak.upgrade().ok_or("missing anisotropic map demo")?;
    app.set_max_anisotropy(16);
    dynamic.set("max-anisotropy", 16i64.into())?;
    let (filtered, native_work) = frame()?;
    let retains_detail = |pixels: [[u8; 4]; 2]| {
        assert!(pixels[0][0] > 245 && pixels[0][2] < 12, "{pixels:?}");
        assert!(pixels[1][2] > 245 && pixels[1][0] < 12, "{pixels:?}");
    };
    retains_detail(filtered);
    assert_eq!(native_work, [1, 8, u64::from(native), 0]);
    assert_eq!(frame()?, (filtered, native_work));

    app.set_nearest(true);
    dynamic.set("nearest", true.into())?;
    let (portable, fallback_work) = frame()?;
    retains_detail(portable);
    assert_eq!(fallback_work, native_work);

    app.set_nearest(false);
    dynamic.set("nearest", false.into())?;
    assert_eq!(frame()?, (filtered, native_work));
    Ok(())
}

#[test]
fn capture_shader_constants_specialize_material_and_augment_per_stage() -> TestResult {
    use capture_data_outputs_ui::CaptureShaderConstantsDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const SOURCE: &str = "examples/puzzle3d/capture_data_outputs.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let dynamic = program.create("CaptureShaderConstantsDemo")?;
    let native = CaptureShaderConstantsDemo::new();
    let weak = native.as_weak();
    let mut aot = PreviewScene::new(Box::new(native));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut app = weak
        .upgrade()
        .ok_or("missing capture shader constants demo")?;
    let mut frame = || -> TestResult<_> {
        let png = aot.render(&mut gpu)?;
        assert_eq!(png, interpreted.render(&mut other)?);
        let image = xrack_assets::decode_png(png)?;
        let pixels: [[u8; 4]; 3] = [65, 167, 206].map(|x| {
            let offset = (image.size[0] as usize * 55 + x) * 4;
            std::array::from_fn(|channel| image.rgba[offset + channel])
        });
        let counters = |renderer: &Renderer| {
            let stats = renderer.scene_draw_stats();
            [
                stats.scene_capture_passes,
                stats.scene_capture_mrt_passes,
                stats.custom_material_pipeline_builds,
                stats.material_depth_prepass_draws,
            ]
        };
        let work = counters(&gpu);
        assert_eq!(work, counters(&other));
        Ok((pixels, work))
    };

    let (first, mrt) = frame()?;
    assert_eq!(
        first,
        [[137, 137, 99, 255], [137, 225, 188, 255], [0, 0, 0, 255]]
    );
    assert!(mrt[1] > 0, "initial pass uses MRT");
    assert_eq!(frame()?, (first, mrt));

    app.set_brighter(true);
    dynamic.set("brighter", true.into())?;
    let (brighter, _) = frame()?;
    assert_eq!(
        brighter,
        [[225, 137, 99, 255], [225, 225, 188, 255], first[2]]
    );

    app.set_shifted(true);
    dynamic.set("shifted", true.into())?;
    let (shifted, merged) = frame()?;
    assert_eq!(shifted, [brighter[0], brighter[1], brighter[1]]);
    assert!(merged[1] > mrt[1]);
    assert_eq!(frame()?, (shifted, merged));

    app.set_combine(false);
    dynamic.set("combine", false.into())?;
    let (separate, split) = frame()?;
    assert_eq!(separate, shifted);
    assert_eq!(split[1], merged[1]);
    assert!(
        split[3] > merged[3],
        "separate pass uses specialized vertex depth prepass"
    );
    assert_eq!(frame()?, (separate, split));

    app.set_combine(true);
    app.set_brighter(false);
    app.set_shifted(false);
    dynamic.set("combine", true.into())?;
    dynamic.set("brighter", false.into())?;
    dynamic.set("shifted", false.into())?;
    let (restored, reused) = frame()?;
    assert_eq!(restored, first);
    assert!(reused[1] > split[1]);
    assert_eq!(reused[2], split[2], "restore reuses specialized pipelines");
    Ok(())
}

#[test]
fn follower_uses_source_surface_and_world_birth_direction_in_both_backends() -> TestResult {
    use particle_trails_ui::ParticleSurfaceFollowDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const NAME: &str = "examples/puzzle3d/particle_trails.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ParticleSurfaceFollowDemo")?;
    let app = ParticleSurfaceFollowDemo::new();
    let weak = app.as_weak();
    let mut generated = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let (mut gpu, mut other) = (
        Renderer::with_device(device.clone())?,
        Renderer::with_device(device)?,
    );
    let mut app = weak.upgrade().ok_or("missing surface follower demo")?;

    #[derive(Clone, Copy)]
    struct State {
        time: f64,
        direction: &'static str,
        event: &'static str,
        placement: i64,
        style: i64,
        has_surface: bool,
        own_surface: bool,
        source_moving: bool,
        stream: bool,
    }
    let base = State {
        time: 0.65,
        direction: "surface-normal",
        event: "birth",
        placement: 0,
        style: 0,
        has_surface: true,
        own_surface: false,
        source_moving: true,
        stream: false,
    };
    let mut render = |state: State| -> TestResult<_> {
        app.set_time(state.time);
        app.set_direction(state.direction.into());
        app.set_event(state.event.into());
        app.set_placement(state.placement);
        app.set_style(state.style);
        app.set_has_surface(state.has_surface);
        app.set_own_surface(state.own_surface);
        app.set_source_moving(state.source_moving);
        app.set_stream(state.stream);
        app.set_show_source(false);
        for (key, value) in [
            ("time", Value::Float(state.time)),
            ("direction", Value::String(state.direction.into())),
            ("event", Value::String(state.event.into())),
            ("placement", Value::Int(state.placement)),
            ("style", Value::Int(state.style)),
            ("has-surface", Value::Bool(state.has_surface)),
            ("own-surface", Value::Bool(state.own_surface)),
            ("source-moving", Value::Bool(state.source_moving)),
            ("stream", Value::Bool(state.stream)),
            ("show-source", Value::Bool(false)),
        ] {
            dynamic.set(key, value)?;
        }
        let before = gpu.scene_draw_stats();
        let png = generated.render(&mut gpu)?.to_vec();
        assert!(
            png == interpreted.render(&mut other)?,
            "AOT and interpreter images differ"
        );
        let after = gpu.scene_draw_stats();
        let raster = xrack_assets::decode_png(&png)?;
        let mut low = [640, 320];
        let mut high = [0, 0];
        for (i, p) in raster.rgba.as_chunks::<4>().0[..640 * 320]
            .iter()
            .enumerate()
        {
            if p[0] < 145 && p[1] > 140 && p[2] > 145 {
                let xy = [i % 640, i / 640];
                for axis in 0..2 {
                    low[axis] = low[axis].min(xy[axis]);
                    high[axis] = high[axis].max(xy[axis]);
                }
            }
        }
        let midpoint =
            (low[0] <= high[0]).then(|| std::array::from_fn::<_, 2, _>(|i| (low[i] + high[i]) / 2));
        Ok((
            midpoint,
            raster.rgba,
            after.particle_instances - before.particle_instances,
            after.particle_model_instances - before.particle_model_instances,
            after.particle_trail_dispatches - before.particle_trail_dispatches,
        ))
    };

    let (normal, normal_frame, count, _, _) = render(base)?;
    assert_eq!(count, 1);
    let [x, y] = normal.ok_or("missing surface follower")?;
    assert!(x.abs_diff(220) < 12 && y.abs_diff(82) < 6, "{normal:?}");
    let reflect = State {
        direction: "surface-reflected",
        ..base
    };
    let [rx, ry] = render(reflect)?.0.ok_or("missing reflected follower")?;
    assert!(
        rx > x + 62 && ry.abs_diff(125) < 6,
        "reflected ({rx}, {ry})"
    );
    let inherited = State {
        source_moving: false,
        ..reflect
    };
    assert_eq!(
        render(inherited)?.0,
        normal,
        "zero source velocity uses the child's incidence"
    );
    let independent = State {
        direction: "vector",
        ..base
    };
    let [_, down] = render(independent)?
        .0
        .ok_or("missing independent follower")?;
    assert!(down.abs_diff(238) < 6);
    let fallback = State {
        has_surface: false,
        ..reflect
    };
    assert_eq!(
        render(fallback)?.0,
        render(State {
            has_surface: false,
            ..independent
        })?
        .0
    );
    let [_, own_y] = render(State {
        own_surface: true,
        ..base
    })?
    .0
    .ok_or("missing child shape")?;
    assert!(own_y.abs_diff(160) < 13, "child shape must take precedence");

    for placement in [1, 3] {
        let [side, _] = render(State { placement, ..base })?
            .0
            .ok_or("missing rotated follower")?;
        assert!(side.abs_diff(398) < 11, "placement {placement}, x={side}");
    }
    let mirrored = render(State {
        placement: 2,
        ..base
    })?
    .0
    .ok_or("missing mirrored follower")?;
    assert!(mirrored[1] > 232);
    let death = render(State {
        event: "death",
        time: 1.9,
        ..reflect
    })?
    .0
    .ok_or("missing death follower")?;
    assert!(
        death[0] > rx + 110 && death[1] > ry + 76,
        "death position {death:?}"
    );

    let (_, _, many, _, _) = render(State {
        stream: true,
        ..reflect
    })?;
    assert!(many > count);
    let (trail, _, _, _, dispatch) = render(State {
        style: 1,
        ..reflect
    })?;
    assert!(trail.is_some_and(|p| p[0] > x + 40) && dispatch > 0);
    let (model, _, _, instances, _) = render(State {
        style: 2,
        ..reflect
    })?;
    assert!(model.is_some_and(|p| p[0].abs_diff(rx) < 4) && instances == 1);
    assert!(
        render(base)?.1 == normal_frame,
        "rewinding restores the same world-space directions"
    );
    Ok(())
}

#[test]
fn source_material_slots_isolate_color_and_picking_in_both_backends() -> TestResult {
    use material_slots_ui::MaterialSlotsDemo;

    const NAME: &str = "examples/puzzle3d/material_slots.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("MaterialSlotsDemo")?;
    let app = MaterialSlotsDemo::new();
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
    struct Frame {
        patches: [Vec<[u8; 4]>; 3],
        picked: String,
        uploads: [u64; 3],
        mesh_resources: [u64; 2],
        body_opacity: f32,
        blend_parts: usize,
    }
    let mut render = |target: &str, warm, cutout, accent, implicit| -> TestResult<Frame> {
        let mut app = weak.upgrade().ok_or("missing material slot demo")?;
        app.set_target(target.into());
        app.set_warm(warm);
        app.set_cutout(cutout);
        app.set_accent(accent);
        app.set_implicit_style(implicit);
        for (name, value) in [
            ("target", Value::String(target.into())),
            ("warm", Value::Bool(warm)),
            ("cutout", Value::Bool(cutout)),
            ("accent", Value::Bool(accent)),
            ("implicit-style", Value::Bool(implicit)),
        ] {
            dynamic.set(name, value)?;
        }
        let png = aot.render(&mut gpu)?.to_vec();
        assert_eq!(png, interpreted.render(&mut preview_gpu)?);
        let picked = app.get_body_hit();
        assert_eq!(dynamic.get("body-hit")?, Value::String(picked.clone()));
        let (view, _) = inspect(&aot)?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(scene)) = view.properties.get("model")
        else {
            return Err("missing slot scene".into());
        };
        let surface = scene
            .iter()
            .find(|object| object.id == "model")
            .ok_or("missing glTF surface")?;
        let slots = surface.mesh.material_slots();
        assert_eq!(
            slots
                .iter()
                .map(|slot| slot.source_index)
                .collect::<Vec<_>>(),
            [Some(2), Some(0), None]
        );
        assert_eq!(slots[0].name.as_deref(), Some("Body finish"));
        assert_eq!(slots[1].name.as_deref(), Some("Trim"));
        let body = surface.mesh.parts().first().ok_or("missing body part")?;
        let body_opacity = surface.mesh.materials()[body.material].opacity;
        let blend_parts = surface.mesh.blended_parts().len();

        let raster = xrack_assets::decode_png(&png)?;
        let pixels = raster.rgba.as_chunks::<4>().0;
        let patches = [183, 317, 451].map(|x| {
            (145..179)
                .flat_map(|y| pixels[y * 634 + x - 17..y * 634 + x + 17].iter().copied())
                .collect()
        });
        Ok(Frame {
            patches,
            picked,
            body_opacity,
            blend_parts,
            uploads: [
                gpu.scene_mesh_uploads(),
                gpu.scene_instance_uploads(),
                gpu.scene_shadow_passes(),
            ],
            mesh_resources: [
                gpu.scene_draw_stats().mesh_vertex_bytes_uploaded,
                gpu.scene_draw_stats().scene_image_uploads,
            ],
        })
    };

    let warm = render("Body finish", true, false, true, true)?;
    let cool = render("Body finish", false, false, true, true)?;
    assert_ne!(warm.patches[0], cool.patches[0]);
    assert_eq!(warm.patches[1..], cool.patches[1..]);
    assert_eq!(warm.uploads, cool.uploads);
    assert_eq!(cool.picked, "model");

    let by_index = render("#2", false, false, true, true)?;
    assert_eq!(cool.patches, by_index.patches);
    assert_eq!(cool.uploads, by_index.uploads);
    let unused = render("#1", false, false, true, true)?;
    assert_ne!(unused.patches[0], by_index.patches[0]);
    assert_eq!(unused.patches[1..], by_index.patches[1..]);

    let trim = render("#2", false, false, false, true)?;
    assert_ne!(trim.patches[1], by_index.patches[1]);
    assert_eq!(trim.patches[0], by_index.patches[0]);
    assert_eq!(trim.patches[2], by_index.patches[2]);
    let unstyled_default = render("#2", false, false, true, false)?;
    assert_ne!(unstyled_default.patches[2], by_index.patches[2]);
    assert_eq!(unstyled_default.patches[..2], by_index.patches[..2]);

    let mask = render("#2", false, true, true, true)?;
    assert_eq!(mask.picked, "wall");
    assert_ne!(mask.patches[0], by_index.patches[0]);
    assert_eq!(mask.patches[1..], by_index.patches[1..]);
    assert_eq!(mask.uploads[..2], by_index.uploads[..2]);
    assert!(mask.uploads[2] > by_index.uploads[2]);

    let mut app = weak.upgrade().ok_or("missing material slot demo")?;
    let set_opacity = |app: &mut MaterialSlotsDemo, body: f64, model: f64| -> TestResult {
        app.set_body_opacity(body);
        app.set_model_opacity(model);
        dynamic.set("body-opacity", Value::Float(body))?;
        dynamic.set("model-opacity", Value::Float(model))?;
        Ok(())
    };
    app.set_mask_alpha(0.75);
    dynamic.set("mask-alpha", Value::Float(0.75))?;
    let solid = render("#2", false, true, true, true)?;
    assert_eq!(solid.picked, "model");
    set_opacity(&mut app, 0.5, 1.0)?;
    let half = render("#2", false, true, true, true)?;
    assert_eq!(half.picked, "model");
    assert_eq!(half.body_opacity, 0.5);
    assert_eq!(half.blend_parts, 1);
    assert_ne!(half.patches[0], solid.patches[0]);
    assert_eq!(half.patches[1..], solid.patches[1..]);
    assert!(
        half.uploads[2] > solid.uploads[2],
        "the body leaves the default shadow pass"
    );
    set_opacity(&mut app, 0.25, 1.0)?;
    let quarter = render("#2", false, true, true, true)?;
    assert_eq!(
        quarter.picked, "model",
        "slot opacity leaves the base mask threshold intact"
    );
    assert_ne!(quarter.patches[0], half.patches[0]);
    assert_eq!(quarter.patches[1..], solid.patches[1..]);
    assert_eq!(quarter.mesh_resources, solid.mesh_resources);
    assert_eq!(quarter.uploads[2], half.uploads[2]);

    set_opacity(&mut app, 0.5, 0.5)?;
    let multiplied = render("#2", false, true, true, true)?;
    assert_eq!(multiplied.patches[0], quarter.patches[0]);
    assert_ne!(multiplied.patches[1..], quarter.patches[1..]);
    set_opacity(&mut app, 0.0, 1.0)?;
    let hidden = render("#2", false, true, true, true)?;
    assert_eq!(hidden.picked, "wall");
    assert_eq!(hidden.blend_parts, 0);
    assert_eq!(hidden.patches, mask.patches);
    assert_eq!(hidden.mesh_resources, solid.mesh_resources);
    Ok(())
}

#[test]
fn authored_pbr_materials_share_geometry_and_match_the_interpreter() -> TestResult {
    use authored_material_ui::AuthoredMaterialDemo;
    use xrack_renderer_wgpu::SceneDrawStats;

    const NAME: &str = "examples/puzzle3d/authored_material.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("AuthoredMaterialDemo")?;
    let app = AuthoredMaterialDemo::new();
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
    struct Frame {
        viewport: Vec<u8>,
        picked: String,
        uploads: [u64; 3],
        draw: SceneDrawStats,
        atlas: Mesh3D,
    }
    let mut draw =
        |roughness: f64, metalness: f64, mode: &str, enabled: bool| -> TestResult<Frame> {
            let mut app = weak.upgrade().ok_or("missing material demo")?;
            app.set_roughness(roughness);
            app.set_metalness(metalness);
            app.set_mode(mode.into());
            app.set_style_import(enabled);
            for (key, value) in [
                ("roughness", Value::Float(roughness)),
                ("metalness", Value::Float(metalness)),
                ("mode", Value::String(mode.into())),
                ("style-import", Value::Bool(enabled)),
            ] {
                dynamic.set(key, value)?;
            }
            let png = aot.render(&mut gpu)?.to_vec();
            assert_eq!(png, interpreted.render(&mut preview_gpu)?);
            let picked = app.get_picked().to_string();
            assert_eq!(dynamic.get("picked")?, Value::String(picked.clone()));
            let (viewport, _) = inspect(&aot)?;
            let Some(xrack_runtime::PropertyRef::SceneObjects(model)) =
                viewport.properties.get("model")
            else {
                return Err("missing material scene".into());
            };
            let atlas = model
                .iter()
                .find(|object| {
                    object.id == "atlas"
                        && object
                            .mesh
                            .materials()
                            .iter()
                            .any(|material| material.base_texture.is_some())
                })
                .ok_or("atlas lost its original texture")?
                .mesh
                .clone();
            let raster = xrack_assets::decode_png(&png)?;
            Ok(Frame {
                viewport: raster.rgba[..646 * 322 * 4].to_vec(),
                picked,
                uploads: [
                    gpu.scene_mesh_uploads(),
                    gpu.scene_instance_uploads(),
                    gpu.scene_shadow_passes(),
                ],
                draw: gpu.scene_draw_stats(),
                atlas,
            })
        };
    let atlas_area = |frame: &Frame| {
        frame
            .viewport
            .chunks_exact(646 * 4)
            .skip(90)
            .take(130)
            .flat_map(|row| row[360 * 4..500 * 4].iter().copied())
            .collect::<Vec<_>>()
    };
    let initial = draw(0.26, 0.46, "opaque", true)?;
    assert_eq!(initial.picked, "sample");
    let rough = draw(0.73, 0.46, "opaque", true)?;
    assert_ne!(rough.viewport, initial.viewport);
    assert_eq!(
        rough.uploads, initial.uploads,
        "material factors keep geometry, transforms and shadows"
    );
    let metal = draw(0.73, 0.99, "opaque", true)?;
    assert_ne!(metal.viewport, rough.viewport);
    assert_eq!(metal.uploads, initial.uploads);

    let disabled = draw(0.73, 0.99, "opaque", false)?;
    assert_ne!(atlas_area(&disabled), atlas_area(&metal));
    let (Mesh3D::Imported(styled), Mesh3D::Imported(original)) = (&metal.atlas, &disabled.atlas)
    else {
        return Err("missing imported atlas data".into());
    };
    assert!(std::sync::Arc::ptr_eq(
        styled.geometry(),
        original.geometry()
    ));
    assert_eq!(metal.uploads, disabled.uploads);
    for (styled, original) in metal
        .atlas
        .materials()
        .iter()
        .zip(disabled.atlas.materials())
    {
        if let Some((a, b)) = styled
            .base_texture
            .as_ref()
            .zip(original.base_texture.as_ref())
        {
            assert!(std::sync::Arc::ptr_eq(&a.image, &b.image));
        }
    }

    let cutout = draw(0.26, 0.46, "mask", true)?;
    assert_ne!(cutout.viewport, initial.viewport);
    assert_eq!(cutout.picked, "wall");
    let blend = draw(0.26, 0.46, "blend", true)?;
    assert_ne!(blend.viewport, cutout.viewport);
    assert_eq!(blend.picked, "sample");
    let glass = draw(0.32, 0.46, "glass", true)?;
    assert_ne!(glass.viewport, blend.viewport);
    assert_eq!(glass.picked, "sample");
    assert!(glass.draw.transmission_captures > blend.draw.transmission_captures);
    assert_eq!(
        glass.uploads[0], initial.uploads[0],
        "all modes share the original geometry"
    );
    let mut app = weak.upgrade().ok_or("missing material demo")?;
    app.set_glossy(true);
    dynamic.set("glossy", Value::Bool(true))?;
    let glossy = draw(0.32, 0.46, "opaque", true)?;
    let imported = glossy
        .atlas
        .materials()
        .iter()
        .find_map(|material| material.pbr.as_ref())
        .ok_or("missing imported glossy material")?;
    assert_eq!(
        imported.workflow,
        xrack_runtime::scene3d::MeshWorkflow::SpecularGlossiness
    );
    assert!((imported.roughness - 0.06).abs() < 1e-6);
    let packed = imported
        .surface_texture
        .as_ref()
        .ok_or("missing glTF glossiness texture")?;
    let specular = imported
        .dielectric
        .as_ref()
        .and_then(|dielectric| dielectric.color_texture.as_ref())
        .ok_or("missing glTF specular color texture")?;
    assert!(std::sync::Arc::ptr_eq(&specular.image, &packed.image));
    app.set_glossiness(0.2);
    dynamic.set("glossiness", Value::Float(0.2))?;
    let matte = draw(0.32, 0.46, "opaque", true)?;
    assert_ne!(matte.viewport, glossy.viewport);
    assert_eq!(matte.uploads, glossy.uploads);
    assert_eq!(
        matte.draw.scene_image_uploads,
        glossy.draw.scene_image_uploads
    );
    app.set_glossiness(0.86);
    app.set_glossiness_channel("r".into());
    dynamic.set("glossiness", Value::Float(0.86))?;
    dynamic.set("glossiness-channel", Value::String("r".into()))?;
    let channel_r = draw(0.32, 0.46, "opaque", true)?;
    assert_ne!(channel_r.viewport, glossy.viewport);
    assert_eq!(channel_r.uploads, glossy.uploads);
    assert_eq!(
        channel_r.draw.scene_image_uploads,
        glossy.draw.scene_image_uploads
    );
    Ok(())
}

#[test]
fn material_inspector_edits_only_the_selected_imported_slot_in_both_backends() -> TestResult {
    use material_inspector_ui::MaterialInspector;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::{Color, MeshMaterial3D};

    const SOURCE: &str = "examples/puzzle3d/material_inspector.xr";
    const ASSET: &str = "examples/puzzle3d/models/material-variants.gltf";
    let loaded = xrack_scene_import::load_mesh_file(ASSET, Default::default())?.asset;
    let original = loaded.material("Body finish", "");
    assert!(original.valid);
    assert_eq!(original.name, "Body finish");
    assert_eq!(original.slot, "#2");
    assert_eq!(original.source_index, 2);
    assert_eq!(original.workflow, "metallic-roughness");
    assert_eq!(original.base_color, Color(0xe29365ff));
    assert!(original.roughness == 0.5 && (original.metalness - 0.22).abs() < 1e-7);
    assert!(!original.base_color_map.is_valid());
    assert_eq!(original, loaded.material("#2", "unknown variant"));
    assert!(!loaded.material("Unused", "").valid);
    assert!(!loaded.material("Body finish", "Copper").valid);
    assert!(loaded.material("#default", "").valid);
    assert_eq!(loaded.material("#default", "").source_index, -1);
    let cutout = loaded.material("Open shell", "Cutout");
    assert!(cutout.valid && cutout.alpha_mode == "mask");
    assert_eq!(cutout.alpha_cutoff, 0.5);
    assert_eq!(cutout.base_color, Color(0xffffff00));
    let atlas = loaded.material("Atlas right", "UV1");
    assert!(atlas.base_color_map.is_valid());
    assert_eq!(atlas.base_color_map.rgba(), loaded.texture("#0").rgba());
    assert_eq!(
        atlas.base_color_map.mag_filter(),
        loaded.texture("#0").mag_filter()
    );
    assert_eq!(atlas.base_color_map.uv_set(), 1);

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
    let dynamic = program.create("MaterialInspector")?;
    let generated = MaterialInspector::new();
    let mut app = generated
        .as_weak()
        .upgrade()
        .ok_or("missing material inspector")?;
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
        let image = xrack_assets::decode_png(png)?;
        let pixels = image.rgba.as_chunks::<4>().0;
        let samples = [90, 209, 328].map(|x| pixels[174 * image.size[0] as usize + x]);
        assert_ne!(
            samples[0], samples[1],
            "fixture has separately colored panels"
        );
        assert_eq!(gpu.scene_mesh_uploads(), preview_gpu.scene_mesh_uploads());
        Ok((samples, gpu.scene_mesh_uploads()))
    };
    let assert_source = |expected: &MeshMaterial3D| -> TestResult {
        assert_eq!(
            dynamic.get("source")?,
            Value::MeshMaterial3D(expected.clone())
        );
        Ok(())
    };
    assert_eq!(app.get_source(), original);
    assert_source(&original)?;
    let (before, uploads) = render("embedded original")?;

    app.set_edited(true);
    dynamic.set("edited", true.into())?;
    let (edited, after_uploads) = render("patch selected body")?;
    assert_ne!(edited[0], before[0]);
    assert_eq!(edited[1..], before[1..]);
    assert_eq!(after_uploads, uploads);
    assert_eq!(app.get_source(), original);
    assert_source(&original)?;

    app.set_edited(false);
    dynamic.set("edited", false.into())?;
    assert_eq!(render("reset material")?, (before, uploads));

    app.set_variant("Copper".into());
    dynamic.set("variant", "Copper".to_owned().into())?;
    let copper = loaded.material("Copper shell", "Copper");
    assert_eq!(app.get_source(), copper);
    assert_source(&copper)?;
    let (variant, variant_uploads) = render("select copper variant")?;
    assert_ne!(variant[0], before[0]);
    assert_eq!(variant[1..], before[1..]);
    assert_eq!(variant_uploads, uploads);

    app.set_external_asset(loaded.clone());
    dynamic.set("external-asset", loaded.into())?;
    assert_eq!(app.get_source(), copper);
    assert_source(&copper)?;
    assert_eq!(render("host supplied asset")?.0, variant);

    app.set_variant("UV1".into());
    dynamic.set("variant", "UV1".to_owned().into())?;
    assert_eq!(app.get_source(), atlas);
    assert_source(&atlas)?;
    assert!(app.get_has_texture());
    assert_eq!(dynamic.get("has-texture")?, true.into());
    render("variant with texture")?;

    app.set_selection(-1);
    dynamic.set("selection", (-1i64).into())?;
    assert_eq!(app.get_source(), MeshMaterial3D::default());
    assert_source(&MeshMaterial3D::default())?;
    Ok(())
}

#[test]
fn material_records_create_and_edit_snapshots_shared_by_named_slots_and_scene_rows() -> TestResult {
    use optical_material_transfer_ui::MaterialPropertiesEditor;
    use xrack_renderer_wgpu::RenderDevice;

    const SOURCE: &str = "examples/puzzle3d/optical_material_transfer.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, inputs) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    assert!(
        inputs
            .iter()
            .any(|path| path.ends_with("texture-catalog-stripes.png"))
    );
    let dynamic = program.create("MaterialPropertiesEditor")?;
    let generated = MaterialPropertiesEditor::new();
    let mut app = generated
        .as_weak()
        .upgrade()
        .ok_or("missing material editor")?;
    let mut compiled = PreviewScene::new(Box::new(generated));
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
        let png = compiled.render(&mut gpu)?;
        assert_eq!(png, interpreted.render(&mut preview_gpu)?, "{stage}");
        let frame = xrack_assets::decode_png(png)?;
        let pixels = frame.rgba.as_chunks::<4>().0;
        let width = frame.size[0] as usize;
        let sample = [119, 345, 571].map(|x| pixels[117 * width + x]);
        assert_eq!(
            sample[1], sample[2],
            "named slot and scene row agree in {stage}"
        );
        assert_eq!(gpu.scene_mesh_uploads(), preview_gpu.scene_mesh_uploads());
        Ok((sample, gpu.scene_mesh_uploads()))
    };

    let original = app.get_original();
    assert!(original.valid);
    assert_eq!(app.get_edited(), original);
    assert_eq!(dynamic.get("edited")?, original.clone().into());
    let authored = app.get_authored();
    assert!(authored.valid && authored.slot.is_empty());
    assert!(authored.base_color_map.is_valid());
    let Value::MeshMaterial3D(interpreted_material) = dynamic.get("authored")? else {
        return Err("missing authored snapshot".into());
    };
    assert_eq!(
        interpreted_material.base_color_map.rgba(),
        authored.base_color_map.rgba()
    );
    assert_eq!(interpreted_material.roughness, authored.roughness);
    let (before, uploads) = render("original, slot, and scene model")?;
    assert_eq!(before, [before[0]; 3]);
    assert!(uploads > 0);

    app.set_roughness(0.625);
    app.set_transmission(0.5);
    app.set_clearcoat(0.25);
    dynamic.set("roughness", 0.625.into())?;
    dynamic.set("transmission", 0.5.into())?;
    dynamic.set("clearcoat", 0.25.into())?;
    let edited = app.get_edited();
    assert_eq!(edited.slot, original.slot);
    assert_eq!(edited.name, original.name);
    assert_eq!(edited.roughness, 0.625);
    assert_eq!(edited.transmission(), 0.5);
    assert_eq!(edited.clearcoat(), 0.25);
    assert_eq!(edited.thickness(), original.thickness());
    assert_eq!(edited.index_of_refraction(), original.index_of_refraction());
    assert_eq!(dynamic.get("edited")?, edited.into());
    assert_eq!(app.get_original(), original);
    let (changed, changed_uploads) = render("apply the same sparse edit in two models")?;
    assert_eq!(changed[0], before[0]);
    assert_ne!(changed[1], before[1]);
    assert_eq!(changed_uploads, uploads);

    app.set_apply_edits(false);
    dynamic.set("apply-edits", false.into())?;
    assert_eq!(dynamic.get("edited")?, original.into());
    assert_eq!(
        render("disabled property record inherits")?,
        (before, uploads)
    );

    app.set_use_authored(true);
    dynamic.set("use-authored", true.into())?;
    let (painted, painted_uploads) = render("material created without a source mesh")?;
    assert_eq!(painted[0], before[0]);
    assert_ne!(painted[1], before[1]);
    assert_ne!(painted[1], changed[1]);
    assert_eq!(painted_uploads, uploads);
    Ok(())
}

#[test]
fn imported_optical_material_can_replace_a_variant_and_keep_sparse_edits() -> TestResult {
    use optical_material_transfer_ui::OpticalMaterialTransfer;
    use xrack_renderer_wgpu::RenderDevice;

    const SOURCE: &str = "examples/puzzle3d/optical_material_transfer.xr";
    const ASSET: &str = "examples/puzzle3d/models/optical-material-transfer.gltf";
    let asset = xrack_scene_import::load_mesh_file(ASSET, Default::default())?.asset;
    let glass = asset.material("Optical glass", "");
    assert!(glass.valid);
    assert_eq!(glass.clearcoat(), 0.625);
    assert_eq!(glass.clearcoat_roughness(), 0.25);
    assert_eq!(glass.specular_amount(), 0.75);
    assert_eq!(glass.transmission(), 0.875);
    assert_eq!(glass.index_of_refraction(), 1.375);
    assert_eq!(glass.thickness(), 0.75);
    assert_eq!(glass.attenuation_distance(), 1.5);
    assert_eq!(glass.dispersion(), 0.25);
    assert_eq!(glass.anisotropy_strength(), 0.25);
    assert!((glass.anisotropy_rotation() - 0.5f64.to_degrees()).abs() < 1e-6);
    assert_eq!(glass.iridescence_thickness_minimum(), 120.0);
    assert_eq!(glass.iridescence_thickness_maximum(), 350.0);
    assert_eq!(glass.sheen_roughness(), 0.375);
    assert_eq!(glass.diffuse_transmission(), 0.125);
    let factory = asset.material("Factory finish", "Factory");
    assert!(factory.valid);
    assert_eq!(factory.transmission(), 0.0);
    assert_eq!(factory.index_of_refraction(), 1.5);

    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let dynamic = program.create("OpticalMaterialTransfer")?;
    let generated = OpticalMaterialTransfer::new();
    let mut app = generated
        .as_weak()
        .upgrade()
        .ok_or("missing material transfer demo")?;
    let mut compiled = PreviewScene::new(Box::new(generated));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let (mut gpu, mut preview_gpu) = (
        Renderer::with_device(device.clone())?,
        Renderer::with_device(device)?,
    );
    let assert_optics = |app: &OpticalMaterialTransfer| -> TestResult {
        assert_eq!(app.get_glass(), glass);
        assert_eq!(dynamic.get("glass")?, glass.clone().into());
        for (field, compiled, expected) in [
            ("ior", app.get_ior(), glass.index_of_refraction()),
            ("transmission", app.get_transmission(), glass.transmission()),
            ("thickness", app.get_thickness(), glass.thickness()),
            ("clearcoat", app.get_clearcoat(), glass.clearcoat()),
        ] {
            assert_eq!(compiled, expected, "{field}");
            assert_eq!(dynamic.get(field)?, expected.into(), "{field}");
        }
        assert_eq!(app.get_attenuation(), glass.attenuation_color());
        assert_eq!(
            dynamic.get("attenuation")?,
            glass.attenuation_color().into()
        );
        Ok(())
    };
    let mut render = |stage: &str| -> TestResult<_> {
        let png = compiled.render(&mut gpu)?;
        assert_eq!(png, interpreted.render(&mut preview_gpu)?, "{stage}");
        let frame = xrack_assets::decode_png(png)?;
        let pixels = frame.rgba.as_chunks::<4>().0;
        let width = frame.size[0] as usize;
        let panes = [12, 338].map(|x| {
            (30..220)
                .flat_map(|y| {
                    let start = y * width + x + 16;
                    pixels[start..start + 278].iter().copied()
                })
                .collect::<Vec<_>>()
        });
        assert_eq!(gpu.scene_mesh_uploads(), preview_gpu.scene_mesh_uploads());
        Ok((panes, gpu.scene_mesh_uploads()))
    };
    assert_optics(&app)?;
    let (reference, uploads) = render("source material on receiving variant")?;
    assert!(
        reference[0] == reference[1],
        "the opaque variant must reproduce source glass"
    );
    assert!(uploads > 0);

    app.set_frosted(true);
    dynamic.set("frosted", true.into())?;
    let (frosted, frost_uploads) = render("only roughness overridden")?;
    assert!(frosted[0] == reference[0] && frosted[1] != reference[1]);
    assert_eq!(frost_uploads, uploads);
    assert_optics(&app)?;

    app.set_apply_source(false);
    dynamic.set("apply-source", false.into())?;
    let (factory, factory_uploads) = render("original receiving paint")?;
    assert!(factory[0] == reference[0] && factory[1] != frosted[1] && factory[1] != reference[1]);
    assert_eq!(factory_uploads, uploads);

    app.set_frosted(false);
    dynamic.set("frosted", false.into())?;
    app.set_apply_source(true);
    dynamic.set("apply-source", true.into())?;
    assert!(render("source material restored")?.0 == reference);

    app.set_external_asset(asset.clone());
    dynamic.set("external-asset", asset.into())?;
    assert_optics(&app)?;
    assert!(render("source material from host asset")?.0 == reference);
    Ok(())
}

#[test]
fn imported_material_map_edits_preserve_other_roles_in_both_backends() -> TestResult {
    use material_map_reuse_ui::MaterialMapEditor;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::TextureData2D;

    const SOURCE: &str = "examples/puzzle3d/material_map_reuse.xr";
    const ASSET: &str = "examples/puzzle3d/models/material-map-reuse.gltf";
    let asset = xrack_scene_import::load_mesh_file(ASSET, Default::default())?.asset;
    let original = asset.material("Stripe finish", "");
    let original_roles = [
        "base-color-map",
        "metallic-roughness-map",
        "emissive-map",
        "clearcoat-map",
    ];
    let cleared_roles = ["metallic-roughness-map", "emissive-map", "clearcoat-map"];
    assert_eq!(original.map_names().snapshot(), original_roles);
    let removed = original.without_map("base-color-map");
    assert_eq!(removed.map_names().snapshot(), cleared_roles);
    assert!(!removed.base_color_map.is_valid());
    assert!(original.base_color_map.is_valid());
    assert_eq!(removed.slot, original.slot);
    assert_eq!(removed.base_color, original.base_color);
    assert_eq!(removed.clearcoat(), original.clearcoat());
    assert_eq!(removed.roughness, original.roughness);
    for role in cleared_roles {
        assert_eq!(removed.map(role), original.map(role), "{role}");
    }
    let emission = original.map("emissive-map");
    let rebound = removed.with_map("base-color-map", &emission);
    assert_eq!(rebound.base_color_map, emission);
    assert_eq!(rebound.base_color_map.uv_set(), 1);
    assert_eq!(rebound.map_names().snapshot(), original_roles);
    assert_eq!(
        original.with_map("base-color-map", &TextureData2D::default()),
        original
    );
    assert_eq!(rebound.with_map("unknown-role", &emission), rebound);

    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let dynamic = program.create("MaterialMapEditor")?;
    let generated = MaterialMapEditor::new();
    let mut app = generated
        .as_weak()
        .upgrade()
        .ok_or("missing material map editor")?;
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
        let samples = [162, 474].map(|x| pixels[124 * width + x]);
        assert_eq!(gpu.scene_mesh_uploads(), preview_gpu.scene_mesh_uploads());
        Ok((samples, gpu.scene_mesh_uploads()))
    };
    let assert_editor = |app: &MaterialMapEditor, roles: &[&str], available: bool| -> TestResult {
        assert_eq!(app.get_edited_roles().as_slice(), roles);
        assert_eq!(
            dynamic.get("edited-roles")?,
            roles
                .iter()
                .map(|role| (*role).to_owned())
                .collect::<Vec<_>>()
                .into()
        );
        assert_eq!(app.get_map_present(), available);
        assert_eq!(dynamic.get("map-present")?, available.into());
        Ok(())
    };
    let (before, uploads) = render("unmodified source reuse")?;
    assert_eq!(before[0], before[1]);
    assert_editor(&app, &original_roles, true)?;

    app.set_operation("remove".into());
    dynamic.set("operation", "remove".to_owned().into())?;
    assert_editor(&app, &cleared_roles, false)?;
    let (cleared, clear_uploads) = render("remove just base color")?;
    assert_eq!(cleared[0], before[0]);
    assert_ne!(cleared[1], before[1]);
    assert_eq!(clear_uploads, uploads);

    app.set_operation("replace".into());
    dynamic.set("operation", "replace".to_owned().into())?;
    assert_editor(&app, &original_roles, true)?;
    let (replaced, replace_uploads) = render("replace with generated pixels")?;
    assert_eq!(replaced[0], before[0]);
    assert_ne!(replaced[1], cleared[1]);
    assert_ne!(replaced[1], before[1]);
    assert_eq!(replace_uploads, uploads);

    app.set_operation(String::new());
    dynamic.set("operation", String::new().into())?;
    assert_eq!(render("reset to original")?, (before, uploads));
    assert_editor(&app, &original_roles, true)?;

    app.set_external_asset(asset.clone());
    dynamic.set("external-asset", asset.into())?;
    app.set_operation("remove".into());
    dynamic.set("operation", "remove".to_owned().into())?;
    assert_eq!(app.get_edited(), removed);
    assert_eq!(dynamic.get("edited")?, removed.into());
    assert_eq!(render("host-supplied asset")?.0, cleared);
    Ok(())
}

#[test]
fn scene_effect_surface_inputs_share_capture_and_follow_material_geometry() -> TestResult {
    use effect_surface_ui::EffectSurfaceDemo;

    const NAME: &str = "examples/puzzle3d/effect_surface.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, inputs) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    for asset in [
        "effect_surface_data.wgsl",
        "effect_surface_inspect.wgsl",
        "effect_surface_material.wgsl",
        "effect_surface_passthrough.wgsl",
    ] {
        assert!(inputs.iter().any(|path| path.ends_with(asset)), "{asset}");
    }
    let dynamic = program.create("EffectSurfaceDemo")?;
    let app = EffectSurfaceDemo::new();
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
    let mut draw = || -> TestResult<([[u8; 3]; 3], [u64; 4])> {
        let png = aot.render(&mut gpu)?;
        assert!(png == interpreter.render(&mut preview_gpu)?);
        let raster = xrack_assets::decode_png(png)?;
        let pixels = [169, 260, 351].map(|x| {
            let i = (135 * 520 + x) * 4;
            std::array::from_fn(|c| raster.rgba[i + c])
        });
        let work = |gpu: &Renderer| {
            let stats = gpu.scene_draw_stats();
            [
                stats.custom_effect_surface_passes,
                stats.custom_effect_surface_draws,
                stats.custom_effect_passes,
                stats.mesh_vertex_bytes_uploaded,
            ]
        };
        let stats = work(&gpu);
        assert_eq!(stats, work(&preview_gpu));
        Ok((pixels, stats))
    };
    let near = |actual: [u8; 3], expected: [u8; 3]| {
        assert!(
            actual
                .into_iter()
                .zip(expected)
                .all(|(a, b)| a.abs_diff(b) <= 3),
            "{actual:?} vs {expected:?}"
        );
    };

    let (normals, work) = draw()?;
    near(normals[0], [188, 231, 243]);
    near(normals[1], [36, 53, 75]);
    near(normals[2], [229, 188, 245]);
    assert_eq!(
        &work[..3],
        &[1, 2, 2],
        "both shader passes share opaque surface data"
    );
    assert_eq!(
        draw()?.1,
        work,
        "unchanged viewport retains the final result"
    );

    let mut app = weak.upgrade().ok_or("missing effect surface demo")?;
    app.set_glass(false);
    dynamic.set("glass", Value::Bool(false))?;
    let (without_glass, _) = draw()?;
    assert_eq!(normals, without_glass);
    app.set_mode(1);
    dynamic.set("mode", Value::Int(1))?;
    let (roughness, work1) = draw()?;
    near(roughness[0], [124, 124, 0]);
    near(roughness[2], [226, 226, 0]);
    assert_eq!(
        work[3], work1[3],
        "switching the diagnostic reads the original mesh streams"
    );

    app.set_mode(2);
    dynamic.set("mode", Value::Int(2))?;
    let (world, _) = draw()?;
    near(world[0], [146, 187, 211]);
    app.set_use_perspective(true);
    dynamic.set("use-perspective", Value::Bool(true))?;
    let (perspective, _) = draw()?;
    assert_ne!(
        perspective[0][0], world[0][0],
        "camera changes the sampled world X"
    );
    assert!(
        perspective[0][2].abs_diff(world[0][2]) <= 2,
        "world Z is projection independent"
    );
    app.set_lift(0.2);
    dynamic.set("lift", Value::Float(0.2))?;
    let (lifted, active) = draw()?;
    assert!(lifted[0][2].abs_diff(188) <= 2);

    app.set_inspect_surfaces(false);
    dynamic.set("inspect-surfaces", Value::Bool(false))?;
    let (color, disabled) = draw()?;
    assert_ne!(color[0], lifted[0]);
    assert_eq!(
        &disabled[..2],
        &active[..2],
        "unreachable helper does not request a capture"
    );
    assert_eq!(disabled[2], active[2] + 1);
    Ok(())
}

#[test]
fn capture_backed_materials_share_sources_resolve_dependencies_and_break_cycles() -> TestResult {
    use capture_material_ui::CaptureMaterialDemo;

    const NAME: &str = "examples/puzzle3d/capture_material.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, resources) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    for asset in [
        "capture_material_display.wgsl",
        "capture_material_inset.wgsl",
    ] {
        assert!(resources.iter().any(|path| path.ends_with(asset)));
    }
    let dynamic = program.create("CaptureMaterialDemo")?;
    let app = CaptureMaterialDemo::new();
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
    let mut draw = || -> TestResult<([[u8; 3]; 3], [u64; 5])> {
        let png = aot.render(&mut gpu)?;
        assert!(png == interpreter.render(&mut preview_gpu)?);
        let raster = xrack_assets::decode_png(png)?;
        let pixels = [(163, 140), (357, 140), (260, 36)].map(|(x, y)| {
            let i = (y * 520 + x) * 4;
            std::array::from_fn(|c| raster.rgba[i + c])
        });
        let work = |renderer: &Renderer| {
            let stats = renderer.scene_draw_stats();
            [
                stats.scene_capture_passes,
                stats.scene_capture_bytes_allocated,
                stats.scene_capture_material_bindings,
                stats.scene_capture_feedback_edges,
                stats.mesh_vertex_bytes_uploaded,
            ]
        };
        assert_eq!(work(&gpu), work(&preview_gpu));
        Ok((pixels, work(&gpu)))
    };

    let (base, first) = draw()?;
    assert_eq!(base, [[220, 78, 66]; 3]);
    assert_eq!(first[0], 2, "inset and direct material share the producer");
    assert_eq!(first[1], 2 * 260 * 140 * 8);
    assert!(first[2] > 0);
    assert_eq!(first[3], 0);
    assert_eq!(draw()?.1, first, "unchanged viewport");

    let mut app = weak.upgrade().ok_or("missing capture material demo")?;
    app.set_source_layer(8);
    dynamic.set("source-layer", Value::Int(8))?;
    let (alternate, changed) = draw()?;
    assert_eq!(alternate, [[70, 142, 210]; 3]);
    assert_eq!(
        changed,
        [first[0] + 2, first[1], first[2], first[3], first[4]]
    );

    app.set_inset(false);
    dynamic.set("inset", Value::Bool(false))?;
    let (material_only, reused) = draw()?;
    assert_eq!(material_only, [alternate[0], alternate[1], [35, 56, 79]]);
    assert_eq!(
        reused, changed,
        "material demand keeps the same capture targets"
    );

    app.set_source_layer(4);
    app.set_feedback(true);
    app.set_inset(true);
    dynamic.set("source-layer", Value::Int(4))?;
    dynamic.set("feedback", Value::Bool(true))?;
    dynamic.set("inset", Value::Bool(true))?;
    let (cycle, fallback) = draw()?;
    assert_eq!(cycle, [[196, 44, 196]; 3]);
    assert_eq!(
        fallback[3], 2,
        "both edges in the cycle use missing-texture values"
    );
    assert_eq!(fallback[0], changed[0] + 2);
    assert_eq!(fallback[1], changed[1]);

    app.set_inset(false);
    app.set_direct_visible(false);
    dynamic.set("inset", Value::Bool(false))?;
    dynamic.set("direct-visible", Value::Bool(false))?;
    let (single, pruned) = draw()?;
    assert_eq!(single, [cycle[0], [35, 56, 79], [35, 56, 79]]);
    assert_eq!(
        pruned[0],
        fallback[0] + 1,
        "a disconnected producer is not rendered"
    );

    app.set_inset(true);
    app.set_direct_visible(true);
    dynamic.set("inset", Value::Bool(true))?;
    dynamic.set("direct-visible", Value::Bool(true))?;
    app.set_feedback(false);
    dynamic.set("feedback", Value::Bool(false))?;
    let (restored, last) = draw()?;
    assert_eq!(restored, base);
    assert_eq!(last[0], pruned[0] + 2);
    assert_eq!(last[1], first[1]);
    assert_eq!(last[3], pruned[3]);
    Ok(())
}

#[test]
fn named_depth_and_normal_attachments_share_geometry_and_sample_in_materials_and_effects()
-> TestResult {
    use capture_attachments_ui::CaptureAttachmentsDemo;

    const NAME: &str = "examples/puzzle3d/capture_attachments.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, inputs) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    for asset in [
        "capture_attachment_material.wgsl",
        "capture_attachment_strip.wgsl",
    ] {
        assert!(inputs.iter().any(|path| path.ends_with(asset)));
    }
    let dynamic = program.create("CaptureAttachmentsDemo")?;
    let app = CaptureAttachmentsDemo::new();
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
    let work = |gpu: &Renderer| {
        let stats = gpu.scene_draw_stats();
        [
            stats.scene_capture_passes,
            stats.scene_capture_bytes_allocated,
            stats.scene_capture_geometry_draws,
            stats.custom_effect_surface_draws,
        ]
    };
    let pixels = |png: &[u8]| -> TestResult<[[u8; 3]; 6]> {
        let raster = xrack_assets::decode_png(png)?;
        Ok([
            (163, 140),
            (357, 140),
            (130, 36),
            (370, 36),
            (7, 36),
            (451, 47),
        ]
        .map(|(x, y)| {
            let start = 4 * (y * 520 + x);
            std::array::from_fn(|channel| raster.rgba[start + channel])
        }))
    };
    let mut draw = || -> TestResult<([[u8; 3]; 6], [u64; 4])> {
        let png = aot.render(&mut gpu)?;
        assert!(png == interpreter.render(&mut preview_gpu)?);
        assert_eq!(work(&gpu), work(&preview_gpu));
        Ok((pixels(png)?, work(&gpu)))
    };
    let (base, first) = draw()?;
    assert_eq!(
        base[0],
        [188, 188, 188],
        "orthographic near/far depth in material"
    );
    assert_eq!(
        base[1],
        [188, 231, 243],
        "programmable surface normal in material"
    );
    assert_eq!(base[2], base[0], "effect and material read the same depth");
    assert_eq!(
        base[3],
        [124, 203, 231],
        "roughness and normal channels in effect"
    );
    assert_eq!(base[4], [255; 3], "background depth clears to far");
    assert_eq!(first, [1, 260 * 140 * 12, 2, 0]);
    assert_eq!(draw()?.1, first);

    let mut app = weak.upgrade().ok_or("missing capture attachments demo")?;
    app.set_source_z(4.0);
    dynamic.set("source-z", Value::Float(4.0))?;
    let (moved, changed) = draw()?;
    assert_eq!(moved[0], [137; 3]);
    assert_eq!(moved[1], base[1]);
    assert_eq!(moved[2], moved[0]);
    assert_eq!(changed, [2, first[1], first[2] * 2, 0]);

    app.set_color_inset(true);
    dynamic.set("color-inset", Value::Bool(true))?;
    let (color, added) = draw()?;
    assert_eq!(&color[..5], &moved[..5]);
    assert_ne!(color[5], moved[5]);
    assert_eq!(added, [3, first[1] + 260 * 140 * 8, changed[2], 0]);

    // A depth-only configuration keeps the float depth target and skips the
    // normal MRT even when the same descriptor previously requested both.
    let mut depth_app = CaptureAttachmentsDemo::new();
    depth_app.set_diagnostic_strip(false);
    depth_app.set_normals(false);
    let depth_dynamic = program.create("CaptureAttachmentsDemo")?;
    depth_dynamic.set("diagnostic-strip", Value::Bool(false))?;
    depth_dynamic.set("normals", Value::Bool(false))?;
    let mut depth_aot = PreviewScene::new(Box::new(depth_app));
    let mut depth_interpreted = PreviewScene::new(Box::new(depth_dynamic));
    let (mut depth_gpu, mut depth_preview_gpu) = (renderer()?, renderer()?);
    let png = depth_aot.render(&mut depth_gpu)?;
    assert!(png == depth_interpreted.render(&mut depth_preview_gpu)?);
    assert_eq!(pixels(png)?[0], base[0]);
    assert_eq!(work(&depth_gpu), [1, 260 * 140 * 4, 2, 0]);
    assert_eq!(work(&depth_preview_gpu), work(&depth_gpu));
    Ok(())
}

#[test]
fn named_capture_renderables_filter_sections_and_skip_unused_material_inputs() -> TestResult {
    use capture_composite_ui::CaptureCompositeDemo;

    const NAME: &str = "examples/puzzle3d/capture_composite.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("CaptureCompositeDemo")?;
    dynamic.set("offscreen-composition", Value::Bool(true))?;
    dynamic.set("mixed-mesh", Value::Bool(true))?;
    dynamic.set("capture-renderables", Value::String("transparent".into()))?;
    let mut app = CaptureCompositeDemo::new();
    app.set_offscreen_composition(true);
    app.set_mixed_mesh(true);
    app.set_capture_renderables("transparent".into());
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let new_renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut other_gpu) = (new_renderer()?, new_renderer()?);
    let mut draw = || -> TestResult<([[u8; 3]; 2], [u64; 4])> {
        let image = aot.render(&mut gpu)?;
        assert!(image == interpreted.render(&mut other_gpu)?);
        let image = xrack_assets::decode_png(image)?;
        let pixels = [110, 240].map(|x| {
            let start = 4 * (144 * 480 + x);
            std::array::from_fn(|channel| image.rgba[start + channel])
        });
        let counts = |renderer: &Renderer| {
            let stats = renderer.scene_draw_stats();
            [
                stats.scene_capture_passes,
                stats.scene_capture_bytes_allocated,
                stats.color_instances,
                stats.material_depth_prepass_draws,
            ]
        };
        let work = counts(&gpu);
        assert_eq!(work, counts(&other_gpu));
        Ok((pixels, work))
    };
    let (transparent, first) = draw()?;
    assert!(
        transparent[0][2] > transparent[0][0] + 70,
        "{transparent:?}"
    );
    assert!(transparent[1][0] > 120, "{transparent:?}");
    assert_eq!(
        first[0..2],
        [3, 480 * 288 * 44],
        "the excluded masked part does not request its color capture"
    );
    assert_eq!(draw()?.1, first);

    let mut app = weak.upgrade().ok_or("missing capture composition demo")?;
    app.set_capture_renderables("opaque".into());
    dynamic.set("capture-renderables", Value::String("opaque".into()))?;
    let (opaque, second) = draw()?;
    assert!(opaque[0][1] > opaque[0][2] + 70, "{opaque:?}");
    assert!(opaque[1][2] > opaque[1][0] + 70, "{opaque:?}");
    assert_eq!(
        second[0..2],
        [5, 480 * 288 * 52],
        "one upstream target and the selected forward pass"
    );
    assert_eq!(
        second[2] - first[2],
        2,
        "one accent producer and one masked part"
    );
    assert_eq!(
        second[3] - first[3],
        1,
        "only the selected masked part reaches the prepass"
    );

    app.set_capture_renderables("none".into());
    dynamic.set("capture-renderables", Value::String("none".into()))?;
    let (inputs, third) = draw()?;
    assert_eq!(inputs, [transparent[0], opaque[1]]);
    assert_eq!(
        third,
        [6, second[1], second[2], second[3]],
        "composition-only mode submits no geometry or depth prepass"
    );

    app.set_capture_renderables("all".into());
    dynamic.set("capture-renderables", Value::String("all".into()))?;
    let (all, fourth) = draw()?;
    assert_eq!(all, [opaque[0], transparent[1]]);
    assert_eq!(
        fourth[0..2],
        [7, second[1]],
        "all stages reuse the named targets"
    );
    assert_eq!(
        fourth[2] - third[2],
        3,
        "three sections of the original glTF"
    );
    Ok(())
}

#[test]
fn capture_material_override_filters_original_sections_and_reuses_mesh_streams() -> TestResult {
    use capture_composite_ui::CaptureCompositeDemo;

    const NAME: &str = "examples/puzzle3d/capture_composite.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("CaptureCompositeDemo")?;
    for field in ["offscreen-composition", "mixed-mesh", "override-enabled"] {
        dynamic.set(field, Value::Bool(true))?;
    }
    dynamic.set("capture-renderables", Value::String("opaque".into()))?;
    let mut app = CaptureCompositeDemo::new();
    app.set_offscreen_composition(true);
    app.set_mixed_mesh(true);
    app.set_override_enabled(true);
    app.set_capture_renderables("opaque".into());
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let new_renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut other_gpu) = (new_renderer()?, new_renderer()?);
    let mut draw = || -> TestResult<([[u8; 3]; 2], [u64; 4])> {
        let image = aot.render(&mut gpu)?;
        assert!(image == interpreted.render(&mut other_gpu)?);
        let image = xrack_assets::decode_png(image)?;
        let pixels = [110, 240].map(|x| {
            let start = 4 * (144 * 480 + x);
            std::array::from_fn(|channel| image.rgba[start + channel])
        });
        let counts = |renderer: &Renderer| {
            let stats = renderer.scene_draw_stats();
            [
                stats.scene_capture_passes,
                stats.scene_capture_bytes_allocated,
                stats.mesh_vertex_bytes_uploaded,
                stats.mesh_index_bytes_uploaded,
            ]
        };
        let work = counts(&gpu);
        assert_eq!(work, counts(&other_gpu));
        Ok((pixels, work))
    };
    let near = |actual: [u8; 3], expected: [u8; 3]| {
        assert!(
            actual
                .into_iter()
                .zip(expected)
                .all(|(a, b)| a.abs_diff(b) <= 2),
            "{actual:?} vs {expected:?}"
        );
    };
    let (opaque, first) = draw()?;
    near(opaque[0], [226, 68, 147]);
    assert!(opaque[1][2] > opaque[1][0] + 70, "{opaque:?}");
    assert_eq!(
        first[0..2],
        [3, 480 * 288 * 44],
        "the original material's capture is unused"
    );
    assert_eq!(draw()?.1, first);

    let mut app = weak.upgrade().ok_or("missing capture demo")?;
    app.set_override_color(xrack_runtime::Color(0x33a9f4ff));
    dynamic.set(
        "override-color",
        Value::Color(xrack_runtime::Color(0x33a9f4ff)),
    )?;
    let (new_color, recolored) = draw()?;
    near(new_color[0], [51, 169, 244]);
    assert_eq!(new_color[1], opaque[1]);
    assert_eq!(
        recolored,
        [4, first[1], first[2], first[3]],
        "changing the material keeps shared vertex streams"
    );

    app.set_capture_renderables("transparent".into());
    dynamic.set("capture-renderables", Value::String("transparent".into()))?;
    let (blended_sections, filtered) = draw()?;
    assert!(
        blended_sections[0][2] > blended_sections[0][0] + 70,
        "{blended_sections:?}"
    );
    near(blended_sections[1], [51, 169, 244]);
    assert_eq!(filtered, [5, first[1], first[2], first[3]]);

    app.set_override_shader(true);
    dynamic.set("override-shader", Value::Bool(true))?;
    let (shader, after) = draw()?;
    near(shader[1], [66, 228, 109]);
    assert_eq!(shader[0], blended_sections[0]);
    assert_eq!(after[0..2], [7, first[1] + 480 * 288 * 8]);
    Ok(())
}

#[test]
fn material_data_capture_is_demand_driven_and_available_to_both_shader_interfaces() -> TestResult {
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
    app.set_paired_capture(true);
    app.set_combine_capture_attachments(true);
    app.set_data_sample_input(true);
    for field in [
        "offscreen-composition",
        "paired-capture",
        "combine-capture-attachments",
        "data-sample-input",
    ] {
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
    let wide = output_format_supported(&gpu, wgpu::TextureFormat::Rgba32Float, false);
    let mut draw_number = 0;
    let mut draw = || -> TestResult<([[u8; 3]; 2], [u64; 5])> {
        draw_number += 1;
        let image = aot.render(&mut gpu)?;
        assert!(
            image == interpreted.render(&mut other_gpu)?,
            "draw {draw_number}"
        );
        let image = xrack_assets::decode_png(image)?;
        let samples = [180, 300].map(|x| {
            let start = 4 * (144 * 480 + x);
            std::array::from_fn(|channel| image.rgba[start + channel])
        });
        let counts = |renderer: &Renderer| {
            let stats = renderer.scene_draw_stats();
            [
                stats.scene_capture_passes,
                stats.scene_capture_mrt_passes,
                stats.scene_capture_bytes_allocated,
                stats.mesh_vertex_bytes_uploaded,
                stats.custom_material_pipeline_builds,
            ]
        };
        let work = counts(&gpu);
        assert_eq!(work, counts(&other_gpu));
        Ok((samples, work))
    };

    let (normals, unused) = draw()?;
    assert_eq!(
        unused[..3],
        [1, 1, PIXELS * 20],
        "no attachment or upstream pass for unused data"
    );
    assert_eq!(
        unused[4], 0,
        "ordinary shading does not compile a data-only shader"
    );
    let mut app = weak
        .upgrade()
        .ok_or("missing material data capture fixture")?;
    app.set_data_sample_input(false);
    app.set_paired_material_data(true);
    dynamic.set("data-sample-input", Value::Bool(false))?;
    dynamic.set("paired-material-data", Value::Bool(true))?;
    let (data, active) = draw()?;
    assert_eq!(data[0], normals[0]);
    assert!(
        data[1][0] > 120 && data[1][0] < 150 && data[1][2] > 160,
        "{data:?}"
    );
    assert_eq!(
        active,
        [2, 2, unused[2] + PIXELS * 8, unused[3], unused[4] + 1],
        "MRT reuses the color/depth textures and uploads no mesh data"
    );
    assert_eq!(draw()?.1, active);

    app.set_data_gain(0.6);
    dynamic.set("data-gain", Value::Float(0.6))?;
    let (changed, updated) = draw()?;
    assert!(changed[1][0] > data[1][0] + 50);
    assert_eq!(changed[0], normals[0]);
    assert_eq!(updated[2..], active[2..]);
    app.set_paired_data_format("r8".into());
    dynamic.set("paired-data-format", Value::String("r8".into()))?;
    let (packed, resized) = draw()?;
    assert_eq!(packed[0], normals[0]);
    assert_eq!(packed[1][1..], [0, 0]);
    assert!(packed[1][0].abs_diff(changed[1][0]) <= 2);
    assert_eq!(resized[2], updated[2] + PIXELS);

    app.set_combine_capture_attachments(false);
    dynamic.set("combine-capture-attachments", Value::Bool(false))?;
    let (separate, split) = draw()?;
    assert_eq!(separate, packed);
    assert_eq!(split[0..2], [resized[0] + 3, resized[1]]);
    app.set_data_sample_input(true);
    app.set_paired_data_format("rgba16f".into());
    dynamic.set("data-sample-input", Value::Bool(true))?;
    dynamic.set("paired-data-format", Value::String("rgba16f".into()))?;
    let (from_texture, sourced) = draw()?;
    assert!(
        from_texture[1][1] > changed[1][1] + 30,
        "{from_texture:?} {changed:?}"
    );
    assert!(
        sourced[0] >= split[0] + 2,
        "data hook requests its upstream capture"
    );

    app.set_paired_material_consumer(true);
    dynamic.set("paired-material-consumer", Value::Bool(true))?;
    let (material, baseline) = draw()?;
    assert!(material[0][0].abs_diff(changed[1][0]) <= 2, "{material:?}");
    assert!(
        material[0][1].abs_diff(from_texture[1][1]) <= 2,
        "{material:?}"
    );
    assert!(material[0][0] > normals[0][0] + 100);

    app.set_paired_data_format("rgba32f".into());
    dynamic.set("paired-data-format", Value::String("rgba32f".into()))?;
    let (high_precision, allocation) = draw()?;
    assert!(
        high_precision
            .into_iter()
            .flatten()
            .zip(material.into_iter().flatten())
            .all(|(actual, expected)| actual.abs_diff(expected) <= 2)
    );
    assert_eq!(
        allocation[2],
        baseline[2] + if wide { PIXELS * 16 } else { 0 }
    );
    assert_eq!(allocation[3], baseline[3]);
    assert_eq!(draw()?.1, allocation);
    Ok(())
}

#[test]
fn capture_subpasses_select_material_snapshots_across_backends() -> TestResult {
    use capture_subpasses_ui::CaptureMaterialModes;
    use xrack_renderer_wgpu::RenderDevice;

    const SOURCE: &str = "examples/puzzle3d/capture_subpasses.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic =
        xrack_interpreter::Program::from_module(&preview.module)?.create("CaptureMaterialModes")?;
    let native = CaptureMaterialModes::new();
    let weak = native.as_weak();
    let mut native_scene = PreviewScene::new(Box::new(native));
    let mut dynamic_scene = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut app = weak
        .upgrade()
        .ok_or("missing capture material modes demo")?;

    let mut frame = || -> TestResult<_> {
        let image = native_scene.render(&mut gpu)?;
        assert_eq!(image, dynamic_scene.render(&mut other)?);
        let image = xrack_assets::decode_png(image)?;
        let samples = [40, 120, 200, 280].map(|x| {
            let offset = (60 * image.size[0] as usize + x) * 4;
            let rgba = &image.rgba[offset..offset + 4];
            assert_eq!(rgba[3], 255);
            // A strong dominant channel distinguishes the original and both overrides.
            rgba[..3].iter().position(|channel| *channel > 175)
        });
        let stats = gpu.scene_draw_stats();
        assert_eq!(
            stats.scene_capture_subpasses,
            other.scene_draw_stats().scene_capture_subpasses
        );
        Ok((samples, stats))
    };
    let (initial, stats) = frame()?;
    assert_eq!(initial, [Some(0), Some(1), Some(2), Some(0)]);
    assert_eq!(stats.scene_capture_passes, 1);
    assert_eq!(stats.scene_capture_subpasses, 3);
    let (stable, reused) = frame()?;
    assert_eq!(stable, initial);
    assert_eq!(reused.scene_capture_passes, stats.scene_capture_passes);
    assert_eq!(
        reused.scene_capture_subpasses,
        stats.scene_capture_subpasses
    );

    app.set_use_original(false);
    dynamic.set("use-original", Value::Bool(false))?;
    app.set_use_override(false);
    dynamic.set("use-override", Value::Bool(false))?;
    let (changed, after) = frame()?;
    assert_eq!(changed, [Some(0), Some(0), Some(1), Some(0)]);
    assert_eq!(after.scene_capture_passes, stats.scene_capture_passes + 1);
    assert_eq!(
        after.scene_capture_bytes_allocated,
        stats.scene_capture_bytes_allocated
    );
    assert_eq!(
        after.mesh_vertex_bytes_uploaded,
        stats.mesh_vertex_bytes_uploaded
    );
    Ok(())
}

#[test]
fn native_gpu_visibility_multi_material_runs_with_unaligned_boundaries() -> TestResult {
    exercise_native_gpu_visibility(true, false)
}
