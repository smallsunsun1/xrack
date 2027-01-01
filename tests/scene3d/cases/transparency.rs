use crate::*;

#[test]
fn diffuse_transmission_backlights_authored_and_gltf_surfaces_in_both_backends() -> TestResult {
    use diffuse_transmission_ui::DiffuseTransmissionDemo;

    const SOURCE: &str = "examples/puzzle3d/diffuse_transmission.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let instance = program.create("DiffuseTransmissionDemo")?;
    let app = DiffuseTransmissionDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreter = PreviewScene::new(Box::new(instance.clone()));
    let device = pollster::block_on(xrack_renderer_wgpu::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let (mut gpu, mut preview_gpu) = (
        Renderer::with_device(device.clone())?,
        Renderer::with_device(device)?,
    );
    let mut app = weak
        .upgrade()
        .ok_or("missing thin diffuse material example")?;
    let mut draw = || -> TestResult<_> {
        let image = aot.render(&mut gpu)?;
        assert!(
            image == interpreter.render(&mut preview_gpu)?,
            "AOT and interpreter diffuse transmission"
        );
        let image = xrack_assets::decode_png(image)?;
        let sample = |x| {
            let index = (110 * image.size[0] as usize + x) * 4;
            [
                image.rgba[index],
                image.rgba[index + 1],
                image.rgba[index + 2],
                image.rgba[index + 3],
            ]
        };
        Ok((
            [110, 164, 316, 370].map(sample),
            [&gpu, &preview_gpu].map(|renderer| renderer.scene_draw_stats().transmission_captures),
            [&gpu, &preview_gpu].map(Renderer::scene_mesh_uploads),
        ))
    };
    let (back, captures, mesh_uploads) = draw()?;
    let [masked, lit, imported_masked, imported_lit] = back;
    assert!(lit[0] > masked[0].saturating_add(45), "{back:?}");
    assert!(
        imported_lit[0] > imported_masked[0].saturating_add(45),
        "{back:?}"
    );
    assert!(lit[0] > lit[1] && lit[1] > lit[2], "{back:?}");
    assert!(
        lit.into_iter()
            .zip(imported_lit)
            .all(|(a, b)| a.abs_diff(b) <= 3),
        "{back:?}"
    );
    assert_eq!(
        captures,
        [0, 0],
        "diffuse transmission uses light instead of a background capture"
    );

    app.set_enabled(false);
    instance.set("enabled", Value::Bool(false))?;
    let (disabled, reused, uploads) = draw()?;
    assert!(lit[0] > disabled[1][0].saturating_add(45), "{disabled:?}");
    assert_eq!(disabled[3], imported_lit);
    assert_eq!((reused, uploads), (captures, mesh_uploads));

    app.set_enabled(true);
    instance.set("enabled", Value::Bool(true))?;
    app.set_red_mask(true);
    instance.set("red-mask", Value::Bool(true))?;
    let (red, reused, uploads) = draw()?;
    assert!(red[0][0] > red[1][0].saturating_add(45), "{red:?}");
    assert_eq!(red[3], imported_lit);
    assert_eq!((reused, uploads), (captures, mesh_uploads));

    app.set_red_mask(false);
    instance.set("red-mask", Value::Bool(false))?;
    app.set_backlit(false);
    instance.set("backlit", Value::Bool(false))?;
    let (front, reused, uploads) = draw()?;
    assert!(front[0][0] > front[1][0].saturating_add(32), "{front:?}");
    assert!(front[2][0] > front[3][0].saturating_add(32), "{front:?}");
    assert_eq!((reused, uploads), (captures, mesh_uploads));
    Ok(())
}

#[test]
fn fxaa_resolves_edges_and_alpha_without_replaying_the_scene() -> TestResult {
    use fxaa_ui::FxaaDemo;

    const SOURCE: &str = "examples/puzzle3d/fxaa.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let dynamic = program.create("FxaaDemo")?;
    let app = FxaaDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let render_device = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut interpreter_gpu) = (render_device()?, render_device()?);

    #[derive(Clone, Copy, Default)]
    struct View {
        smooth: bool,
        msaa: bool,
        transparent: bool,
        black: bool,
        hdr: bool,
        float_output: bool,
        dither: bool,
        strength: f64,
    }
    #[derive(Debug)]
    struct Work {
        fxaa: u64,
        pixels: u64,
        temporary: u64,
        display: u64,
        reused: u64,
        geometry: u64,
        multisampled: u64,
    }
    let baseline = View {
        strength: 1.0,
        ..Default::default()
    };
    let mut draw = |view: View| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing FXAA example")?;
        app.set_smooth_edges(view.smooth);
        app.set_multisample(view.msaa);
        app.set_transparent(view.transparent);
        app.set_coverage_only(view.black);
        app.set_hdr(view.hdr);
        app.set_float_output(view.float_output);
        app.set_dithering(view.dither);
        app.set_strength(view.strength);
        for (property, value) in [
            ("smooth-edges", Value::Bool(view.smooth)),
            ("multisample", Value::Bool(view.msaa)),
            ("transparent", Value::Bool(view.transparent)),
            ("coverage-only", Value::Bool(view.black)),
            ("hdr", Value::Bool(view.hdr)),
            ("float-output", Value::Bool(view.float_output)),
            ("dithering", Value::Bool(view.dither)),
            ("strength", Value::Float(view.strength)),
        ] {
            dynamic.set(property, value)?;
        }
        let before = gpu.scene_draw_stats();
        let png = aot.render(&mut gpu)?.to_vec();
        let after = gpu.scene_draw_stats();
        assert!(png.as_slice() == interpreted.render(&mut interpreter_gpu)?);
        let image = xrack_assets::decode_png(&png)?;
        assert_eq!(image.size, [384, 242]);
        let pixels = image.rgba.as_chunks::<4>().0[..384 * 196].to_vec();
        Ok((
            pixels,
            Work {
                fxaa: after.fxaa_passes - before.fxaa_passes,
                pixels: after.fxaa_pixels - before.fxaa_pixels,
                temporary: after.fxaa_input_allocations - before.fxaa_input_allocations,
                display: after.display_resolves - before.display_resolves,
                reused: after.display_input_cache_hits - before.display_input_cache_hits,
                geometry: after.color_draws - before.color_draws,
                multisampled: after.multisample_resolves - before.multisample_resolves,
            },
        ))
    };
    let (plain, work) = draw(baseline)?;
    assert_eq!([work.fxaa, work.display, work.temporary], [0; 3]);
    let smoothed = View {
        smooth: true,
        ..baseline
    };
    let (smooth, work) = draw(smoothed)?;
    assert_eq!(
        [
            work.fxaa,
            work.pixels,
            work.display,
            work.temporary,
            work.reused,
            work.geometry
        ],
        [1, 384 * 196, 0, 0, 1, 0],
        "{work:?}"
    );
    let changed = plain.iter().zip(&smooth).filter(|(a, b)| a != b).count();
    assert!((80..4000).contains(&changed), "{changed} changed pixels");
    assert_eq!(plain[16], smooth[16]);
    assert_eq!(plain[98 * 384 + 160], smooth[98 * 384 + 160]);
    let (weaker, work) = draw(View {
        strength: 0.45,
        ..smoothed
    })?;
    assert_ne!(weaker, plain);
    assert_ne!(weaker, smooth);
    assert_eq!([work.fxaa, work.reused, work.geometry], [1, 1, 0]);
    let (same, work) = draw(View {
        strength: 0.45,
        ..smoothed
    })?;
    assert_eq!([work.fxaa, work.display, work.geometry], [0; 3]);
    assert_eq!(same, weaker);
    let (zero, work) = draw(View {
        strength: 0.0,
        ..smoothed
    })?;
    assert_eq!(zero, plain);
    assert_eq!(work.fxaa, 0);

    let coverage = View {
        transparent: true,
        black: true,
        ..baseline
    };
    let (hard_alpha, _) = draw(coverage)?;
    let (soft_alpha, work) = draw(View {
        smooth: true,
        ..coverage
    })?;
    assert_eq!(
        [work.display, work.fxaa, work.reused, work.geometry],
        [1, 1, 1, 0]
    );
    let background = hard_alpha[16];
    assert_eq!(soft_alpha[16], background);
    assert_eq!(soft_alpha[98 * 384 + 160], [0, 0, 0, 255]);
    let covered_edges = hard_alpha
        .iter()
        .zip(&soft_alpha)
        .filter(|(before, after)| {
            before != after
                && after[0] > 0
                && after[0] < background[0]
                && after[1] <= background[1]
                && after[2] <= background[2]
                && after[3] == 255
        })
        .count();
    assert!(
        covered_edges > 80,
        "{covered_edges} coverage-filtered pixels"
    );

    let (_, work) = draw(View {
        msaa: true,
        ..smoothed
    })?;
    assert_eq!([work.fxaa, work.multisampled], [1, 1]);
    let (color, work) = draw(View {
        hdr: true,
        ..smoothed
    })?;
    assert_eq!([work.display, work.fxaa], [1, 1]);
    let (dithered, work) = draw(View {
        hdr: true,
        dither: true,
        ..smoothed
    })?;
    assert_eq!(
        [work.display, work.fxaa, work.reused, work.geometry],
        [1, 1, 1, 0]
    );
    assert!((0..32).any(|x| color[8 * 384 + x] != dithered[8 * 384 + x]));
    let floating = View {
        hdr: true,
        float_output: true,
        ..smoothed
    };
    let (float, work) = draw(floating)?;
    assert_eq!([work.display, work.fxaa], [1, 1]);
    let (float_dither, _) = draw(View {
        dither: true,
        ..floating
    })?;
    assert_eq!(float, float_dither);
    Ok(())
}

#[test]
fn final_display_effects_share_one_resolve_and_preserve_alpha() -> TestResult {
    use display_finish_ui::DisplayFinishDemo;
    use xrack_runtime::Color;

    const SOURCE: &str = "examples/puzzle3d/display_finish.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let dynamic = program.create("DisplayFinishDemo")?;
    dynamic.set("reuse-inputs", Value::Bool(false))?;
    let app = DisplayFinishDemo::new();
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

    #[derive(Clone, Copy)]
    struct State {
        vignette: f64,
        radius: f64,
        tint: Color,
        sharpness: f64,
        dithering: bool,
        transparent: bool,
        hdr: bool,
        glow: bool,
        filter: bool,
        focus: bool,
        reference: Color,
        offset: f64,
    }
    #[derive(Debug)]
    struct Work {
        display: u64,
        pipelines: u64,
        uploads: [u64; 2],
        reused: u64,
        geometry: u64,
        bloom: u64,
        focus: u64,
        effects: u64,
    }
    let base = State {
        vignette: 0.0,
        radius: 0.45,
        tint: Color(0x691735ff),
        sharpness: 0.0,
        dithering: false,
        transparent: false,
        hdr: true,
        glow: false,
        filter: false,
        focus: false,
        reference: Color(0x677b95ff),
        offset: 0.0,
    };
    let mut draw = |state: State| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing final display effects demo")?;
        app.set_vignette(state.vignette);
        app.set_radius(state.radius);
        app.set_tint(state.tint);
        app.set_sharpness(state.sharpness);
        app.set_dithering(state.dithering);
        app.set_transparent(state.transparent);
        app.set_hdr(state.hdr);
        app.set_glow(state.glow);
        app.set_filter(state.filter);
        app.set_focus(state.focus);
        app.set_reference_color(state.reference);
        app.set_panel_offset(state.offset);
        for (property, value) in [
            ("vignette", Value::Float(state.vignette)),
            ("radius", Value::Float(state.radius)),
            ("tint", Value::Color(state.tint)),
            ("sharpness", Value::Float(state.sharpness)),
            ("dithering", Value::Bool(state.dithering)),
            ("transparent", Value::Bool(state.transparent)),
            ("hdr", Value::Bool(state.hdr)),
            ("glow", Value::Bool(state.glow)),
            ("filter", Value::Bool(state.filter)),
            ("focus", Value::Bool(state.focus)),
            ("reference-color", Value::Color(state.reference)),
            ("panel-offset", Value::Float(state.offset)),
        ] {
            dynamic.set(property, value)?;
        }
        let before = gpu.scene_draw_stats();
        let png = aot.render(&mut gpu)?.to_vec();
        let after = gpu.scene_draw_stats();
        assert!(png == interpreted.render(&mut interpreter_gpu)?);
        let image = xrack_assets::decode_png(&png)?;
        assert_eq!(image.size, [392, 190]);
        Ok((
            image,
            Work {
                display: after.display_resolves - before.display_resolves,
                pipelines: after.display_pipeline_builds - before.display_pipeline_builds,
                uploads: [gpu.scene_mesh_uploads(), gpu.scene_instance_uploads()],
                reused: after.display_input_cache_hits - before.display_input_cache_hits,
                geometry: after.color_draws - before.color_draws,
                bloom: after.bloom_stages() - before.bloom_stages(),
                focus: after.depth_of_field_passes - before.depth_of_field_passes,
                effects: after.custom_effect_passes - before.custom_effect_passes,
            },
        ))
    };
    let pixel = |image: &xrack_assets::Raster, x: usize, y: usize| {
        image.rgba.as_chunks::<4>().0[392 * y + x]
    };
    let right = |image: &xrack_assets::Raster, x: usize, y: usize| pixel(image, x + 200, y);
    let (plain, uploaded) = draw(base)?;
    assert_eq!(pixel(&plain, 4, 4), right(&plain, 4, 4));
    let assert_display_only = |work: Work| {
        assert_eq!(
            [work.display, work.pipelines, work.reused],
            [1, 0, 1],
            "{work:?}"
        );
        assert_eq!(
            [work.geometry, work.bloom, work.effects, work.focus],
            [0; 4],
            "{work:?}"
        );
        assert_eq!(work.uploads, uploaded.uploads);
    };

    let (corners, work) = draw(State {
        vignette: 1.0,
        ..base
    })?;
    assert_display_only(work);
    assert_eq!(right(&corners, 96, 72), right(&plain, 96, 72));
    assert_eq!(pixel(&corners, 4, 4), pixel(&plain, 4, 4));
    assert!(right(&corners, 4, 4)[1] + 20 < right(&plain, 4, 4)[1]);
    let (no_vignette, _) = draw(State {
        vignette: 1.0,
        radius: 1.0,
        ..base
    })?;
    assert_eq!(right(&no_vignette, 4, 4), right(&plain, 4, 4));

    let (sharp, work) = draw(State {
        sharpness: 0.8,
        ..base
    })?;
    assert_display_only(work);
    assert_eq!(right(&sharp, 4, 4), right(&plain, 4, 4));
    assert!((56..64).any(|x| right(&sharp, x, 72) != right(&plain, x, 72)));

    let (dithered, work) = draw(State {
        dithering: true,
        ..base
    })?;
    assert_display_only(work);
    let mut values = std::collections::HashSet::new();
    for y in 4..8 {
        for x in 4..8 {
            let sample = right(&dithered, x, y);
            let original = right(&plain, x, y);
            assert_eq!(sample, right(&dithered, x + 4, y + 4));
            assert_eq!(sample[3], original[3]);
            assert!((0..3).all(|channel| sample[channel].abs_diff(original[channel]) <= 1));
            values.insert(sample);
        }
    }
    assert!(values.len() > 1, "{values:?}");
    let all = State {
        vignette: 0.75,
        sharpness: 0.8,
        dithering: true,
        ..base
    };
    let (combined, work) = draw(all)?;
    assert_display_only(work);
    let (unchanged, work) = draw(all)?;
    assert_eq!(
        [work.display, work.pipelines, work.reused, work.geometry],
        [0; 4]
    );
    assert_eq!(work.uploads, uploaded.uploads);
    assert_eq!(combined.rgba, unchanged.rgba);

    let (transparent, _) = draw(State {
        transparent: true,
        radius: 0.0,
        ..all
    })?;
    assert_eq!(right(&transparent, 4, 4), [37, 48, 69, 255]);
    assert_ne!(right(&transparent, 137, 49), [37, 48, 69, 255]);
    let (ldr, work) = draw(State { hdr: false, ..base })?;
    assert_eq!(work.display, 0, "unprocessed LDR stays on its direct path");
    let (ldr_finish, work) = draw(State { hdr: false, ..all })?;
    assert_display_only(work);
    assert_ne!(right(&ldr_finish, 4, 4), right(&ldr, 4, 4));

    for stage in [
        State { glow: true, ..base },
        State {
            filter: true,
            ..base
        },
        State {
            focus: true,
            ..base
        },
    ] {
        let (_, warm) = draw(stage)?;
        assert!(warm.geometry > 0);
        let (_, display_only) = draw(State {
            vignette: 0.8,
            ..stage
        })?;
        assert_eq!(
            [
                display_only.display,
                display_only.reused,
                display_only.geometry
            ],
            [1, 1, 0],
            "{display_only:?}"
        );
        assert_eq!(
            [display_only.bloom, display_only.focus, display_only.effects],
            [0; 3],
            "{display_only:?}"
        );

        let (_, concurrent) = draw(State {
            vignette: 0.5,
            reference: Color(0x913549ff),
            ..stage
        })?;
        assert_eq!(concurrent.display, 2, "{concurrent:?}");
        assert_eq!(concurrent.reused, 1, "{concurrent:?}");
        assert!(concurrent.geometry > 0);
        assert_eq!(concurrent.bloom, 5 * u64::from(stage.glow));
        assert_eq!(concurrent.focus, 3 * u64::from(stage.focus));
        assert_eq!(concurrent.effects, u64::from(stage.filter));
    }
    let _ = draw(all)?;
    let (_, moved) = draw(State { offset: 0.9, ..all })?;
    assert_eq!(moved.reused, 0);
    assert!(moved.geometry > 0);
    Ok(())
}

#[test]
fn weighted_transparency_is_order_independent_and_reuses_opaque_depth() -> TestResult {
    const NAME: &str = "examples/puzzle3d/transparency.xr";
    const WIDTH: usize = 480;
    const VIEW_BYTES: usize = WIDTH * 248 * 4;
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let interpreted = program.create("TransparencyDemo")?;
    let generated = transparency_ui::TransparencyDemo::new();
    let weak = generated.as_weak();
    let mut dynamic_view = PreviewScene::new(Box::new(interpreted.clone()));
    let mut aot_view = PreviewScene::new(Box::new(generated));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;

    let limits = renderer.device.limits();
    let linked_capable = renderer
        .adapter
        .get_downlevel_capabilities()
        .flags
        .contains(
            wgpu::DownlevelFlags::FRAGMENT_WRITABLE_STORAGE
                | wgpu::DownlevelFlags::READ_ONLY_DEPTH_STENCIL,
        )
        && limits.max_storage_buffers_per_shader_stage >= 5
        && limits.max_sampled_textures_per_shader_stage >= 17;

    let linked_msaa_capable = linked_capable
        && renderer
            .adapter
            .get_downlevel_capabilities()
            .flags
            .contains(wgpu::DownlevelFlags::MULTISAMPLED_SHADING)
        && limits.max_inter_stage_shader_variables >= 15;

    #[derive(Clone, Copy, Default)]
    struct Frame {
        weighted: bool,
        linked: bool,
        reverse_depth: bool,
        reversed: bool,
        smooth: bool,
        hdr: bool,
        single: bool,
        offscreen: bool,
        red_depth_bias: f64,
        cache: bool,
    }
    let mut render = |frame: Frame| -> TestResult<_> {
        let mut aot = weak.upgrade().ok_or("missing transparency demo")?;
        aot.set_weighted(frame.weighted);
        aot.set_linked(frame.linked);
        aot.set_reverse_depth(frame.reverse_depth);
        aot.set_reversed(frame.reversed);
        aot.set_smooth(frame.smooth);
        aot.set_hdr(frame.hdr);
        aot.set_single(frame.single);
        aot.set_offscreen(frame.offscreen);
        aot.set_red_depth_bias(frame.red_depth_bias);
        aot.set_cache(frame.cache);
        interpreted.set("red-depth-bias", Value::Float(frame.red_depth_bias))?;
        interpreted.set("cache", Value::Bool(frame.cache))?;
        for (name, enabled) in [
            ("weighted", frame.weighted),
            ("linked", frame.linked),
            ("reverse-depth", frame.reverse_depth),
            ("reversed", frame.reversed),
            ("smooth", frame.smooth),
            ("hdr", frame.hdr),
            ("single", frame.single),
            ("offscreen", frame.offscreen),
        ] {
            interpreted.set(name, Value::Bool(enabled))?;
        }
        let before = renderer.scene_draw_stats();
        let png = aot_view.render(&mut renderer)?.to_vec();
        let after = renderer.scene_draw_stats();
        assert!(png.as_slice() == dynamic_view.render(&mut renderer)?);
        assert_eq!(
            after.transparency_composites - before.transparency_composites,
            u64::from((frame.weighted || frame.linked) && !frame.offscreen)
        );
        assert_eq!(
            after.multisample_resolves - before.multisample_resolves,
            u64::from(frame.smooth)
        );
        let uses_list = frame.linked
            && !frame.offscreen
            && if frame.smooth {
                linked_msaa_capable
            } else {
                linked_capable
            };
        assert_eq!(
            after.linked_transparency_composites - before.linked_transparency_composites,
            u64::from(uses_list)
        );
        if uses_list {
            assert!(
                after.linked_transparency_bytes > 0
                    && after.linked_transparency_bytes <= 64 * 1024 * 1024
            );
        }
        let picks = if frame.offscreen {
            ["", ""]
        } else if frame.single {
            ["red", "red"]
        } else {
            ["red", "blue"]
        };
        assert_eq!(
            [aot.get_left_pick().as_str(), aot.get_right_pick().as_str()],
            picks
        );
        for (name, expected) in ["left-pick", "right-pick"].into_iter().zip(picks) {
            assert_eq!(interpreted.get(name)?, Value::String(expected.into()));
        }
        Ok((
            xrack_assets::decode_png(&png)?,
            [
                after.color_draws - before.color_draws,
                after.color_instances - before.color_instances,
                after.culled_instances - before.culled_instances,
            ],
            [
                renderer.scene_mesh_uploads(),
                renderer.scene_instance_uploads(),
            ],
        ))
    };
    let pixel = |image: &xrack_assets::Raster, x, y| -> [u8; 4] {
        let offset = 4 * (WIDTH * y + x);
        std::array::from_fn(|index| image.rgba[offset + index])
    };
    let difference = |a: &xrack_assets::Raster, b: &xrack_assets::Raster| -> u8 {
        a.rgba[..VIEW_BYTES]
            .iter()
            .zip(&b.rgba[..VIEW_BYTES])
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap_or_default()
    };
    let base = Frame::default();
    let (sorted, sorted_counts, _) = render(base)?;
    let (sorted_reverse, _, _) = render(Frame {
        reversed: true,
        ..base
    })?;
    assert_eq!(sorted.size, [480, 344]);
    assert!(
        difference(&sorted, &sorted_reverse) > 20,
        "submesh ties follow submission order"
    );

    let (near, _, near_uploads) = render(Frame {
        red_depth_bias: -0.8,
        cache: true,
        ..base
    })?;
    let (far, _, far_uploads) = render(Frame {
        red_depth_bias: 0.8,
        cache: true,
        ..base
    })?;
    // Measure where only the red and blue sheets overlap.
    let near_pixel = pixel(&near, 185, 98);
    let far_pixel = pixel(&far, 185, 98);
    assert!(near_pixel[0].saturating_sub(far_pixel[0]) > 20);
    assert!(far_pixel[2].saturating_sub(near_pixel[2]) > 20);
    assert_eq!(near_uploads, far_uploads);
    let (far_reordered, _, _) = render(Frame {
        red_depth_bias: 0.8,
        cache: true,
        reversed: true,
        ..base
    })?;
    assert_eq!(difference(&far, &far_reordered), 0);

    let enabled = Frame {
        weighted: true,
        ..base
    };
    let (weighted, batches, _) = render(enabled)?;
    let (weighted_reverse, reverse_batches, _) = render(Frame {
        reversed: true,
        ..enabled
    })?;
    assert_eq!(sorted_counts, [4, 4, 1]);
    assert_eq!(
        batches,
        [3, 4, 1],
        "the two visible sheets share one instanced draw"
    );
    assert_eq!(batches, reverse_batches);
    let reorder_error = difference(&weighted, &weighted_reverse);
    assert!(
        reorder_error <= 1,
        "reordering changes weighted pixels by {reorder_error}"
    );
    let (weighted_bias, biased_batches, _) = render(Frame {
        red_depth_bias: -0.8,
        ..enabled
    })?;
    assert!(difference(&weighted, &weighted_bias) <= 1);
    assert_eq!(biased_batches, batches);
    let left = pixel(&weighted, 185, 98);
    let right = pixel(&weighted, 295, 98);
    assert!(
        left[0] > left[2] && right[2] > right[0],
        "per-pixel depth: {left:?} and {right:?}"
    );

    let (occluder_only, _, _) = render(Frame {
        offscreen: true,
        ..enabled
    })?;
    assert_eq!(pixel(&weighted, 240, 150), pixel(&occluder_only, 240, 150));
    let hd = Frame {
        smooth: true,
        hdr: true,
        ..enabled
    };
    let (hdr, _, _) = render(hd)?;
    let (hdr_reverse, _, _) = render(Frame {
        reversed: true,
        ..hd
    })?;
    let hdr_error = difference(&hdr, &hdr_reverse);
    assert!(hdr_error <= 1, "HDR/MSAA reorder difference: {hdr_error}");

    let exact = Frame {
        linked: true,
        ..base
    };
    let (linked, counts, _) = render(exact)?;
    assert_eq!(counts, batches);
    let (multisampled_linked, _, _) = render(Frame {
        smooth: true,
        hdr: true,
        ..exact
    })?;
    if linked_msaa_capable {
        let msaa = Frame {
            smooth: true,
            hdr: true,
            ..exact
        };
        let (reordered, _, _) = render(Frame {
            reversed: true,
            ..msaa
        })?;
        assert!(difference(&multisampled_linked, &reordered) <= 1);
        assert!(
            difference(&hdr, &multisampled_linked) > 4,
            "the multisampled path must resolve ordered fragments"
        );
        let (reversed_depth, _, _) = render(Frame {
            reverse_depth: true,
            ..msaa
        })?;
        for x in [185, 295] {
            let forward = pixel(&multisampled_linked, x, 98);
            let reverse = pixel(&reversed_depth, x, 98);
            assert!(
                forward
                    .into_iter()
                    .zip(reverse)
                    .all(|(a, b)| a.abs_diff(b) <= 2)
            );
        }
    } else {
        assert_eq!(difference(&hdr, &multisampled_linked), 0);
    }
    if linked_capable {
        let (opposite_rows, _, _) = render(Frame {
            reversed: true,
            ..exact
        })?;
        let (opposite_depth, _, _) = render(Frame {
            reverse_depth: true,
            ..exact
        })?;
        assert_eq!(difference(&linked, &opposite_rows), 0);
        // Reverse-Z can round coincident samples differently only at the
        // crossing line. Check the interiors on both sides.
        for (x, reference) in [(185, &near), (295, &far)] {
            let expected = pixel(reference, x, 98);
            let normal = pixel(&linked, x, 98);
            let reversed = pixel(&opposite_depth, x, 98);
            assert!(
                normal
                    .into_iter()
                    .zip(expected)
                    .all(|(a, b)| a.abs_diff(b) <= 2),
                "{normal:?} vs {expected:?}"
            );
            assert!(
                normal
                    .into_iter()
                    .zip(reversed)
                    .all(|(a, b)| a.abs_diff(b) <= 2)
            );
        }
        assert_eq!(pixel(&linked, 240, 150), pixel(&occluder_only, 240, 150));
        let (linked_hdr, _, _) = render(Frame { hdr: true, ..exact })?;
        let (linked_hdr_reversed, _, _) = render(Frame {
            hdr: true,
            reversed: true,
            ..exact
        })?;
        assert_eq!(difference(&linked_hdr, &linked_hdr_reversed), 0);
    } else {
        assert!(difference(&weighted, &linked) <= 1);
    }
    let mut msaa_errors = [0, 0];
    for (hdr, error) in [false, true].into_iter().zip(&mut msaa_errors) {
        let single = Frame {
            hdr,
            single: true,
            ..hd
        };
        let (single_weighted, _, _) = render(single)?;
        let (single_sorted, _, _) = render(Frame {
            weighted: false,
            ..single
        })?;
        *error = difference(&single_weighted, &single_sorted);
        let (single_linked, _, _) = render(Frame {
            linked: true,
            weighted: false,
            ..single
        })?;
        let linked_error = difference(&single_linked, &single_sorted);
        assert!(
            linked_error <= 2,
            "linked coverage against opaque MSAA edges: {linked_error}, HDR={hdr}"
        );
        assert!(
            *error <= 2,
            "one layer per MSAA sample follows source-over: {error}, HDR={hdr}"
        );
    }
    eprintln!(
        "Weighted OIT batched {sorted_counts:?} → {batches:?}; reordering error {reorder_error}, HDR/MSAA {hdr_error}, LDR/HDR MSAA edges {msaa_errors:?}"
    );
    Ok(())
}

#[test]
fn linked_transparency_sorts_samples_on_both_sides_of_a_pixel_center() -> TestResult {
    const NAME: &str = "examples/puzzle3d/transparency.xr";
    // An odd viewport places the intersection of the two sheets at x=240.5.
    let source = std::fs::read_to_string(NAME)?.replace("width <- 480px;", "width <- 481px;");
    let prepared = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&prepared.module, NAME, None)?;
    let app = program.create("TransparencyDemo")?;
    let mut view = PreviewScene::new(Box::new(app.clone()));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let limits = renderer.device.limits();
    if !renderer
        .adapter
        .get_downlevel_capabilities()
        .flags
        .contains(
            wgpu::DownlevelFlags::FRAGMENT_WRITABLE_STORAGE
                | wgpu::DownlevelFlags::READ_ONLY_DEPTH_STENCIL
                | wgpu::DownlevelFlags::MULTISAMPLED_SHADING,
        )
        || limits.max_storage_buffers_per_shader_stage < 5
        || limits.max_sampled_textures_per_shader_stage < 17
        || limits.max_inter_stage_shader_variables < 15
    {
        return Ok(());
    }
    let mut render = |bias: f64, linked: bool| -> TestResult<[[u8; 4]; 3]> {
        app.set("smooth", Value::Bool(true))?;
        app.set("linked", Value::Bool(linked))?;
        app.set("red-depth-bias", Value::Float(bias))?;
        let before = renderer.scene_draw_stats();
        let raster = xrack_assets::decode_png(view.render(&mut renderer)?)?;
        assert_eq!(raster.size[0], 481);
        let after = renderer.scene_draw_stats();
        assert_eq!(
            after.linked_transparency_composites - before.linked_transparency_composites,
            u64::from(linked)
        );
        Ok([239, 240, 241].map(|x| raster.rgba.as_chunks::<4>().0[481 * 98 + x]))
    };
    let red_over_blue = render(-0.8, false)?;
    let blue_over_red = render(0.8, false)?;
    let actual = render(0.0, true)?;
    let compare = |pixel: [u8; 4], expected: [u8; 4]| {
        assert!(
            pixel
                .into_iter()
                .zip(expected)
                .all(|(a, b)| a.abs_diff(b) <= 2),
            "{pixel:?} vs {expected:?}"
        );
    };
    compare(actual[0], red_over_blue[0]);
    compare(actual[2], blue_over_red[2]);
    let linear = |pixel: [u8; 4]| {
        xrack_runtime::scene3d::linear_color(xrack_runtime::Color(u32::from_be_bytes(pixel)))
    };
    let left = linear(red_over_blue[1]);
    let right = linear(blue_over_red[1]);
    let expected = std::array::from_fn(|i| {
        if i == 3 {
            return 255;
        }
        let linear = 0.5 * (left[i] + right[i]);
        let encoded = if linear <= 0.0031308 {
            12.92 * linear
        } else {
            1.055 * linear.powf(1.0 / 2.4) - 0.055
        };
        (encoded * 255.0).round() as u8
    });
    compare(actual[1], expected);
    Ok(())
}

#[test]
fn linked_transparency_compacts_scissored_heads_and_reuses_them_when_moved() -> TestResult {
    use transparency_ui::TransparencyDemo;
    use xrack_runtime::Length;

    const NAME: &str = "examples/puzzle3d/transparency.xr";
    const SIZE: [usize; 2] = [480, 248];
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("TransparencyDemo")?;
    let app = TransparencyDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let flags = renderer.adapter.get_downlevel_capabilities().flags;
    let limits = renderer.device.limits();
    if !flags.contains(
        wgpu::DownlevelFlags::FRAGMENT_WRITABLE_STORAGE
            | wgpu::DownlevelFlags::READ_ONLY_DEPTH_STENCIL,
    ) || limits.max_storage_buffers_per_shader_stage < 5
        || limits.max_sampled_textures_per_shader_stage < 17
    {
        return Ok(());
    }
    let msaa = flags.contains(wgpu::DownlevelFlags::MULTISAMPLED_SHADING)
        && limits.max_inter_stage_shader_variables >= 15;
    let mut frame = |smooth, x, width, clipped| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing transparency demo")?;
        app.set_linked(true);
        app.set_smooth(smooth);
        app.set_clipped(clipped);
        app.set_clip_x(Length(x));
        app.set_clip_width(Length(width));
        for (name, value) in [("linked", true), ("smooth", smooth), ("clipped", clipped)] {
            dynamic.set(name, Value::Bool(value))?;
        }
        dynamic.set("clip-x", Value::Length(Length(x)))?;
        dynamic.set("clip-width", Value::Length(Length(width)))?;
        let before = renderer.scene_draw_stats().linked_transparency_composites;
        let png = aot.render(&mut renderer)?.to_vec();
        let stats = renderer.scene_draw_stats();
        assert_eq!(
            stats.linked_transparency_composites - before,
            u64::from(!clipped || width > 0.0)
        );
        assert_eq!(png, interpreted.render(&mut renderer)?);
        Ok((xrack_assets::decode_png(&png)?.rgba, stats))
    };

    for (smooth, samples) in [(false, 1u64), (true, 4u64)] {
        if smooth && !msaa {
            continue;
        }
        let (full, normal) = frame(smooth, 96.0, 208.0, false)?;
        let (first, crop) = frame(smooth, 96.0, 208.0, true)?;
        let (moved, pan) = frame(smooth, 192.0, 208.0, true)?;
        assert_eq!(
            normal.linked_transparency_bytes - crop.linked_transparency_bytes,
            ((SIZE[0] * SIZE[1] - 208 * 152) as u64) * samples * 4,
        );
        assert_eq!(
            crop.linked_transparency_bytes,
            pan.linked_transparency_bytes
        );
        assert_eq!(
            crop.linked_transparency_allocations,
            pan.linked_transparency_allocations
        );
        let background = full[..4].to_vec();
        let reference = full.as_chunks::<4>().0;
        for (left, image) in [(96, first), (192, moved)] {
            let output = image.as_chunks::<4>().0;
            let mut retained_transparency = 0;
            for y in 0..SIZE[1] {
                for x in 0..SIZE[0] {
                    let pixel = y * SIZE[0] + x;
                    let inside = (left..left + 208).contains(&x) && (48..200).contains(&y);
                    let expected = if inside {
                        &reference[pixel][..]
                    } else {
                        &background
                    };
                    assert_eq!(
                        output[pixel], expected,
                        "scissor {left} at {x},{y}, MSAA={smooth}"
                    );
                    retained_transparency += usize::from(inside && expected != background);
                }
            }
            assert!(retained_transparency > 8000);
        }
        let (_, empty) = frame(smooth, 192.0, 0.0, true)?;
        assert_eq!(
            pan.linked_transparency_allocations,
            empty.linked_transparency_allocations
        );
    }

    // Each of the 4x samples in this raster would need a head, exhausting
    // the whole work budget even before allocating a fragment. A crop fits.
    if msaa {
        let source = source.replace(
            "camera <- \"eye\";",
            "camera <- \"eye\"; texture-width <- 2048; texture-height <- 2048;",
        );
        let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
        let (prepared, _) = xrack_interpreter::Program::from_module_with_file_resources(
            &preview.module,
            NAME,
            None,
        )?;
        let large = prepared.create("TransparencyDemo")?;
        large.set("linked", Value::Bool(true))?;
        large.set("smooth", Value::Bool(true))?;
        large.set("clip-x", Value::Length(Length(208.0)))?;
        large.set("clip-width", Value::Length(Length(64.0)))?;
        let mut view = PreviewScene::new(Box::new(large.clone()));
        let before = renderer.scene_draw_stats().linked_transparency_composites;
        view.render(&mut renderer)?;
        assert_eq!(renderer.scene_draw_stats().last_raster_size, [2048, 2048]);
        assert_eq!(
            renderer.scene_draw_stats().linked_transparency_composites,
            before
        );
        large.set("clipped", Value::Bool(true))?;
        let linked = xrack_assets::decode_png(view.render(&mut renderer)?)?;
        let after = renderer.scene_draw_stats();
        assert_eq!(after.linked_transparency_composites, before + 1);
        assert!(after.linked_transparency_bytes <= 64 * 1024 * 1024);
        large.set("linked", Value::Bool(false))?;
        large.set("weighted", Value::Bool(true))?;
        let weighted = xrack_assets::decode_png(view.render(&mut renderer)?)?;
        for x in [226, 254] {
            let offset = 4 * (480 * 98 + x);
            assert!(
                linked.rgba[offset..offset + 3]
                    .iter()
                    .zip(&weighted.rgba[offset..offset + 3])
                    .any(|(a, b)| a.abs_diff(*b) >= 4),
                "the cropped 4x raster must resolve ordered fragments"
            );
        }
    }
    Ok(())
}

#[test]
fn linked_transparency_uses_weighted_fallback_for_dense_fragment_lists() -> TestResult {
    const NAME: &str = "examples/puzzle3d/transparency.xr";
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;

    let capabilities = gpu.adapter.get_downlevel_capabilities().flags;
    let limits = gpu.device.limits();
    let linked_capable = capabilities.contains(
        wgpu::DownlevelFlags::FRAGMENT_WRITABLE_STORAGE
            | wgpu::DownlevelFlags::READ_ONLY_DEPTH_STENCIL,
    ) && limits.max_storage_buffers_per_shader_stage >= 5
        && limits.max_sampled_textures_per_shader_stage >= 14;
    let linked_msaa_capable = linked_capable
        && capabilities.contains(wgpu::DownlevelFlags::MULTISAMPLED_SHADING)
        && limits.max_inter_stage_shader_variables >= 15;
    let base = std::fs::read_to_string(NAME)?;
    for (layers, extent) in [(8, 16.0), (40, 0.16)] {
        // The first fills the global pool. The second only overflows the sort
        // bound at a small patch near the center of the image.
        let objects = (0..layers)
            .map(|index| {
                let color = if index % 2 == 0 { "#ff3838" } else { "#3864ff" };
                format!(
                    "TransparentActor {{ mesh: root.sheet, scale-x: {extent}, scale-y: {extent}, z: {}, color: {color}, ..root.defaults }}",
                    f64::from(index) * 0.025,
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        let source = base.replace(
            "model: root.models;",
            &format!("model: [root.camera, root.red, root.blue, {objects}];"),
        );
        let prepared = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
        let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
            &prepared.module,
            NAME,
            None,
        )?;
        let app = program.create("TransparencyDemo")?;
        app.set("weighted", Value::Bool(true))?;
        let mut view = PreviewScene::new(Box::new(app.clone()));
        for smooth in [false, true] {
            app.set("smooth", Value::Bool(smooth))?;
            app.set("linked", Value::Bool(false))?;
            let available = if smooth {
                linked_msaa_capable
            } else {
                linked_capable
            };
            let before = xrack_assets::decode_png(view.render(&mut gpu)?)?;
            app.set("linked", Value::Bool(true))?;
            let passes = gpu.scene_draw_stats().linked_transparency_composites;
            let after = xrack_assets::decode_png(view.render(&mut gpu)?)?;
            assert_eq!(
                gpu.scene_draw_stats().linked_transparency_composites - passes,
                u64::from(available)
            );
            let center = 4 * (480 * 124 + 240);
            assert!(
                before.rgba[center..center + 4]
                    .iter()
                    .zip(&after.rgba[center..center + 4])
                    .all(|(a, b)| a.abs_diff(*b) <= 2),
                "overflow changed compositing for {layers} coincident sheets",
            );
            if available && layers > 32 {
                let side = 4 * (480 * 98 + 185);
                assert!(
                    before.rgba[side..side + 4]
                        .iter()
                        .zip(&after.rgba[side..side + 4])
                        .any(|(a, b)| a.abs_diff(*b) >= 4),
                    "a local overflow must leave adjacent pixels on the linked path",
                );
            }
        }
    }
    Ok(())
}

#[test]
fn shader_cubemaps_keep_mips_alpha_and_share_uploads() -> TestResult {
    use shader_cubemap_ui::ShaderCubemapDemo;

    const NAME: &str = "examples/puzzle3d/shader_cubemap.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ShaderCubemapDemo")?;
    let app = ShaderCubemapDemo::new();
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
    let mut frame = || -> TestResult<_> {
        let png = generated.render(&mut aot_gpu)?;
        assert_eq!(png, interpreted.render(&mut interpreter_gpu)?);
        assert_eq!(
            aot_gpu.scene_draw_stats().scene_image_uploads,
            interpreter_gpu.scene_draw_stats().scene_image_uploads,
        );
        assert_eq!(
            aot_gpu.scene_draw_stats().scene_image_uploads,
            2,
            "the cubemap and the 2D texture are each uploaded once across both shader stages"
        );
        let image = xrack_assets::decode_png(png)?;
        let sample = |x: usize| -> TestResult<[u8; 3]> {
            let offset = (100 * 448 + x) * 4;
            Ok(image.rgba[offset..offset + 3].try_into()?)
        };
        let material = sample(112)?;
        let effect = sample(336)?;
        for (a, b) in material.into_iter().zip(effect) {
            assert!(
                a.abs_diff(b) <= 2,
                "material {material:?}, effect {effect:?}"
            );
        }
        Ok(effect)
    };
    let mut app = weak.upgrade().ok_or("missing shader cubemap demo")?;
    for (face, channels) in [
        [true, false, false],
        [false, true, false],
        [false, false, true],
        [true, true, false],
        [false, true, true],
        [true, false, true],
    ]
    .into_iter()
    .enumerate()
    {
        app.set_face(face as f64);
        dynamic.set("face", Value::Float(face as f64))?;
        let color = frame()?;
        for (value, high) in color.into_iter().zip(channels) {
            assert!(
                if high {
                    (155..=194).contains(&value)
                } else {
                    value < 35
                },
                "face {face}: {color:?}"
            );
        }
    }
    app.set_mip(1.0);
    dynamic.set("mip", Value::Float(1.0))?;
    let mip = frame()?;
    assert!(mip[0] > 240 && mip[1] > 170 && mip[2] < 40, "mip: {mip:?}");
    app.set_cube_enabled(false);
    dynamic.set("cube-enabled", Value::Bool(false))?;
    let disabled = frame()?;
    assert!(
        disabled.into_iter().all(|value| (37..=52).contains(&value)),
        "{disabled:?}"
    );
    app.set_use_flat(true);
    dynamic.set("use-flat", Value::Bool(true))?;
    assert_ne!(frame()?, disabled);
    app.set_cube_enabled(true);
    dynamic.set("cube-enabled", Value::Bool(true))?;
    assert_ne!(frame()?, disabled);
    Ok(())
}

#[test]
fn node_opacity_fades_scene_subtrees_without_changing_mask_coverage() -> TestResult {
    use node_opacity_ui::NodeOpacityDemo;
    use xrack_runtime::scene3d::{MeshDepthCoverage, SceneObject};

    const NAME: &str = "examples/puzzle3d/node_opacity.xr";
    let prepared =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&prepared.module, NAME, None)?;
    let dynamic = program.create("NodeOpacityDemo")?;
    let app = NodeOpacityDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut frame = || -> TestResult<_> {
        let before = gpu.scene_draw_stats().material_depth_prepass_draws;
        let png = aot.render(&mut gpu)?.to_vec();
        let stats = gpu.scene_draw_stats();
        assert_eq!(png, interpreted.render(&mut gpu)?);
        let image = xrack_assets::decode_png(&png)?;
        let sample = |x: usize| -> TestResult<[u8; 3]> {
            let offset = (112 * 448 + x) * 4;
            Ok(image.rgba[offset..offset + 3].try_into()?)
        };
        let depth_draws = stats.material_depth_prepass_draws - before;
        Ok((sample(86)?, sample(148)?, stats, depth_draws))
    };
    let hits = |app: &NodeOpacityDemo, covered: &str| -> TestResult {
        let (cutout, front) = (app.get_cutout_hit(), app.get_covered_hit());
        assert_eq!(cutout.object_id, "back");
        assert_eq!(front.object_id, covered);
        assert_eq!(dynamic.get("cutout-hit")?, Value::Hit3D(cutout));
        assert_eq!(dynamic.get("covered-hit")?, Value::Hit3D(front));
        assert_eq!(app.get_collision_count(), 1);
        assert_eq!(dynamic.get("collision-count")?, Value::Int(1));
        Ok(())
    };
    let mut app = weak.upgrade().ok_or("missing node opacity demo")?;
    let initial = frame()?;
    assert_eq!((initial.0, initial.1), ([0, 0, 255], [255, 0, 0]));
    assert!(initial.2.shadow_atlas_bytes > 0);
    hits(&app, "front")?;
    let original = app.get_world();
    let front = original
        .objects()
        .iter()
        .find(|node| node.id == "front")
        .ok_or("missing opaque cutout")?;
    assert_eq!(
        front.mesh.materials()[0].depth_coverage(),
        Some(MeshDepthCoverage::Mask)
    );

    app.set_group_opacity(0.5);
    dynamic.set("group-opacity", Value::Float(0.5))?;
    let half = frame()?;
    assert!(
        half.1
            .into_iter()
            .zip([188, 0, 188])
            .all(|(a, b)| a.abs_diff(b) <= 1)
    );
    assert!(
        half.3 < initial.3,
        "a blended cutout leaves the opaque depth prepass"
    );
    hits(&app, "front")?;
    app.set_child_opacity(0.5);
    dynamic.set("child-opacity", Value::Float(0.5))?;
    let quarter = frame()?;
    assert_eq!(quarter.0, initial.0);
    assert!(
        quarter
            .1
            .into_iter()
            .zip([137, 0, 225])
            .all(|(a, b)| a.abs_diff(b) <= 1)
    );
    assert_eq!(
        quarter.2.mesh_vertex_bytes_uploaded,
        half.2.mesh_vertex_bytes_uploaded
    );
    assert_eq!(quarter.2.scene_image_uploads, half.2.scene_image_uploads);
    let faded = app.get_world();
    let front = faded
        .objects()
        .iter()
        .find(|node| node.id == "front")
        .ok_or("missing faded cutout")?;
    assert_eq!(front.opacity(), 0.25);
    assert_eq!(front.mesh.materials()[0].depth_coverage(), None);
    let tiles: Vec<_> = faded
        .objects()
        .iter()
        .filter(|node| node.id == "tiles")
        .map(SceneObject::opacity)
        .collect();
    assert_eq!(tiles, [0.2; 2]);
    hits(&app, "front")?;

    app.set_group_opacity(0.0);
    dynamic.set("group-opacity", Value::Float(0.0))?;
    let hidden = frame()?;
    assert_eq!((hidden.0, hidden.1), ([0, 0, 255], [0, 0, 255]));
    assert_eq!(app.get_world().objects().len(), 1);
    hits(&app, "back")?;
    assert_eq!(
        original
            .objects()
            .iter()
            .find(|node| node.id == "front")
            .ok_or("missing original snapshot")?
            .opacity(),
        1.0
    );
    Ok(())
}

#[test]
fn named_primary_color_supports_shader_writes_blending_and_publication() -> TestResult {
    use capture_data_outputs_ui::CaptureNamedPrimaryDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const SOURCE: &str = "examples/puzzle3d/capture_data_outputs.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let dynamic = program.create("CaptureNamedPrimaryDemo")?;
    let native = CaptureNamedPrimaryDemo::new();
    let weak = native.as_weak();
    let mut aot = PreviewScene::new(Box::new(native));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut app = weak.upgrade().ok_or("missing primary attachment demo")?;
    let mut frame = || -> TestResult<_> {
        let png = aot.render(&mut gpu)?;
        assert_eq!(png, interpreted.render(&mut other)?);
        let image = xrack_assets::decode_png(png)?;
        let pixels: [[u8; 4]; 3] = [40, 120, 200].map(|x| {
            let offset = (image.size[0] as usize * 40 + x) * 4;
            std::array::from_fn(|channel| image.rgba[offset + channel])
        });
        let counts = |renderer: &Renderer| {
            let stats = renderer.scene_draw_stats();
            [stats.scene_capture_passes, stats.scene_capture_mrt_passes]
        };
        let work = counts(&gpu);
        assert_eq!(work, counts(&other));
        Ok((pixels, work))
    };
    let (original, start) = frame()?;
    assert_eq!(original[..2], [[137, 188, 0, 255]; 2]);
    assert_eq!(original[2], [128, 0, 0, 255]);
    assert!(
        start[1] > 0,
        "primary color and data must share an MRT pass"
    );
    assert_eq!(frame()?, (original, start));

    app.set_red_only(true);
    dynamic.set("red-only", true.into())?;
    let (masked, joined) = frame()?;
    assert_eq!(masked[..2], [[137, 64, 0, 255]; 2]);
    assert_eq!(masked[2], original[2]);
    assert!(joined[1] > start[1]);

    app.set_combine(false);
    dynamic.set("combine", false.into())?;
    let (split, separate) = frame()?;
    assert_eq!(split, masked);
    assert_eq!(separate[1], joined[1]);
    assert_eq!(separate[0] - joined[0], 2);
    assert_eq!(frame()?, (split, separate));

    app.set_rename_primary(true);
    dynamic.set("rename-primary", true.into())?;
    let (missing, _) = frame()?;
    assert_eq!(missing[..2], [[0, 0, 0, 255]; 2]);
    assert_eq!(missing[2], original[2]);
    app.set_rename_primary(false);
    dynamic.set("rename-primary", false.into())?;
    assert_eq!(frame()?.0, masked);
    Ok(())
}

#[test]
fn dispersive_refraction_samples_three_paths_without_an_extra_capture() -> TestResult {
    const NAME: &str = "examples/puzzle3d/dispersion.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("DispersionDemo")?;
    let app = dispersion_ui::DispersionDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;

    let mut render = |dispersed, yaw, msaa, show_glass| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing dispersion demo")?;
        app.set_dispersed(dispersed);
        app.set_yaw(yaw);
        app.set_msaa(msaa);
        app.set_show_glass(show_glass);
        for (name, value) in [
            ("dispersed", Value::Bool(dispersed)),
            ("yaw", Value::Float(yaw)),
            ("msaa", Value::Bool(msaa)),
            ("show-glass", Value::Bool(show_glass)),
        ] {
            dynamic.set(name, value)?;
        }
        let before = renderer.scene_draw_stats();
        let png = aot.render(&mut renderer)?.to_vec();
        let after = renderer.scene_draw_stats();
        assert!(png.as_slice() == interpreted.render(&mut renderer)?);
        assert_eq!(
            after.color_draws - before.color_draws,
            1 + u64::from(show_glass)
        );
        assert_eq!(
            after.transmission_captures - before.transmission_captures,
            u64::from(show_glass)
        );
        assert_eq!(
            after.volume_depth_captures - before.volume_depth_captures,
            u64::from(show_glass)
        );
        assert_eq!(
            after.transmission_mip_passes - before.transmission_mip_passes,
            0
        );
        assert_eq!(
            after.multisample_resolves - before.multisample_resolves,
            u64::from(msaa)
        );
        Ok(xrack_assets::decode_png(&png)?)
    };
    let background = render(false, 32.0, false, false)?;
    let reference = render(false, 32.0, false, true)?;
    let dispersed = render(true, 32.0, false, true)?;
    let msaa = render(true, 32.0, true, true)?;
    let face_on = render(true, 0.0, false, true)?;
    let face_reference = render(false, 0.0, false, true)?;

    let pixel = |image: &xrack_assets::Raster, x: usize, y: usize| -> [u8; 3] {
        let start = 4 * (460 * y + x);
        [
            image.rgba[start],
            image.rgba[start + 1],
            image.rgba[start + 2],
        ]
    };
    let linear = |value: u8| {
        let srgb = f64::from(value) / 255.0;
        if srgb <= 0.04045 {
            srgb / 12.92
        } else {
            ((srgb + 0.055) / 1.055).powf(2.4)
        }
    };
    let encoded = |value: f64| {
        (255.0
            * if value <= 0.0031308 {
                value * 12.92
            } else {
                1.055 * value.powf(1.0 / 2.4) - 0.055
            })
        .round() as u8
    };
    let (sin, cos) = 32.0_f64.to_radians().sin_cos();
    let shifts = [1.36_f64, 1.6, 1.84].map(|ior| {
        let eta = ior.recip();
        let coefficient = eta * cos - (1.0 - (eta * sin).powi(2)).sqrt();
        let dx = coefficient * sin;
        let dz = -eta + coefficient * cos;
        let mesh_distance = ((cos * dx - sin * dz) / 3.6).hypot((sin * dx + cos * dz) / 2.3);
        dx / mesh_distance * 40.0
    });
    let mut separated = 0;
    let mut separated_msaa = 0;
    for (x, y) in (85..140).flat_map(|y| (205..291).map(move |x| (x, y))) {
        assert_eq!(pixel(&face_on, x, y), pixel(&face_reference, x, y));
        let neutral = pixel(&reference, x, y);
        assert_eq!(neutral, [neutral[1]; 3]);
        let split = pixel(&dispersed, x, y);
        assert_eq!(neutral[1], split[1], "the green ray keeps the authored IOR");
        let expected = shifts.map(|shift| {
            let position = x as f64 + shift;
            let left = position.floor() as usize;
            let a = linear(pixel(&background, left, y)[0]);
            let b = linear(pixel(&background, left + 1, y)[0]);
            encoded(a + (b - a) * position.fract())
        });
        assert!(
            split
                .into_iter()
                .zip(expected)
                .all(|(a, b)| a.abs_diff(b) <= 3),
            "RGB at {x}/{y}: {split:?}, expected {expected:?}"
        );
        separated += usize::from(split != [split[1]; 3]);
        let multisampled = pixel(&msaa, x, y);
        separated_msaa += usize::from(multisampled != [multisampled[1]; 3]);
    }
    assert!(separated > 1_000);
    assert!(separated_msaa > 1_000);
    eprintln!(
        "RGB shifts {shifts:?}; {separated} single-sample and {separated_msaa} MSAA dispersed pixels"
    );
    Ok(())
}

#[test]
fn volume_glass_projects_refracted_rays_and_attenuates_in_world_units() -> TestResult {
    const NAME: &str = "examples/puzzle3d/volume.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("VolumeDemo")?;
    let app = volume_ui::VolumeDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    #[derive(Clone, Copy, PartialEq)]
    enum Occlusion {
        None,
        Cover,
        RefractionBlocker,
    }
    let mut render = |depth: f64,
                      yaw: f64,
                      volume: bool,
                      patterned: bool,
                      occlusion: Occlusion,
                      msaa: bool|
     -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing volume example")?;
        let occlude = occlusion == Occlusion::Cover;
        let blocker = occlusion == Occlusion::RefractionBlocker;
        app.set_depth_scale(depth);
        app.set_yaw(yaw);
        app.set_volume(volume);
        app.set_patterned(patterned);
        app.set_occlude(occlude);
        app.set_refraction_blocker(blocker);
        app.set_msaa(msaa);
        for (name, value) in [
            ("depth-scale", Value::Float(depth)),
            ("yaw", Value::Float(yaw)),
            ("volume", Value::Bool(volume)),
            ("patterned", Value::Bool(patterned)),
            ("occlude", Value::Bool(occlude)),
            ("refraction-blocker", Value::Bool(blocker)),
            ("msaa", Value::Bool(msaa)),
        ] {
            dynamic.set(name, value)?;
        }
        let before = renderer.scene_draw_stats();
        let png = aot.render(&mut renderer)?.to_vec();
        let after = renderer.scene_draw_stats();
        assert!(png.as_slice() == interpreted.render(&mut renderer)?);
        assert_eq!(
            after.transmission_captures - before.transmission_captures,
            1
        );
        assert_eq!(
            after.transmission_mip_passes - before.transmission_mip_passes,
            0
        );
        assert_eq!(
            after.color_draws - before.color_draws,
            (if volume { 2 } else { 1 })
                + u64::from(patterned)
                + u64::from(occlusion != Occlusion::None)
        );
        assert_eq!(
            after.volume_depth_captures - before.volume_depth_captures,
            u64::from(volume)
        );
        Ok(xrack_assets::decode_png(&png)?)
    };

    let initial = render(1.0, 0.0, true, false, Occlusion::None, false)?;
    let stretched = render(1.5, 0.0, true, false, Occlusion::None, false)?;
    let pixel = |frame: &xrack_assets::Raster, x: usize, y: usize| {
        let start = 4 * (460 * y + x);
        [
            frame.rgba[start],
            frame.rgba[start + 1],
            frame.rgba[start + 2],
        ]
    };
    let srgb = |linear: f64| -> u8 {
        (255.0
            * if linear <= 0.0031308 {
                12.92 * linear
            } else {
                1.055 * linear.powf(1.0 / 2.4) - 0.055
            })
        .round() as u8
    };
    for (frame, scale) in [(&initial, 1.0), (&stretched, 1.5)] {
        for (x, path) in [
            (144, 64.0 / 255.0),
            (184, 1.0),
            (276, 2.0 * 64.0 / 255.0),
            (316, 2.0),
        ] {
            let expected = [0.25_f64, 0.5, 0.8].map(|channel| srgb(channel.powf(path * scale)));
            let sampled = pixel(frame, x, 112);
            assert!(
                sampled
                    .into_iter()
                    .zip(expected)
                    .all(|(a, b)| a.abs_diff(b) <= 2),
                "volume thicken at x={x} scale={scale}: {sampled:?} expected {expected:?}"
            );
        }
    }
    let volume = render(1.0, 24.0, true, true, Occlusion::None, false)?;
    let thin = render(1.0, 24.0, false, true, Occlusion::None, false)?;
    let shifted = (88..138)
        .flat_map(|y| (133..172).map(move |x| (x, y)))
        .filter(|&(x, y)| pixel(&volume, x, y)[0] > pixel(&thin, x, y)[0].saturating_add(20))
        .count();
    assert!(
        shifted > 200,
        "only a displaced ray would brighten {shifted} previously dark pixels"
    );

    let linear = |channel: u8| -> f64 {
        let encoded = f64::from(channel) / 255.0;
        if encoded <= 0.04045 {
            encoded / 12.92
        } else {
            ((encoded + 0.055) / 1.055).powf(2.4)
        }
    };
    let (sin, cos) = 24.0_f64.to_radians().sin_cos();
    let eta = 2.0 / 3.0;
    let coefficient = eta * cos - (1.0 - eta * eta * sin * sin).sqrt();
    let dx = coefficient * sin;
    let dz = -eta + coefficient * cos;
    let local_x = (cos * dx - sin * dz) * 0.5;
    let local_z = sin * dx + cos * dz;
    let path = local_x.hypot(local_z).recip();
    let attenuation = [0.25_f64, 0.5, 0.8].map(|color| color.powf(path));
    for msaa in [false, true] {
        let guarded = render(1.0, 24.0, true, true, Occlusion::RefractionBlocker, msaa)?;
        let guarded_count = (103..120)
            .flat_map(|y| (193..197).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let reference = pixel(&thin, x, y);
                let entry =
                    std::array::from_fn::<_, 3, _>(|i| srgb(linear(reference[i]) * attenuation[i]));
                let protected = pixel(&guarded, x, y);
                let displaced = pixel(&volume, x, y);
                protected
                    .into_iter()
                    .zip(entry)
                    .all(|(a, b)| a.abs_diff(b) <= 3)
                    && displaced
                        .into_iter()
                        .zip(entry)
                        .any(|(a, b)| a.abs_diff(b) > 20)
            })
            .count();
        assert!(
            guarded_count >= 5,
            "MSAA {msaa} protected {guarded_count} glass pixels from the foreground"
        );
        eprintln!(
            "volume depth guard fell back to the entry pixel {guarded_count} times with MSAA={msaa}"
        );
    }

    let cover_volume = render(1.0, 0.0, true, false, Occlusion::Cover, false)?;
    let cover_thin = render(1.0, 0.0, false, false, Occlusion::Cover, false)?;
    assert_eq!(pixel(&cover_volume, 174, 112), pixel(&cover_thin, 174, 112));
    assert_ne!(pixel(&cover_volume, 174, 112), pixel(&initial, 174, 112));
    eprintln!(
        "volume red at two glTF node scales: {:?}, thicker instance: {:?}; refracted pixels {shifted}",
        [pixel(&initial, 184, 112)[0], pixel(&initial, 316, 112)[0]],
        [
            pixel(&stretched, 184, 112)[0],
            pixel(&stretched, 316, 112)[0]
        ]
    );
    Ok(())
}

#[test]
fn thin_transmission_keeps_coverage_and_reuses_opaque_color_in_both_backends() -> TestResult {
    const NAME: &str = "examples/puzzle3d/transmission.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("TransmissionDemo")?;
    let app = transmission_ui::TransmissionDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;

    #[derive(Clone, Copy)]
    struct View {
        clear: bool,
        frost: bool,
        overlay: bool,
        optical_overlay: bool,
        weighted: bool,
        hdr: bool,
        msaa: bool,
        scale: f64,
    }
    let baseline = View {
        clear: false,
        frost: false,
        overlay: false,
        optical_overlay: false,
        weighted: true,
        hdr: false,
        msaa: false,
        scale: 1.0,
    };
    let mut render = |view: View| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing transmission demo")?;
        app.set_clear_glass(view.clear);
        app.set_frost(view.frost);
        app.set_overlay(view.overlay);
        app.set_optical_overlay(view.optical_overlay);
        app.set_weighted(view.weighted);
        app.set_hdr(view.hdr);
        app.set_msaa(view.msaa);
        app.set_aa_scale(view.scale);
        for (name, value) in [
            ("clear-glass", Value::Bool(view.clear)),
            ("frost", Value::Bool(view.frost)),
            ("overlay", Value::Bool(view.overlay)),
            ("optical-overlay", Value::Bool(view.optical_overlay)),
            ("weighted", Value::Bool(view.weighted)),
            ("hdr", Value::Bool(view.hdr)),
            ("msaa", Value::Bool(view.msaa)),
            ("aa-scale", Value::Float(view.scale)),
        ] {
            dynamic.set(name, value)?;
        }
        let before = renderer.scene_draw_stats();
        let png = aot.render(&mut renderer)?.to_vec();
        let after = renderer.scene_draw_stats();
        assert!(png.as_slice() == interpreted.render(&mut renderer)?);
        assert_eq!(
            after.transmission_captures - before.transmission_captures,
            u64::from(view.clear || view.frost || (view.overlay && view.optical_overlay))
        );
        assert_eq!(
            after.transmission_mip_passes - before.transmission_mip_passes,
            if view.frost { 6 } else { 0 }
        );
        assert_eq!(
            after.transparency_composites - before.transparency_composites,
            u64::from(view.overlay && view.weighted)
        );
        assert_eq!(
            after.multisample_resolves - before.multisample_resolves,
            u64::from(view.msaa && view.scale == 1.0)
        );
        assert_eq!(
            after.supersample_resolves - before.supersample_resolves,
            u64::from(view.scale > 1.0)
        );
        assert_eq!(
            after.hdr_resolves - before.hdr_resolves,
            u64::from(view.hdr)
        );
        assert_eq!(
            after.color_draws - before.color_draws,
            1 + u64::from(view.clear) + u64::from(view.frost) + u64::from(view.overlay)
        );
        Ok((
            xrack_assets::decode_png(&png)?,
            renderer.scene_mesh_uploads(),
        ))
    };

    let (opaque, _) = render(baseline)?;
    let (clear, _) = render(View {
        clear: true,
        ..baseline
    })?;
    let full = View {
        clear: true,
        frost: true,
        ..baseline
    };
    let (frost, _) = render(full)?;
    let (combined, uploads) = render(View {
        msaa: true,
        hdr: true,
        overlay: true,
        ..full
    })?;
    let (supersampled, later_uploads) = render(View {
        scale: 1.5,
        hdr: true,
        overlay: true,
        ..full
    })?;
    assert_eq!(uploads, later_uploads);
    assert_ne!(combined.rgba, supersampled.rgba);
    let transparent = View {
        overlay: true,
        optical_overlay: true,
        ..baseline
    };
    let (weighted, _) = render(transparent)?;
    let (sorted, _) = render(View {
        weighted: false,
        ..transparent
    })?;
    let _ = render(full)?;
    let pixel = |frame: &xrack_assets::Raster, x: usize, y: usize| {
        let start = 4 * (480 * y + x);
        [
            frame.rgba[start],
            frame.rgba[start + 1],
            frame.rgba[start + 2],
        ]
    };
    for y in [83, 125, 152] {
        assert_eq!(pixel(&clear, 105, y), pixel(&opaque, 105, y));
        assert_ne!(pixel(&clear, 165, y), pixel(&opaque, 165, y));
        assert_eq!(pixel(&frost, 105, y), pixel(&clear, 105, y));
    }
    for x in [295, 320, 350] {
        assert_eq!(
            pixel(&frost, x, 85),
            pixel(&opaque, x, 85),
            "alpha mask leaves the top half clear"
        );
    }
    let original = pixel(&opaque, 239, 120);
    let covered = pixel(&sorted, 239, 120);
    let oit = pixel(&weighted, 239, 120);
    assert!(original[0].abs_diff(covered[0]) <= 1);
    assert!(original[1].saturating_sub(covered[1]) > 5);
    assert!(
        covered
            .into_iter()
            .zip(oit)
            .all(|(a, b)| a.abs_diff(b) <= 2)
    );

    use xrack_runtime::{Length, Point2D, scene3d::pick_camera};
    for preview in [&aot, &interpreted] {
        let (view, _) = inspect(preview)?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(scene)) = view.properties.get("model")
        else {
            return Err("missing transmission scene".into());
        };
        let viewport = Point2D::new(Length(480.0), Length(240.0));
        let pick = |x, y| {
            pick_camera(
                scene,
                "eye",
                viewport,
                Point2D::new(Length(x), Length(y)),
                None,
            )
        };
        assert_eq!(pick(105.0, 83.0), "clear");
        assert_eq!(pick(330.0, 85.0), "wall");
        assert_eq!(pick(330.0, 154.0), "frost");
    }
    let contrast = |frame: &xrack_assets::Raster| -> u64 {
        (137..174)
            .flat_map(|y| (297..369).map(move |x| (x, y)))
            .map(|(x, y)| u64::from(pixel(frame, x, y)[0].abs_diff(pixel(frame, x + 1, y)[0])))
            .sum()
    };
    let before = contrast(&opaque);
    let after = contrast(&frost);
    assert!(
        after * 5 < before,
        "frosted checkerboard contrast {before} → {after}"
    );
    eprintln!(
        "thin transmission checkerboard contrast {before} → {after}, frost sample {:?}",
        pixel(&frost, 330, 154)
    );
    Ok(())
}

#[test]
fn transparent_particle_batches_sort_on_gpu_in_both_backends() -> TestResult {
    use particle_affectors_ui::ParticleOrderDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const NAME: &str = "examples/puzzle3d/particle_affectors.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ParticleOrderDemo")?;
    let app = ParticleOrderDemo::new();
    let weak = app.as_weak();
    let mut generated = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut app = weak.upgrade().ok_or("missing particle sorting demo")?;
    let mut frame = |app: &mut ParticleOrderDemo, x: usize| -> TestResult<_> {
        for (name, value) in [
            ("sort-mode", Value::String(app.get_sort_mode())),
            ("bias", Value::Float(app.get_bias())),
            ("yaw", Value::Float(app.get_yaw())),
            ("weighted", Value::Bool(app.get_weighted())),
            ("affected", Value::Bool(app.get_affected())),
            ("ribbons", Value::Bool(app.get_ribbons())),
            ("models", Value::Bool(app.get_models())),
            ("mesh-launch", Value::Bool(app.get_mesh_launch())),
            ("population", Value::Int(app.get_population())),
            ("occluder", Value::Bool(app.get_occluder())),
        ] {
            dynamic.set(name, value)?;
        }
        let before = gpu.scene_draw_stats();
        let png = generated.render(&mut gpu)?.to_vec();
        assert_eq!(png, interpreted.render(&mut other)?);
        assert_eq!(gpu.scene_draw_stats(), other.scene_draw_stats());
        let image = xrack_assets::decode_png(&png)?;
        assert_eq!(image.size, [624, 412]);
        let index = (150 * 624 + x) * 4;
        let rgb: [u8; 3] = image.rgba[index..index + 3].try_into()?;
        let after = gpu.scene_draw_stats();
        Ok((
            rgb,
            after.particle_sort_dispatches - before.particle_sort_dispatches,
            after.particle_draws - before.particle_draws,
        ))
    };
    let red = |[r, _, b]: [u8; 3]| r.saturating_sub(b) > 12;
    let blue = |[r, _, b]: [u8; 3]| b.saturating_sub(r) > 12;
    for (mode, red_last, dispatches) in [
        ("none", false, 0),
        ("newest", true, 1),
        ("oldest", false, 1),
        ("distance", true, 1),
    ] {
        app.set_sort_mode(mode.into());
        let (color, sorts, draws) = frame(&mut app, 312)?;
        assert!(
            if red_last { red(color) } else { blue(color) },
            "{mode}: {color:?}"
        );
        assert_eq!((sorts, draws), (dispatches, 1), "{mode}");
    }

    app.set_bias(4.0);
    assert!(blue(frame(&mut app, 312)?.0));
    app.set_occluder(true);
    let blocked = frame(&mut app, 312)?.0;
    app.set_bias(0.0);
    assert_eq!(blocked, frame(&mut app, 312)?.0);
    app.set_occluder(false);
    app.set_yaw(180.0);
    assert!(blue(frame(&mut app, 312)?.0));
    app.set_yaw(0.0);
    app.set_affected(true);
    assert!(blue(frame(&mut app, 312)?.0));
    app.set_affected(false);

    // 260 keys occupy three tiles, so the ordering requires two merge passes.
    app.set_population(130);
    let (many, sorts, draws) = frame(&mut app, 312)?;
    assert!(
        red(many) && sorts == 3 && draws == 1,
        "{many:?}, {sorts}, {draws}"
    );
    app.set_mesh_launch(true);
    assert_eq!(frame(&mut app, 312)?.1, 3);
    app.set_mesh_launch(false);
    app.set_weighted(true);
    let (weighted, sorts, _) = frame(&mut app, 312)?;
    assert_eq!(sorts, 0);
    app.set_sort_mode("oldest".into());
    assert_eq!(weighted, frame(&mut app, 312)?.0);

    app.set_weighted(false);
    app.set_sort_mode("distance".into());
    app.set_population(1);
    app.set_ribbons(true);
    let (trail, sorts, _) = frame(&mut app, 321)?;
    assert!(red(trail) && sorts == 1, "{trail:?}, {sorts}");
    app.set_ribbons(false);
    app.set_models(true);
    let (model, sorts, _) = frame(&mut app, 312)?;
    assert_eq!(sorts, 1);
    app.set_bias(4.0);
    let (biased_model, sorts, _) = frame(&mut app, 312)?;
    assert_eq!(sorts, 1);
    assert_ne!(model, biased_model);
    Ok(())
}

#[test]
fn authored_textures_share_mips_geometry_and_alpha_picking_in_both_backends() -> TestResult {
    use authored_texture_ui::AuthoredTextureDemo;
    use xrack_runtime::scene3d::TextureColorSpace;

    const NAME: &str = "examples/puzzle3d/authored_texture.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("AuthoredTextureDemo")?;
    let app = AuthoredTextureDemo::new();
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
        pixels: xrack_assets::Raster,
        picked: String,
        gpu: [u64; 5],
        prepasses: u64,
        height_steps: Option<[u8; 2]>,
    }
    let mut draw = |repeat,
                    rotation,
                    bump,
                    cutout,
                    imported,
                    wrap: &str,
                    [pivot, flip_u, flip_v]: [bool; 3]|
     -> TestResult<Frame> {
        let mut app = weak.upgrade().ok_or("missing authored texture demo")?;
        app.set_repeat(repeat);
        app.set_rotation(rotation);
        app.set_bump(bump);
        app.set_cutout(cutout);
        app.set_imported(imported);
        app.set_wrap(wrap.into());
        app.set_offset_pivot(pivot);
        app.set_flip_u(flip_u);
        app.set_flip_v(flip_v);
        for (name, value) in [
            ("repeat", Value::Float(repeat)),
            ("rotation", Value::Float(rotation)),
            ("bump", Value::Bool(bump)),
            ("cutout", Value::Bool(cutout)),
            ("imported", Value::Bool(imported)),
            ("wrap", Value::String(wrap.into())),
            ("offset-pivot", Value::Bool(pivot)),
            ("flip-u", Value::Bool(flip_u)),
            ("flip-v", Value::Bool(flip_v)),
        ] {
            dynamic.set(name, value)?;
        }
        let png = aot.render(&mut gpu)?.to_vec();
        assert_eq!(png, interpreted.render(&mut preview_gpu)?);
        let picked = app.get_picked();
        assert_eq!(dynamic.get("picked")?, Value::String(picked.clone()));
        let (view, _) = inspect(&aot)?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(scene)) = view.properties.get("model")
        else {
            return Err("missing texture scene".into());
        };
        let panel = scene
            .iter()
            .find(|object| object.id == "panel")
            .ok_or("missing panel")?;
        let texture = panel.mesh.materials()[0]
            .base_texture
            .as_ref()
            .ok_or("missing color map")?;
        assert!(
            TextureColorSpace::ALL
                .iter()
                .all(|&color| texture.image.prepared_mips(color).is_some())
        );
        Ok(Frame {
            pixels: xrack_assets::decode_png(&png)?,
            picked,
            prepasses: gpu.scene_draw_stats().material_depth_prepass_draws,
            height_steps: panel.mesh.materials()[0]
                .pbr
                .as_ref()
                .and_then(|pbr| pbr.height_map.as_deref())
                .map(|map| map.samples),
            gpu: [
                gpu.scene_mesh_uploads(),
                gpu.scene_instance_uploads(),
                gpu.scene_draw_stats().material_mip_levels_uploaded,
                gpu.scene_shadow_passes(),
                gpu.scene_draw_stats().scene_image_uploads,
            ],
        })
    };
    let patch = |frame: &Frame, xs: std::ops::Range<usize>| {
        frame
            .pixels
            .rgba
            .chunks_exact(644 * 4)
            .skip(82)
            .take(141)
            .flat_map(|row| row[4 * xs.start..4 * xs.end].iter().copied())
            .collect::<Vec<_>>()
    };
    let origin = [false; 3];
    let offset = [true, false, false];
    let initial = draw(1.5, 0.0, true, false, false, "repeat", origin)?;
    assert_eq!(initial.picked, "panel");
    assert!(initial.gpu[2] > 0);
    let tiled = draw(3.8, 33.0, true, false, false, "mirror", origin)?;
    assert_ne!(patch(&initial, 145..285), patch(&tiled, 145..285));
    assert_eq!(
        tiled.gpu, initial.gpu,
        "UV changes reuse geometry, instances, textures and opaque shadows"
    );
    let pivoted = draw(3.8, 33.0, true, false, false, "mirror", offset)?;
    assert_ne!(patch(&tiled, 145..285), patch(&pivoted, 145..285));
    assert_eq!(pivoted.gpu, tiled.gpu);
    for flip in [[true, true, false], [true, false, true]] {
        let reflected = draw(3.8, 33.0, true, false, false, "mirror", flip)?;
        assert_ne!(patch(&reflected, 145..285), patch(&pivoted, 145..285));
        assert_eq!(reflected.gpu, tiled.gpu);
    }
    let flat = draw(3.8, 33.0, false, false, false, "mirror", origin)?;
    assert_ne!(patch(&tiled, 359..500), patch(&flat, 359..500));
    assert_eq!(flat.gpu, initial.gpu);

    let hole = draw(1.5, 0.0, true, true, false, "repeat", origin)?;
    assert_eq!(hole.picked, "backdrop");
    assert_ne!(patch(&hole, 145..285), patch(&initial, 145..285));
    assert!(hole.gpu[2] > initial.gpu[2] && hole.gpu[3] > initial.gpu[3]);
    assert_eq!(hole.gpu[0], initial.gpu[0]);
    let mask_at_origin = draw(1.5, 90.0, true, true, false, "clamp", origin)?;
    let mask_at_pivot = draw(1.5, 90.0, true, true, false, "clamp", offset)?;
    assert_eq!(mask_at_origin.picked, "backdrop");
    assert_eq!(mask_at_pivot.picked, "panel");
    let pixel = (153 * 644 + 217) * 4;
    assert_ne!(
        mask_at_origin.pixels.rgba[pixel..pixel + 4],
        mask_at_pivot.pixels.rgba[pixel..pixel + 4],
    );
    assert_eq!(mask_at_pivot.gpu[..3], mask_at_origin.gpu[..3]);
    assert_eq!(mask_at_pivot.gpu[4], mask_at_origin.gpu[4]);
    assert!(mask_at_pivot.gpu[3] > mask_at_origin.gpu[3]);

    let gltf = draw(1.5, 0.0, true, false, true, "repeat", origin)?;
    assert_ne!(patch(&gltf, 359..500), patch(&initial, 359..500));
    let gltf_flat = draw(1.5, 0.0, false, false, true, "repeat", origin)?;
    assert_ne!(patch(&gltf, 359..500), patch(&gltf_flat, 359..500));
    assert_eq!(
        gltf.gpu, gltf_flat.gpu,
        "the normal map never creates new imported vertex buffers"
    );
    let mut app = weak.upgrade().ok_or("missing opacity map demo")?;
    let unchanged = draw(1.5, 0.0, true, false, false, "repeat", origin)?;
    app.set_opacity_pattern(true);
    dynamic.set("opacity-pattern", Value::Bool(true))?;
    let patterned = draw(1.5, 0.0, true, false, false, "repeat", origin)?;
    assert_ne!(patch(&patterned, 145..285), patch(&initial, 145..285));
    assert!(
        patch(&patterned, 375..500) == patch(&unchanged, 375..500),
        "the right mesh keeps its material"
    );
    assert_ne!(
        patch(&patterned, 359..375),
        patch(&unchanged, 359..375),
        "the left panel leaves the default shadow pass"
    );
    assert_eq!(patterned.gpu[0], unchanged.gpu[0]);
    assert!(patterned.gpu[4] > unchanged.gpu[4]);

    app.set_shift_opacity(true);
    dynamic.set("shift-opacity", Value::Bool(true))?;
    let shifted = draw(1.5, 0.0, true, false, false, "repeat", origin)?;
    let [a, b] = [patterned.picked.as_str(), shifted.picked.as_str()];
    assert!(matches!(
        [a, b],
        ["panel", "backdrop"] | ["backdrop", "panel"]
    ));
    assert_ne!(patch(&patterned, 145..285), patch(&shifted, 145..285));
    assert_eq!(
        patterned.gpu[4], shifted.gpu[4],
        "offset reuses the packed data"
    );

    app.set_opacity_channel("r".into());
    dynamic.set("opacity-channel", Value::String("r".into()))?;
    let red = draw(1.5, 0.0, true, false, false, "repeat", origin)?;
    assert_eq!(red.picked, "panel");
    assert_ne!(patch(&red, 145..285), patch(&shifted, 145..285));
    assert_eq!(red.gpu[0], shifted.gpu[0]);

    app.set_panel_opacity(0.5);
    dynamic.set("panel-opacity", Value::Float(0.5))?;
    let faded = draw(1.5, 0.0, true, false, false, "repeat", origin)?;
    assert_ne!(patch(&red, 145..285), patch(&faded, 145..285));
    assert_eq!(
        red.gpu[4], faded.gpu[4],
        "scalar fade reuses the packed data"
    );
    app.set_opacity_channel("a".into());
    dynamic.set("opacity-channel", Value::String("a".into()))?;
    app.set_panel_depth("always".into());
    dynamic.set("panel-depth", Value::String("always".into()))?;
    let always = draw(1.5, 0.0, true, false, false, "repeat", origin)?;
    app.set_shift_opacity(false);
    dynamic.set("shift-opacity", Value::Bool(false))?;
    let always_shifted = draw(1.5, 0.0, true, false, false, "repeat", origin)?;
    assert!(
        always_shifted.gpu[3] > always.gpu[3],
        "UV changes invalidate sampled shadow coverage"
    );
    assert_eq!(
        always_shifted.gpu[4], always.gpu[4],
        "shadow and color reuse the same opacity buffer"
    );
    let set_inversion = |app: &mut AuthoredTextureDemo, enabled| -> TestResult {
        app.set_invert_opacity(enabled);
        dynamic.set("invert-opacity", Value::Bool(enabled))?;
        Ok(())
    };
    app.set_panel_opacity(1.0);
    dynamic.set("panel-opacity", Value::Float(1.0))?;
    app.set_opacity_channel("g".into());
    dynamic.set("opacity-channel", Value::String("g".into()))?;
    app.set_panel_depth("opaque-only".into());
    dynamic.set("panel-depth", Value::String("opaque-only".into()))?;

    let mask = draw(1.5, 0.0, true, false, false, "repeat", origin)?;
    set_inversion(&mut app, true)?;
    let inverted = draw(1.5, 0.0, true, false, false, "repeat", origin)?;
    let [a, b] = [mask.picked.as_str(), inverted.picked.as_str()];
    assert!(matches!(
        [a, b],
        ["panel", "backdrop"] | ["backdrop", "panel"]
    ));
    assert!(patch(&mask, 145..285) != patch(&inverted, 145..285));
    assert!(patch(&mask, 375..500) == patch(&inverted, 375..500));
    assert_eq!(
        mask.gpu, inverted.gpu,
        "inversion only updates the material uniform"
    );

    for strategy in ["always", "opaque-prepass"] {
        app.set_panel_depth(strategy.into());
        dynamic.set("panel-depth", Value::String(strategy.into()))?;
        set_inversion(&mut app, false)?;
        let original = draw(1.5, 0.0, true, false, false, "repeat", origin)?;
        set_inversion(&mut app, true)?;
        let flipped = draw(1.5, 0.0, true, false, false, "repeat", origin)?;
        assert_eq!(original.picked, mask.picked);
        assert_eq!(flipped.picked, inverted.picked);
        assert!(
            flipped.gpu[3] > original.gpu[3],
            "{strategy} invalidates the sampled shadow atlas"
        );
        assert_eq!(flipped.gpu[..3], original.gpu[..3]);
        assert_eq!(flipped.gpu[4], original.gpu[4]);
        if strategy == "opaque-prepass" {
            assert!(flipped.prepasses > original.prepasses);
        }
    }

    app.set_panel_depth("opaque-only".into());
    dynamic.set("panel-depth", Value::String("opaque-only".into()))?;
    app.set_opacity_channel("r".into());
    dynamic.set("opacity-channel", Value::String("r".into()))?;
    let hidden = draw(1.5, 90.0, true, true, false, "clamp", offset)?;
    assert_eq!(hidden.picked, "backdrop", "inverted white is transparent");
    set_inversion(&mut app, false)?;
    let surviving = draw(1.5, 90.0, true, true, false, "clamp", offset)?;
    assert_eq!(surviving.picked, "panel");
    let discarded = draw(1.5, 90.0, true, true, false, "clamp", origin)?;
    assert_eq!(
        discarded.picked, "backdrop",
        "a white opacity map cannot override the base cutoff"
    );

    app.set_opacity_pattern(false);
    dynamic.set("opacity-pattern", Value::Bool(false))?;
    let disabled = draw(1.5, 0.0, true, false, false, "repeat", origin)?;
    set_inversion(&mut app, true)?;
    let no_map = draw(1.5, 0.0, true, false, false, "repeat", origin)?;
    assert!(no_map.pixels.rgba[..644 * 321 * 4] == disabled.pixels.rgba[..644 * 321 * 4]);
    assert_eq!(no_map.gpu, disabled.gpu);
    let set_relief = |app: &mut AuthoredTextureDemo, amount| -> TestResult {
        app.set_relief(amount);
        dynamic.set("relief", Value::Float(amount))?;
        Ok(())
    };
    set_relief(&mut app, 0.17)?;
    let frontal_relief = draw(1.5, 0.0, true, false, false, "repeat", origin)?;
    assert_eq!(frontal_relief.height_steps, Some([8, 32]));
    assert!(patch(&no_map, 145..285) == patch(&frontal_relief, 145..285));
    assert_eq!(frontal_relief.picked, no_map.picked);

    app.set_panel_yaw(38.0);
    dynamic.set("panel-yaw", Value::Float(38.0))?;
    let oblique = draw(1.5, 0.0, true, false, false, "repeat", origin)?;
    set_relief(&mut app, 0.0)?;
    let unshifted = draw(1.5, 0.0, true, false, false, "repeat", origin)?;
    assert!(patch(&oblique, 145..285) != patch(&unshifted, 145..285));
    assert!(patch(&oblique, 375..500) == patch(&unshifted, 375..500));
    assert_eq!(oblique.picked, unshifted.picked);
    assert_eq!(oblique.gpu, unshifted.gpu);

    set_relief(&mut app, 0.08)?;
    app.set_relief_min_samples(-5);
    dynamic.set("relief-min-samples", Value::Int(-5))?;
    app.set_relief_max_samples(100);
    dynamic.set("relief-max-samples", Value::Int(100))?;
    let shallow = draw(1.5, 0.0, true, false, false, "repeat", origin)?;
    assert_eq!(shallow.height_steps, Some([1, 64]));
    assert!(patch(&shallow, 145..285) != patch(&oblique, 145..285));
    assert_eq!(shallow.gpu, unshifted.gpu);

    app.set_relief_channel("b".into());
    dynamic.set("relief-channel", Value::String("b".into()))?;
    let zero_height = draw(1.5, 0.0, true, false, false, "repeat", origin)?;
    assert!(patch(&zero_height, 145..285) == patch(&unshifted, 145..285));

    app.set_opacity_pattern(true);
    dynamic.set("opacity-pattern", Value::Bool(true))?;
    app.set_opacity_channel("g".into());
    dynamic.set("opacity-channel", Value::String("g".into()))?;
    let opacity_only = draw(1.5, 0.0, true, false, false, "repeat", origin)?;
    app.set_relief_channel("r".into());
    dynamic.set("relief-channel", Value::String("r".into()))?;
    let combined = draw(1.5, 0.0, true, false, false, "repeat", origin)?;
    assert!(patch(&combined, 145..285) != patch(&opacity_only, 145..285));
    assert_eq!(combined.picked, opacity_only.picked);
    assert_eq!(combined.gpu[..2], opacity_only.gpu[..2]);
    Ok(())
}

#[test]
fn model_blend_renders_picks_and_rewinds_in_both_backends() -> TestResult {
    use model_blend_ui::ModelBlendDemo;

    const NAME: &str = "examples/puzzle3d/model_blend.xr";
    const WIDTH: usize = 640;
    const HEIGHT: usize = 352;
    let text = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&text, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let interpreted = program.create("ModelBlendDemo")?;
    let app = ModelBlendDemo::new();
    let weak = app.as_weak();
    let mut generated = PreviewScene::new(Box::new(app));
    let mut dynamic = PreviewScene::new(Box::new(interpreted.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut other_gpu) = (renderer()?, renderer()?);

    #[derive(Clone, Copy)]
    struct State {
        time: f64,
        mode: &'static str,
        order: &'static str,
        cover: bool,
        secondary: bool,
        imported: bool,
        transformed: bool,
        named_nodes: bool,
        mirrored: bool,
        reference: bool,
        speed: f64,
        shift: f64,
    }
    let start = State {
        time: 0.0,
        mode: "transfer",
        order: "activation",
        cover: false,
        secondary: false,
        imported: false,
        transformed: false,
        named_nodes: false,
        mirrored: false,
        reference: false,
        speed: 3.0,
        shift: 0.0,
    };
    let mut render = |state: State| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing model blend demo")?;
        app.set_time(state.time);
        app.set_mode(state.mode.into());
        app.set_order(state.order.into());
        app.set_cover(state.cover);
        app.set_secondary(state.secondary);
        app.set_imported(state.imported);
        app.set_transformed(state.transformed);
        app.set_named_nodes(state.named_nodes);
        app.set_mirrored(state.mirrored);
        app.set_reference(state.reference);
        app.set_sweep_speed(state.speed);
        app.set_target_shift(state.shift);
        for (name, value) in [
            ("time", Value::Float(state.time)),
            ("mode", Value::String(state.mode.into())),
            ("order", Value::String(state.order.into())),
            ("cover", Value::Bool(state.cover)),
            ("secondary", Value::Bool(state.secondary)),
            ("imported", Value::Bool(state.imported)),
            ("transformed", Value::Bool(state.transformed)),
            ("named-nodes", Value::Bool(state.named_nodes)),
            ("mirrored", Value::Bool(state.mirrored)),
            ("reference", Value::Bool(state.reference)),
            ("sweep-speed", Value::Float(state.speed)),
            ("target-shift", Value::Float(state.shift)),
        ] {
            interpreted.set(name, value)?;
        }
        let hits = [app.get_origin_hit(), app.get_target_hit()];
        for (name, id) in ["origin-hit", "target-hit"].into_iter().zip(&hits) {
            assert_eq!(interpreted.get(name)?, Value::String(id.clone()));
        }
        let before = gpu.scene_draw_stats();
        let image = generated.render(&mut gpu)?.to_vec();
        assert_eq!(
            image.as_slice(),
            dynamic.render(&mut other_gpu)?,
            "{} @ {} ({})",
            state.mode,
            state.time,
            state.order,
        );
        let after = gpu.scene_draw_stats();
        let image = xrack_assets::decode_png(&image)?;
        Ok((
            image.rgba[..WIDTH * HEIGHT * 4].to_vec(),
            hits,
            [
                after.model_blend_dispatches - before.model_blend_dispatches,
                after.model_blend_allocations - before.model_blend_allocations,
                after.model_blend_source_uploads - before.model_blend_source_uploads,
            ],
        ))
    };
    let orange = |pixels: &[u8], from: usize, to: usize| {
        pixels
            .as_chunks::<4>()
            .0
            .chunks_exact(WIDTH)
            .flat_map(|row| &row[from..to])
            .filter(|p| p[0] > 95 && p[0] > p[2].saturating_add(28))
            .count()
    };

    let (rest, hits, work) = render(start)?;
    assert_eq!(hits, ["fragment", ""]);
    assert_eq!(work, [0, 0, 0]);
    assert!(orange(&rest, 175, 277) > 2000);
    let moving = State {
        time: 0.54,
        ..start
    };
    let (flight, _, work) = render(moving)?;
    assert_ne!(flight, rest);
    assert_eq!(work, [1, 1, 1]);
    assert_eq!(render(moving)?.2, [0, 0, 0]);
    let (later, _, work) = render(State {
        time: 0.68,
        ..moving
    })?;
    assert_ne!(later, flight);
    assert_eq!(work, [1, 0, 0], "seek reuses source and output buffers");
    assert_eq!(render(moving)?.0, flight, "rewind is deterministic");
    let (two_poses, _, work) = render(State {
        secondary: true,
        ..moving
    })?;
    assert_ne!(two_poses, flight);
    assert_eq!(
        work,
        [1, 1, 0],
        "two poses share source data and keep distinct output"
    );

    let (covered, hits, _) = render(State {
        cover: true,
        ..moving
    })?;
    assert_eq!(hits[0], "cover");
    assert!(orange(&covered, 175, 277) < orange(&flight, 175, 277));
    assert_ne!(
        render(State {
            order: "random",
            ..moving
        })?
        .0,
        flight
    );
    assert_ne!(
        render(State {
            order: "sequential",
            ..moving
        })?
        .0,
        flight
    );

    let end = State { time: 1.9, ..start };
    let (landed, hits, work) = render(end)?;
    assert_eq!(hits, ["", "fragment"]);
    assert_eq!(
        work,
        [0, 0, 0],
        "landed triangles use the ordinary mesh path"
    );
    assert!(orange(&landed, 360, 470) > 2000);
    assert_ne!(
        render(State {
            transformed: true,
            ..end
        })?
        .0,
        landed
    );
    let construct = State {
        mode: "construct",
        ..start
    };
    let (unborn, hits, _) = render(construct)?;
    assert_eq!(hits, ["", ""]);
    assert_eq!(orange(&unborn, 0, WIDTH), 0);
    assert_ne!(
        render(State {
            time: 0.77,
            ..construct
        })?
        .0,
        unborn
    );
    assert_eq!(
        render(State {
            time: end.time,
            ..construct
        })?
        .0,
        landed
    );

    let explode = State {
        mode: "explode",
        ..end
    };
    let (scattered, _, _) = render(explode)?;
    assert_ne!(scattered, landed);
    assert_eq!(
        render(State {
            time: 4.0,
            ..explode
        })?
        .0,
        scattered
    );
    assert_eq!(render(start)?.0, rest);

    let imported = State {
        imported: true,
        ..moving
    };
    let (tangents, _, work) = render(imported)?;
    assert_eq!(work, [1, 1, 1]);
    assert_ne!(tangents, unborn, "the imported surface is visible");
    let (tilted, _, work) = render(State {
        time: 0.92,
        ..imported
    })?;
    assert_ne!(tangents, tilted);
    assert_eq!(work, [1, 0, 0]);
    assert_eq!(render(imported)?.0, tangents);
    let before_first_release = State {
        time: f64::EPSILON,
        ..start
    };
    assert_eq!(
        render(before_first_release)?.0,
        rest,
        "the expanded triangle stream keeps the primitive's original material",
    );

    let anchored = State {
        named_nodes: true,
        time: 1.50,
        ..start
    };
    let (approach, _, work) = render(anchored)?;
    assert_eq!(work[0], 1, "the named destination is used during arrival");
    let shifted = State {
        shift: 1.17,
        ..anchored
    };
    let (changed, _, work) = render(shifted)?;
    assert_ne!(
        approach, changed,
        "moving the destination retargets the active effect"
    );
    assert_eq!(work, [1, 0, 0]);
    assert_eq!(render(anchored)?.0, approach);
    assert_ne!(
        render(State {
            mirrored: true,
            ..anchored
        })?
        .0,
        approach
    );

    let gate = State {
        time: 1.95,
        speed: 0.0,
        ..anchored
    };
    let (divided, _, work) = render(gate)?;
    assert_eq!(
        work[0], 1,
        "a stationary plane cannot assemble unreleased faces"
    );
    assert!(orange(&divided, 160, 280) > 300 && orange(&divided, 355, 490) > 300);
    let (later_gate, _, work) = render(State { time: 3.0, ..gate })?;
    assert_eq!(later_gate, divided);
    assert_eq!(
        work,
        [0, 0, 0],
        "a stopped release plane leaves a stable pose"
    );

    // Compare against the same mesh parented directly to the nested landing
    // node. A rotation below a nonuniform parent creates a sheared basis.
    for (imported, mirrored) in [(false, false), (false, true), (true, true)] {
        let finished = State {
            time: 1.95,
            imported,
            mirrored,
            ..anchored
        };
        let (landed, hits, work) = render(finished)?;
        assert_eq!(hits, ["", "fragment"]);
        assert_eq!(
            work,
            [0, 0, 0],
            "a completed sweep uses ordinary mesh drawing"
        );
        let (reference, reference_hits, _) = render(State {
            reference: true,
            ..finished
        })?;
        assert_eq!(hits, reference_hits);
        let differences = landed
            .iter()
            .zip(&reference)
            .filter(|(a, b)| a.abs_diff(**b) > 2)
            .count();
        assert!(
            differences < 12,
            "named target differs from the parented mesh in {differences} channels"
        );
    }
    Ok(())
}

#[test]
fn gltf_webp_and_direct_texture_match_png_with_alpha_and_mips() -> TestResult {
    use webp_textures_ui::WebpTexturesDemo;

    const SOURCE: &str = "examples/puzzle3d/webp_textures.xr";
    let source = std::fs::read_to_string(SOURCE)?;
    let prepared = xrack_compiler::prepare_preview(&source, SOURCE, Default::default())?;
    let (program, inputs) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        SOURCE,
        None,
    )?;
    assert!(inputs.iter().any(|path| path.ends_with("webp-card.webp")));
    assert!(
        !inputs
            .iter()
            .any(|path| path.ends_with("webp-card-fallback.png"))
    );
    let app = WebpTexturesDemo::new();
    let weak = app.as_weak();
    let dynamic = program.create("WebpTexturesDemo")?;
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(xrack_renderer_wgpu::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut app = weak.upgrade().ok_or("missing WebP demo")?;
    for height in [2.8, 9.0] {
        app.set_camera_height(height);
        dynamic.set("camera-height", Value::Float(height))?;
        let mut reference = None;
        for encoding in 0..=3 {
            app.set_encoding(encoding);
            dynamic.set("encoding", Value::Int(encoding))?;
            let png = aot.render(&mut gpu)?;
            assert!(
                png == interpreted.render(&mut preview_gpu)?,
                "encoding {encoding}, height {height}"
            );
            if let Some(reference) = &reference {
                assert!(
                    png == reference,
                    "texture pixels differ at encoding {encoding}, height {height}"
                );
            } else {
                let image = xrack_assets::decode_png(png)?;
                let pixel = |x: usize, y: usize| {
                    let index = (y * image.size[0] as usize + x) * 4;
                    &image.rgba[index..index + 4]
                };
                assert_eq!(pixel(88, 64), pixel(4, 4), "alpha-cut center");
                assert_ne!(pixel(105, 64), pixel(4, 4), "textured area");
                reference = Some(png.to_vec());
            }
        }
    }
    Ok(())
}

#[test]
fn basis_material_textures_preserve_mips_alpha_and_backend_parity() -> TestResult {
    use basis_textures_ui::BasisTexturesDemo;
    use wgpu::Features;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::scene3d::{MeshBlockFormat, MeshImage, TextureColorSpace};

    const SOURCE: &str = "examples/puzzle3d/basis_textures.xr";
    const ASSETS: &str = "examples/puzzle3d/models";
    for name in ["basis-card-etc1s.ktx2", "basis-card-uastc.ktx2"] {
        let source = std::fs::read(format!("{ASSETS}/{name}"))?;
        let image = MeshImage::from_basis_ktx2(&source)?;
        let basis = image.basis().ok_or("missing Basis source")?;
        assert_eq!(basis.source_bytes(), source);
        assert!(basis.matches_gltf_color(TextureColorSpace::Srgb));
        assert_eq!(image.authored_level_count(), Some(7));
        assert!(image.prepared_mips(TextureColorSpace::Srgb).is_none());
        let alpha = |x: usize, y: usize| image.rgba()[(y * 64 + x) * 4 + 3];
        assert!(alpha(32, 32) < 32);
        assert!(alpha(8, 32) > 223);
        assert_eq!(
            image.prepare_mips(TextureColorSpace::Srgb).len(),
            (1024 + 256 + 64 + 16 + 4 + 1) * 4
        );
        for format in [
            MeshBlockFormat::Bc7,
            MeshBlockFormat::Astc([4, 4]),
            MeshBlockFormat::Etc2Rgba,
        ] {
            let blocks = basis.transcode_blocks(format).ok_or("missing GPU format")?;
            assert_eq!(blocks.level_count(), 7);
            assert_eq!(
                blocks.levels().map(|(_, data)| data.len()).sum::<usize>(),
                5488
            );
        }
    }
    let source = std::fs::read_to_string(SOURCE)?;
    let prepared = xrack_compiler::prepare_preview(&source, SOURCE, Default::default())?;
    let (program, inputs) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        SOURCE,
        None,
    )?;
    for name in [
        "basis-card-external.gltf",
        "basis-card-embedded.glb",
        "basis-card-etc1s.ktx2",
        "basis-card-uastc.ktx2",
    ] {
        assert!(inputs.iter().any(|path| path.ends_with(name)));
    }
    assert!(
        !inputs
            .iter()
            .any(|path| path.ends_with("basis-card-fallback.png"))
    );
    let app = BasisTexturesDemo::new();
    let weak = app.as_weak();
    let dynamic = program.create("BasisTexturesDemo")?;
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut app = weak.upgrade().ok_or("missing Basis texture demo")?;
    let features = gpu.device.features();
    let native = features.intersects(
        Features::TEXTURE_COMPRESSION_BC
            | Features::TEXTURE_COMPRESSION_ASTC
            | Features::TEXTURE_COMPRESSION_ETC2,
    );
    let native_data =
        features.intersects(Features::TEXTURE_COMPRESSION_BC | Features::TEXTURE_COMPRESSION_ASTC);
    let mut encodings = [Vec::new(), Vec::new(), Vec::new()];
    for (encoding, frames) in encodings.iter_mut().enumerate() {
        let before = gpu.scene_draw_stats().material_block_bytes_uploaded;
        let mut uploaded = before;
        app.set_encoding(encoding as i64);
        dynamic.set("encoding", Value::Int(encoding as i64))?;
        for height in [2.8, 7.0] {
            app.set_camera_height(height);
            dynamic.set("camera-height", Value::Float(height))?;
            let frame = aot.render(&mut gpu)?;
            assert!(
                frame == interpreted.render(&mut preview_gpu)?,
                "{encoding}, {height}"
            );
            frames.push(frame.to_vec());
            if height == 2.8 {
                assert_eq!(app.get_solid(), "card");
                assert_eq!(app.get_cutout(), "");
                assert_eq!(dynamic.get("solid")?, Value::String("card".into()));
                assert_eq!(dynamic.get("cutout")?, Value::String("".into()));
                uploaded = gpu.scene_draw_stats().material_block_bytes_uploaded;
                let base = if native { 5488 } else { 0 };
                // The embedded model also has an occlusion map. Depending on
                // the binding layout, it can use the packed scalar-map buffer.
                let occlusion = if encoding == 1 && native_data {
                    5488
                } else {
                    0
                };
                assert!([base, base + occlusion].contains(&(uploaded - before)));
            }
            assert_eq!(
                gpu.scene_draw_stats().material_block_bytes_uploaded,
                uploaded
            );
            assert_eq!(
                preview_gpu.scene_draw_stats().material_block_bytes_uploaded,
                uploaded
            );
        }
    }
    assert!(
        encodings[1] == encodings[2],
        "raw and Zstandard UASTC pixels diverged"
    );
    assert!(
        encodings[1][0] != encodings[1][1],
        "the alternate camera distance did not change the frame"
    );
    Ok(())
}

#[test]
fn cross_model_glass_uses_the_receiving_nodes_optical_bases_and_lod() -> TestResult {
    use optical_material_transfer_ui::CrossModelOpticalTransfer;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::scene3d::{MeshAsset, MeshImportOptions};

    const SOURCE: &str = "examples/puzzle3d/optical_material_transfer.xr";
    const PAINTED: &str = "examples/puzzle3d/models/cross-model-painted.gltf";
    let painted = xrack_scene_import::load_mesh_file(
        PAINTED,
        MeshImportOptions {
            automatic_lod: true,
            ..Default::default()
        },
    )?
    .asset;
    let Some(MeshAsset::Lods(lods)) = painted.asset() else {
        return Err("painted fixture must generate automatic LODs".into());
    };
    let parts = |mesh: &Mesh3D| -> TestResult {
        assert_eq!(mesh.parts().len(), 1, "ordinary opaque draws stay batched");
        assert!(mesh.parts()[0].volume_inverse.is_none());
        assert_eq!(
            mesh.volume_bases().len(),
            2,
            "the identity node needs no stored matrix"
        );
        let sections: Vec<_> = mesh
            .volume_lod_parts()
            .map(|(_, part)| part.volume_inverse)
            .collect();
        assert_eq!(sections.len(), 3);
        assert!(sections[0].is_some() && sections[1].is_none() && sections[2].is_some());
        assert!((sections[0].ok_or("missing thin basis")?[2][2] - 1.0 / 0.55).abs() < 1e-6);
        assert!((sections[2].ok_or("missing thick basis")?[2][2] - 1.0 / 1.55).abs() < 1e-6);
        Ok(())
    };
    for mesh in lods.primary().geometry_meshes() {
        parts(mesh)?;
    }
    assert!(!lods.levels().is_empty());
    for lod in lods.levels() {
        for mesh in &lod.meshes {
            parts(mesh)?;
        }
    }
    assert_eq!(painted.material("Opaque receiver", "").transmission(), 0.0);

    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let dynamic = program.create("CrossModelOpticalTransfer")?;
    let generated = CrossModelOpticalTransfer::new();
    let mut app = generated
        .as_weak()
        .upgrade()
        .ok_or("missing cross-model optics demo")?;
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
    let (glass, uploads) = render("near, independent assets")?;
    assert!(
        glass[0] == glass[1],
        "copied glass matches all three source nodes"
    );
    assert!(uploads > 0);

    app.set_apply_source(false);
    dynamic.set("apply-source", false.into())?;
    let (opaque, opaque_uploads) = render("restore the original opaque receiver")?;
    assert!(opaque[0] == glass[0] && opaque[1] != glass[1]);
    assert_eq!(opaque_uploads, uploads);

    app.set_apply_source(true);
    dynamic.set("apply-source", true.into())?;
    assert!(render("apply glass again")?.0 == glass);

    app.set_distant(true);
    dynamic.set("distant", true.into())?;
    let (distant, distant_uploads) = render("distant, simplified meshes")?;
    assert!(distant[0] == distant[1] && distant != glass);
    assert!(
        distant_uploads > uploads,
        "far view selects new LOD geometry"
    );

    app.set_external_asset(painted.clone());
    dynamic.set("external-asset", painted.into())?;
    assert!(render("distant, runtime loaded receiver")?.0 == distant);
    Ok(())
}

#[test]
fn instance_transparency_keeps_material_coverage_and_reuses_geometry() -> TestResult {
    use instance_transparency_ui::InstanceTransparencyDemo;

    const NAME: &str = "examples/puzzle3d/instance_transparency.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let dynamic = xrack_interpreter::Program::from_module(&preview.module)?
        .create("InstanceTransparencyDemo")?;
    let generated = InstanceTransparencyDemo::new();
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
    let mut frame = |enabled, mode: &str, cutoff, weighted, depth_effects| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing instance transparency demo")?;
        app.set_instance_alpha(enabled);
        app.set_mode(mode.into());
        app.set_cutoff(cutoff);
        app.set_weighted(weighted);
        app.set_depth_effects(depth_effects);
        for (name, value) in [
            ("instance-alpha", Value::Bool(enabled)),
            ("mode", Value::String(mode.into())),
            ("cutoff", Value::Float(cutoff)),
            ("weighted", Value::Bool(weighted)),
            ("depth-effects", Value::Bool(depth_effects)),
        ] {
            dynamic.set(name, value)?;
        }
        let image = aot.render(&mut gpu)?.to_vec();
        assert_eq!(image.as_slice(), interpreted.render(&mut preview_gpu)?);
        let hit = app.get_center_hit();
        assert_eq!(dynamic.get("center-hit")?, Value::Hit3D(hit.clone()));
        let rows = app.get_center_rows();
        let dynamic_rows = match dynamic.get("center-rows")? {
            Value::IntList(rows) => rows.to_vec(),
            Value::IntModel(rows) => rows.snapshot(),
            other => return Err(format!("unexpected selection: {other:?}").into()),
        };
        assert_eq!(rows, dynamic_rows);
        let raster = xrack_assets::decode_png(&image)?;
        assert_eq!(raster.size, [400, 326]);
        let pixels = [92, 200, 308].map(|x| {
            let start = (120 * 400 + x) * 4;
            std::array::from_fn(|channel| raster.rgba[start + channel])
        });
        Ok((
            pixels,
            hit,
            rows,
            gpu.scene_mesh_uploads(),
            gpu.scene_instance_uploads(),
            gpu.scene_draw_stats(),
        ))
    };
    let opaque = frame(false, "opaque", 0.2, false, false)?;
    assert_eq!(opaque.1.object_id, "panels");
    assert!(opaque.2.contains(&1));

    let blended = frame(true, "opaque", 0.2, false, false)?;
    assert_eq!(blended.1.object_id, "backdrop");
    assert_eq!(blended.2, [2]);
    assert_eq!(blended.0[1], [0x28, 0x50, 0xc0, 255]);
    assert!(
        blended.0[0][0] < opaque.0[0][0] && blended.0[0][2] > opaque.0[0][2],
        "expected a red/blue mix, got {:?} from {:?}",
        blended.0[0],
        opaque.0[0]
    );
    assert_eq!(blended.0[2], opaque.0[2]);
    assert_eq!((blended.3, blended.4), (opaque.3, opaque.4));

    let masked = frame(true, "mask", 0.2, false, false)?;
    assert_eq!(
        masked.0, blended.0,
        "instance alpha is separate from the mask cutoff"
    );
    let clipped = frame(true, "mask", 0.6, false, false)?;
    assert_eq!(clipped.0, [blended.0[1]; 3]);
    let explicit = frame(false, "blend", 0.2, false, false)?;
    assert_eq!(frame(true, "blend", 0.2, false, false)?.0, explicit.0);
    assert!(
        explicit.0[0][0] < blended.0[0][0],
        "the explicit blend still uses material alpha"
    );

    let weighted = frame(true, "opaque", 0.2, true, false)?;
    assert_eq!(weighted.0[1], blended.0[1]);
    assert!(weighted.0[0][0] < opaque.0[0][0] && weighted.0[0][2] > opaque.0[0][2]);
    assert!(weighted.5.transparency_composites > explicit.5.transparency_composites);
    let depth = frame(true, "mask", 0.2, false, true)?;
    assert!(depth.5.material_depth_prepass_draws > weighted.5.material_depth_prepass_draws);
    assert!(depth.5.motion_vector_draws > weighted.5.motion_vector_draws);
    assert_eq!(depth.3, opaque.3);
    Ok(())
}

#[test]
fn material_blend_modes_match_linear_compositing_in_both_backends() -> TestResult {
    use material_blend_ui::MaterialBlendDemo;
    use xrack_runtime::Color;

    const NAME: &str = "examples/puzzle3d/material_blend.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("MaterialBlendDemo")?;
    let generated = MaterialBlendDemo::new();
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
        mode: &'static str,
        coverage: &'static str,
        tint: Color,
        weighted: bool,
        underlay: bool,
        offscreen: bool,
        smooth: bool,
        particles: bool,
    }
    let default = State {
        mode: "source-over",
        coverage: "blend",
        tint: Color(0xcc682880),
        weighted: false,
        underlay: false,
        offscreen: false,
        smooth: false,
        particles: false,
    };
    let mut render = |state: State| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing material blend demo")?;
        app.set_mode(state.mode.into());
        app.set_coverage(state.coverage.into());
        app.set_tint(state.tint);
        app.set_weighted(state.weighted);
        app.set_underlay(state.underlay);
        app.set_offscreen(state.offscreen);
        app.set_smooth(state.smooth);
        app.set_particles(state.particles);
        for (key, value) in [
            ("mode", Value::String(state.mode.into())),
            ("coverage", Value::String(state.coverage.into())),
            ("tint", Value::Color(state.tint)),
            ("weighted", Value::Bool(state.weighted)),
            ("underlay", Value::Bool(state.underlay)),
            ("offscreen", Value::Bool(state.offscreen)),
            ("smooth", Value::Bool(state.smooth)),
            ("particles", Value::Bool(state.particles)),
        ] {
            dynamic.set(key, value)?;
        }
        let before = gpu.scene_draw_stats();
        let image = aot.render(&mut gpu)?.to_vec();
        assert_eq!(image, interpreted.render(&mut preview_gpu)?);
        let after = gpu.scene_draw_stats();
        let picked = app.get_picked();
        assert_eq!(dynamic.get("picked")?, Value::String(picked.clone()));
        let raster = xrack_assets::decode_png(&image)?;
        assert_eq!(raster.size, [600, 352]);
        let offset = 4 * (150 * 600 + 300);
        let pixel = std::array::from_fn(|channel| raster.rgba[offset + channel]);
        Ok((
            pixel,
            picked,
            [
                after.transparency_composites - before.transparency_composites,
                after.color_draws - before.color_draws,
                gpu.scene_mesh_uploads(),
            ],
        ))
    };
    let linear = |byte: u8| {
        let s = f64::from(byte) / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    let srgb = |l: f64| {
        let s = if l <= 0.0031308 {
            l * 12.92
        } else {
            1.055 * l.powf(1.0 / 2.4) - 0.055
        };
        (s * 255.0).round() as u8
    };
    let expected = |mode, alpha, underlay| {
        let back = [0x40, 0x60, 0x90].map(linear);
        let mid = [0x34, 0x98, 0xe8].map(linear);
        let front = [0xcc, 0x68, 0x28].map(linear);
        let mid_alpha = if underlay { 128.0 / 255.0 } else { 0.0 };
        std::array::from_fn::<_, 3, _>(|channel| {
            let dest = back[channel] + mid_alpha * (mid[channel] - back[channel]);
            let source = front[channel];
            let result = match mode {
                "screen" => source + dest * (1.0 - source),
                "multiply" => source * dest,
                _ => source,
            };
            srgb(dest + alpha * (result - dest))
        })
    };
    let assert_color = |actual: [u8; 4], target: [u8; 3]| {
        assert_eq!(actual[3], 255);
        assert!(
            actual[..3]
                .iter()
                .zip(target)
                .all(|(&a, b)| a.abs_diff(b) <= 2),
            "{actual:?} != {target:?}"
        );
    };
    let (_, _, base_stats) = render(default)?;
    for mode in ["source-over", "screen", "multiply"] {
        let (pixel, picked, stats) = render(State { mode, ..default })?;
        assert_color(pixel, expected(mode, 128.0 / 255.0, false));
        assert_eq!(picked, "overlay");
        assert_eq!(stats[2], base_stats[2], "color compositing reuses geometry");
    }

    for mode in ["screen", "multiply"] {
        let state = State {
            mode,
            underlay: true,
            ..default
        };
        assert_color(render(state)?.0, expected(mode, 128.0 / 255.0, true));
        let (pixel, _, stats) = render(State {
            weighted: true,
            smooth: true,
            ..state
        })?;
        assert_color(pixel, expected(mode, 128.0 / 255.0, true));
        assert_eq!(
            stats[0], 0,
            "visible custom blend needs sorted mesh composition"
        );
        assert_eq!(stats[1], 3);
        let (pixel, _, stats) = render(State {
            weighted: true,
            particles: true,
            ..state
        })?;
        assert_color(pixel, expected(mode, 128.0 / 255.0, true));
        assert_eq!(
            stats[0], 1,
            "soft model particles retain their weighted pass"
        );
    }

    let (pixel, picked, stats) = render(State {
        mode: "multiply",
        weighted: true,
        underlay: true,
        offscreen: true,
        ..default
    })?;
    assert_color(pixel, expected("multiply", 0.0, true));
    assert_eq!(picked, "underlay");
    assert_eq!(
        stats[0], 1,
        "culled material does not disable weighted mesh composition"
    );
    let (pixel, picked, _) = render(State {
        mode: "screen",
        coverage: "mask",
        tint: Color(0xcc682840),
        ..default
    })?;
    assert_color(pixel, [0x40, 0x60, 0x90]);
    assert_eq!(picked, "background");
    let (pixel, picked, _) = render(State {
        mode: "screen",
        coverage: "mask",
        tint: Color(0xcc6828c0),
        ..default
    })?;
    assert_color(pixel, expected("screen", 1.0, false));
    assert_eq!(picked, "overlay");
    Ok(())
}

#[test]
fn depthless_viewport_sorts_opaque_and_blended_parts_in_both_backends() -> TestResult {
    use depth_sort_ui::DepthSortDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const SOURCE: &str = "examples/puzzle3d/depth_sort.xr";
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
    let dynamic = program.create("DepthSortDemo")?;
    let generated = DepthSortDemo::new();
    let mut app = generated
        .as_weak()
        .upgrade()
        .ok_or("missing depth sort component")?;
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
    let mut draw = || -> TestResult<_> {
        let png = aot.render(&mut gpu)?;
        assert!(
            png == interpreted.render(&mut preview_gpu)?,
            "depth sort backend mismatch"
        );
        let image = xrack_assets::decode_png(png)?;
        let samples = [170, 245].map(|x| {
            let offset = (image.size[0] as usize * 100 + x) * 4;
            [
                image.rgba[offset],
                image.rgba[offset + 1],
                image.rgba[offset + 2],
            ]
        });
        Ok((samples, gpu.scene_draw_stats(), gpu.scene_mesh_uploads()))
    };

    let (with_depth, depth_stats, uploads) = draw()?;
    assert_eq!(with_depth[0], with_depth[1]);
    assert!(
        with_depth[0][1] > with_depth[0][0].saturating_add(100),
        "{with_depth:?}"
    );
    assert!(depth_stats.material_depth_prepass_draws > 0);
    assert!(depth_stats.transparency_composites > 0);

    app.set_test_depth(false);
    dynamic.set("test-depth", Value::Bool(false))?;
    let (sorted, sorted_stats, sorted_uploads) = draw()?;
    assert!(sorted[0][2] > sorted[0][1].saturating_add(60), "{sorted:?}");
    assert!(sorted[1][0] > sorted[0][0].saturating_add(90), "{sorted:?}");
    assert!(sorted[1][2] < sorted[0][2], "{sorted:?}");
    assert_eq!(
        sorted_stats.material_depth_prepass_draws,
        depth_stats.material_depth_prepass_draws
    );
    assert_eq!(
        sorted_stats.transparency_composites,
        depth_stats.transparency_composites
    );
    assert_eq!(sorted_uploads, uploads);

    app.set_sort_bias(false);
    dynamic.set("sort-bias", Value::Bool(false))?;
    assert_eq!(draw()?.0, with_depth);
    app.set_sort_bias(true);
    dynamic.set("sort-bias", Value::Bool(true))?;
    assert_eq!(draw()?.0, sorted);

    app.set_test_depth(true);
    dynamic.set("test-depth", Value::Bool(true))?;
    assert_eq!(draw()?.0, with_depth);
    Ok(())
}

#[test]
fn material_depth_modes_preserve_coverage_and_transmission_in_both_backends() -> TestResult {
    use material_depth_ui::MaterialDepthDemo;

    const NAME: &str = "examples/puzzle3d/material_depth.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("MaterialDepthDemo")?;
    let generated = MaterialDepthDemo::new();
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
        mode: &'static str,
        blended: bool,
        masked: bool,
        smooth: bool,
        weighted: bool,
        shadows: bool,
        glass: bool,
        viewport_prepass: bool,
        alpha: &'static str,
        opacity: f64,
        material_opacity: f64,
        opacity_map: bool,
        compositor: &'static str,
    }
    let initial = State {
        mode: "opaque-only",
        blended: true,
        masked: false,
        smooth: false,
        weighted: false,
        shadows: false,
        glass: false,
        viewport_prepass: false,
        alpha: "",
        opacity: 1.0,
        material_opacity: 1.0,
        opacity_map: false,
        compositor: "source-over",
    };
    struct Frame {
        pixels: [[u8; 4]; 3],
        hits: [String; 3],
        prepass: u64,
        oit: u64,
        captures: u64,
        uploads: u64,
        shadows: u64,
        shadow_region: Vec<u8>,
        viewport: Vec<u8>,
    }
    let mut render = |state: State| -> TestResult<Frame> {
        let mut app = weak.upgrade().ok_or("missing material depth demo")?;
        app.set_mode(state.mode.into());
        app.set_blended(state.blended);
        app.set_masked(state.masked);
        app.set_smooth(state.smooth);
        app.set_weighted(state.weighted);
        app.set_shadows(state.shadows);
        app.set_glass(state.glass);
        app.set_prepass(state.viewport_prepass);
        app.set_stripes_alpha_mode(state.alpha.into());
        app.set_stripes_opacity(state.opacity);
        app.set_material_opacity(state.material_opacity);
        app.set_opacity_map_enabled(state.opacity_map);
        app.set_stripes_blend_mode(state.compositor.into());
        for (name, value) in [
            ("mode", Value::String(state.mode.into())),
            ("blended", Value::Bool(state.blended)),
            ("masked", Value::Bool(state.masked)),
            ("smooth", Value::Bool(state.smooth)),
            ("weighted", Value::Bool(state.weighted)),
            ("shadows", Value::Bool(state.shadows)),
            ("glass", Value::Bool(state.glass)),
            ("prepass", Value::Bool(state.viewport_prepass)),
            ("stripes-alpha-mode", Value::String(state.alpha.into())),
            ("stripes-opacity", Value::Float(state.opacity)),
            ("material-opacity", Value::Float(state.material_opacity)),
            ("opacity-map-enabled", Value::Bool(state.opacity_map)),
            ("stripes-blend-mode", Value::String(state.compositor.into())),
        ] {
            dynamic.set(name, value)?;
        }
        let before = gpu.scene_draw_stats();
        let png = aot.render(&mut gpu)?.to_vec();
        assert_eq!(png, interpreted.render(&mut preview_gpu)?);
        let after = gpu.scene_draw_stats();
        let hits = [
            app.get_upper_hit(),
            app.get_center_hit(),
            app.get_lower_hit(),
        ];
        for (name, hit) in ["upper-hit", "center-hit", "lower-hit"]
            .into_iter()
            .zip(&hits)
        {
            assert_eq!(dynamic.get(name)?, Value::String(hit.clone()));
        }
        let raster = xrack_assets::decode_png(&png)?;
        assert_eq!(raster.size, [600, 422]);
        let pixels = [88, 160, 232].map(|y| {
            let start = (y * 600 + 220) * 4;
            std::array::from_fn(|channel| raster.rgba[start + channel])
        });
        Ok(Frame {
            hits,
            pixels,
            prepass: after.material_depth_prepass_draws - before.material_depth_prepass_draws,
            oit: after.transparency_composites - before.transparency_composites,
            captures: after.transmission_captures - before.transmission_captures,
            uploads: gpu.scene_mesh_uploads(),
            shadows: gpu.scene_shadow_passes(),
            viewport: raster.rgba[..600 * 320 * 4].to_vec(),
            shadow_region: raster
                .rgba
                .chunks_exact(2400)
                .take(320)
                .flat_map(|row| row[..4 * 135].iter().chain(&row[4 * 465..]).copied())
                .collect(),
        })
    };

    let opaque = render(State {
        blended: false,
        ..initial
    })?;
    let never = render(State {
        mode: "never",
        blended: false,
        ..initial
    })?;
    let red = [0xd0, 0x4d, 0x30, 255];
    let blue = [0x28, 0x76, 0xd0, 255];
    assert_eq!(opaque.pixels, [red; 3]);
    assert_eq!(never.pixels, [blue; 3]);
    assert_eq!(opaque.hits, never.hits);
    assert_eq!(opaque.uploads, never.uploads);
    assert_eq!(never.prepass, 0);

    let blended = render(initial)?;
    let always = render(State {
        mode: "always",
        ..initial
    })?;
    let prepass = render(State {
        mode: "opaque-prepass",
        ..initial
    })?;
    assert_eq!(blended.hits, ["stripes", "stripes", "late"]);
    assert_eq!(prepass.hits, blended.hits);
    assert_eq!(always.hits, blended.hits);
    assert_eq!(prepass.prepass, 1);
    assert_eq!(blended.prepass, 0);
    assert_eq!(always.prepass, 0);
    assert_ne!(blended.pixels[0], red);
    assert_eq!(always.pixels[0], red);
    assert_eq!(prepass.pixels[0], red);
    assert_ne!(always.pixels[1], blended.pixels[1]);
    assert_eq!(prepass.pixels[1], blended.pixels[1]);
    assert_eq!(prepass.pixels[2], blended.pixels[2]);
    assert_eq!(always.pixels[2], blended.pixels[2]);
    assert_eq!(prepass.uploads, blended.uploads);

    let smooth = render(State {
        mode: "opaque-prepass",
        smooth: true,
        ..initial
    })?;
    assert_eq!(smooth.pixels, prepass.pixels);
    assert_eq!(smooth.prepass, 1);
    let weighted = render(State {
        mode: "opaque-prepass",
        weighted: true,
        ..initial
    })?;
    assert_eq!(weighted.pixels[0], red);
    assert_eq!(weighted.oit, 1);
    let sorted = render(State {
        mode: "always",
        weighted: true,
        ..initial
    })?;
    assert_eq!(sorted.pixels, always.pixels);
    assert_eq!(sorted.oit, 0);

    let masked = render(State {
        mode: "opaque-prepass",
        masked: true,
        ..initial
    })?;
    assert_eq!(masked.hits, ["stripes", "late", "late"]);
    assert_eq!(masked.pixels[0], red);
    assert_eq!(masked.prepass, 1);
    let glass = render(State {
        mode: "opaque-prepass",
        glass: true,
        ..initial
    })?;
    assert_eq!(glass.captures, 1);
    assert_eq!(glass.prepass, 1);
    assert_eq!(glass.hits, blended.hits);
    let unshadowed = render(State {
        shadows: true,
        ..initial
    })?;
    let shadowed = render(State {
        mode: "opaque-prepass",
        shadows: true,
        ..initial
    })?;
    assert!(shadowed.shadows > unshadowed.shadows);
    assert_ne!(shadowed.shadow_region, unshadowed.shadow_region);
    let no_shadow = render(State {
        mode: "never",
        shadows: true,
        ..initial
    })?;
    assert_eq!(no_shadow.shadow_region, unshadowed.shadow_region);

    for state in [
        State {
            blended: false,
            ..initial
        },
        State {
            masked: true,
            smooth: true,
            weighted: true,
            ..initial
        },
        State {
            mode: "opaque-prepass",
            shadows: true,
            ..initial
        },
        State {
            mode: "never",
            blended: false,
            ..initial
        },
        State {
            glass: true,
            weighted: true,
            ..initial
        },
    ] {
        let ordinary = render(state)?;
        let optimized = render(State {
            viewport_prepass: true,
            ..state
        })?;
        assert!(
            ordinary.viewport == optimized.viewport,
            "prepass changed color for {}",
            state.mode
        );
        assert_eq!(ordinary.hits, optimized.hits);
        assert_eq!(ordinary.uploads, optimized.uploads);
        assert_eq!(ordinary.shadows, optimized.shadows);
        assert_eq!(ordinary.captures, optimized.captures);
        assert_eq!(ordinary.oit, optimized.oit);
        let opaque_parts = 1
            + u64::from(!state.blended)
            + u64::from(
                (!state.blended || state.masked) && !state.glass && state.mode == "opaque-only",
            );
        assert_eq!(optimized.prepass, ordinary.prepass + opaque_parts);
    }
    let automatic = State {
        alpha: "default",
        shadows: true,
        ..initial
    };
    let opaque = render(State {
        alpha: "opaque",
        ..automatic
    })?;
    let automatic_solid = render(automatic)?;
    assert!(automatic_solid.viewport == opaque.viewport);
    assert_eq!(automatic_solid.hits, opaque.hits);
    assert_eq!(automatic_solid.shadows, opaque.shadows);
    assert_eq!(automatic_solid.uploads, opaque.uploads);
    let automatic_prepass = render(State {
        viewport_prepass: true,
        ..automatic
    })?;
    assert!(automatic_prepass.viewport == automatic_solid.viewport);
    assert!(automatic_prepass.prepass > automatic_solid.prepass);

    for state in [
        State {
            opacity: 0.65,
            ..automatic
        },
        State {
            material_opacity: 0.65,
            ..automatic
        },
        State {
            opacity_map: true,
            ..automatic
        },
        State {
            compositor: "screen",
            ..automatic
        },
        State {
            compositor: "multiply",
            mode: "opaque-prepass",
            ..automatic
        },
        State {
            compositor: "screen",
            mode: "always",
            ..automatic
        },
    ] {
        let tinted_solid = render(State {
            alpha: "opaque",
            ..state
        })?;
        let actual = render(state)?;
        let forced_blend = render(State {
            alpha: "blend",
            ..state
        })?;
        assert!(
            actual.viewport == forced_blend.viewport,
            "implicit blend and explicit blend diverged in {}",
            state.compositor
        );
        assert_eq!(actual.hits, ["stripes", "stripes", "late"]);
        assert_eq!(actual.hits, forced_blend.hits);
        assert_ne!(
            tinted_solid.pixels[2], actual.pixels[2],
            "zero alpha reveals the surface behind"
        );
        assert_eq!(actual.uploads, opaque.uploads);
        assert_eq!(actual.prepass, forced_blend.prepass);
        assert_eq!(actual.shadows, forced_blend.shadows);
    }
    let restored = render(automatic)?;
    assert!(restored.viewport == automatic_solid.viewport);
    assert_eq!(restored.hits, automatic_solid.hits);
    assert_eq!(restored.uploads, automatic_solid.uploads);
    Ok(())
}

#[test]
fn vertex_color_masks_preserve_shared_coverage_and_plan_transmission() -> TestResult {
    use vertex_masks_ui::VertexMasksDemo;

    const NAME: &str = "examples/puzzle3d/vertex_masks.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("VertexMasksDemo")?;
    let generated = VertexMasksDemo::new();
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
        channel: &'static str,
        tint: bool,
        shadows: bool,
        motion: bool,
    }

    struct Frame {
        pixels: [[u8; 4]; 2],
        hits: [String; 2],
        mesh_uploads: u64,
        shadow_passes: u64,
        prepass_draws: u64,
        motion_draws: u64,
        transmission_captures: u64,
        shadow_region: Vec<u8>,
    }

    let mut render = |state: State| -> TestResult<Frame> {
        let mut app = weak.upgrade().ok_or("missing vertex colors demo")?;
        app.set_look(state.look.into());
        app.set_channel(state.channel.into());
        app.set_vertex_tint(state.tint);
        app.set_shadows(state.shadows);
        app.set_motion(state.motion);
        for (name, value) in [
            ("look", Value::String(state.look.into())),
            ("channel", Value::String(state.channel.into())),
            ("vertex-tint", Value::Bool(state.tint)),
            ("shadows", Value::Bool(state.shadows)),
            ("motion", Value::Bool(state.motion)),
        ] {
            dynamic.set(name, value)?;
        }
        let hits = [app.get_left_hit(), app.get_right_hit()];
        for (name, hit) in ["left-hit", "right-hit"].into_iter().zip(&hits) {
            assert_eq!(dynamic.get(name)?, Value::String(hit.clone()));
        }
        let before = gpu.scene_draw_stats();
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(
            png == interpreted.render(&mut preview_gpu)?,
            "different output for {state:?}"
        );
        let raster = xrack_assets::decode_png(&png)?;
        assert_eq!(raster.size, [600, 372]);
        let pixel =
            |x: usize| std::array::from_fn(|channel| raster.rgba[(160 * 600 + x) * 4 + channel]);
        let after = gpu.scene_draw_stats();
        Ok(Frame {
            pixels: [pixel(220), pixel(380)],
            hits: hits.map(|hit| hit.to_string()),
            mesh_uploads: gpu.scene_mesh_uploads(),
            shadow_passes: gpu.scene_shadow_passes(),
            prepass_draws: after.material_depth_prepass_draws - before.material_depth_prepass_draws,
            motion_draws: after.motion_vector_draws - before.motion_vector_draws,
            transmission_captures: after.transmission_captures - before.transmission_captures,
            shadow_region: if state.shadows {
                raster
                    .rgba
                    .chunks_exact(2400)
                    .take(320)
                    .skip(265)
                    .flatten()
                    .copied()
                    .collect()
            } else {
                Vec::new()
            },
        })
    };

    let original = State {
        look: "color",
        channel: "r",
        tint: true,
        shadows: false,
        motion: false,
    };
    let tint = render(original)?;
    let untinted = render(State {
        tint: false,
        ..original
    })?;
    assert_eq!(tint.pixels[0], [0x22, 0x33, 0x4b, 255]);
    assert_ne!(tint.pixels[1], untinted.pixels[1]);
    assert_eq!(untinted.pixels, [[0xe0, 0xe4, 0xef, 255]; 2]);
    assert_eq!(tint.hits, ["", "panel"]);
    assert_eq!(untinted.hits, ["panel"; 2]);
    assert!(untinted.prepass_draws > 0);
    assert_eq!(tint.mesh_uploads, untinted.mesh_uploads);
    let tracked = render(State {
        tint: false,
        motion: true,
        ..original
    })?;
    assert!(tracked.motion_draws > 0);

    for look in ["metal", "roughness", "specular"] {
        let red = State {
            look,
            tint: false,
            ..original
        };
        let first = render(red)?;
        let second = render(State {
            channel: "g",
            ..red
        })?;
        let uniform = render(State {
            channel: "none",
            ..red
        })?;
        assert!(
            first.pixels[0][0].abs_diff(first.pixels[1][0]) > 1,
            "{look}: {:?}",
            first.pixels
        );
        for (l, r) in first.pixels[0].into_iter().zip(second.pixels[1]) {
            assert!(l.abs_diff(r) <= 1, "{look}");
        }
        assert!(
            uniform.pixels[0][0].abs_diff(uniform.pixels[1][0]) <= 1,
            "{look}"
        );
        assert_eq!(first.mesh_uploads, second.mesh_uploads);
    }

    let shadow = State {
        look: "metal",
        shadows: true,
        ..original
    };
    let masked_shadow = render(shadow)?;
    let whole_shadow = render(State {
        tint: false,
        ..shadow
    })?;
    let same_shadow = render(State {
        tint: false,
        channel: "g",
        ..shadow
    })?;
    assert!(whole_shadow.shadow_passes > masked_shadow.shadow_passes);
    assert!(
        whole_shadow
            .shadow_region
            .iter()
            .zip(&masked_shadow.shadow_region)
            .any(|(&a, &b)| a.abs_diff(b) > 5)
    );
    assert_eq!(same_shadow.shadow_passes, whole_shadow.shadow_passes);

    let glass = State {
        look: "glass",
        tint: false,
        ..original
    };
    let metal = render(State {
        channel: "none",
        ..glass
    })?;
    let transmissive = render(glass)?;
    assert_eq!(metal.transmission_captures, 0);
    assert_eq!(transmissive.transmission_captures, 1);
    assert_ne!(metal.pixels, transmissive.pixels);
    assert_eq!(metal.mesh_uploads, transmissive.mesh_uploads);
    Ok(())
}

#[test]
fn large_rounded_view_keeps_the_underlay_when_its_output_becomes_transparent() -> TestResult {
    use xrack_runtime::{Color, Length, PropertyId};

    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut window = Node::new(ItemKind::Window, None);
    window.write_input(PropertyId::BACKGROUND, Color(0x223344ff));
    let mut panel = Node::new(ItemKind::Rectangle, None);
    for (name, value) in [
        (PropertyId::X, 20.0),
        (PropertyId::Y, 20.0),
        (PropertyId::WIDTH, 1160.0),
        (PropertyId::HEIGHT, 660.0),
        (PropertyId::BORDER_RADIUS, 24.0),
        (PropertyId::BORDER_WIDTH, 1.0),
    ] {
        panel.write_input(name, Length(value));
    }
    panel.write_input(PropertyId::CLIP, true);
    panel.write_input(PropertyId::BACKGROUND, Color(0xdb374fff));
    panel.write_input(PropertyId::BORDER_COLOR, Color(0xe6c1c6ff));
    let mut view = Node::new(ItemKind::SceneView3D, None);
    for (name, value) in [
        (PropertyId::X, 1.0),
        (PropertyId::Y, 1.0),
        (PropertyId::WIDTH, 1158.0),
        (PropertyId::HEIGHT, 658.0),
    ] {
        view.write_input(name, Length(value));
    }
    view.write_input("render-mode", "offscreen".to_owned());
    view.write_input("cache-rendering", true);
    panel.push_child(view);
    window.push_child(panel);

    for (clear, center) in [
        (0x195b42ff, [25, 91, 66, 255]),
        (0x195b4200, [219, 55, 79, 255]),
        (0x195b42ff, [25, 91, 66, 255]),
    ] {
        window.children_mut()[0].children_mut()[0].write_input("scene-background", Color(clear));
        let frame = gpu.snapshot(&window, 2400, 1400, 2.0, &Default::default())?;
        let pixels = frame.rgba.as_chunks::<4>().0;
        let width = frame.width as usize;
        assert_eq!(pixels[700 * width + 1200], center, "{clear:08x}");
        assert_eq!(pixels[42 * width + 42], [34, 51, 68, 255]);
    }
    Ok(())
}

#[test]
fn transparent_view_composites_over_two_dimensional_content_across_passes() -> TestResult {
    use transparent_view_ui::TransparentViewDemo;
    use xrack_renderer_wgpu::SceneDrawStats;

    const NAME: &str = "examples/puzzle3d/transparent_view.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("TransparentViewDemo")?;
    let app = TransparentViewDemo::new();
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
    struct View {
        clear: &'static str,
        quality: &'static str,
        camera: &'static str,
        alternate: bool,
        objects: bool,
        glass: bool,
        fog: bool,
        sky: bool,
    }
    let initial = View {
        clear: "transparent",
        quality: "normal",
        camera: "eye",
        alternate: false,
        objects: true,
        glass: false,
        fog: false,
        sky: false,
    };
    struct Frame {
        image: xrack_assets::Raster,
        stats: SceneDrawStats,
    }
    impl Frame {
        fn pixel(&self, x: usize, y: usize) -> [u8; 4] {
            self.image.rgba.as_chunks::<4>().0[600 * y + x]
        }
    }
    let backdrop = [116, 84, 72, 255];
    let alternative = [40, 76, 100, 255];
    let mut draw = |view: View| -> TestResult<Frame> {
        let mut app = weak.upgrade().ok_or("missing transparent view")?;
        app.set_clear_mode(view.clear.into());
        app.set_quality(view.quality.into());
        app.set_camera_id(view.camera.into());
        app.set_alternate(view.alternate);
        app.set_models_visible(view.objects);
        app.set_glass(view.glass);
        app.set_fog(view.fog);
        app.set_sky(view.sky);
        for (name, value) in [
            ("clear-mode", Value::String(view.clear.into())),
            ("quality", Value::String(view.quality.into())),
            ("camera-id", Value::String(view.camera.into())),
            ("alternate", Value::Bool(view.alternate)),
            ("models-visible", Value::Bool(view.objects)),
            ("glass", Value::Bool(view.glass)),
            ("fog", Value::Bool(view.fog)),
            ("sky", Value::Bool(view.sky)),
        ] {
            dynamic.set(name, value)?;
        }
        assert_eq!(dynamic.get("picked")?, Value::String(app.get_picked()));
        assert_eq!(
            app.get_picked(),
            if view.objects && view.camera != "absent" {
                "orb"
            } else {
                ""
            }
        );
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(png == interpreted.render(&mut preview_gpu)?, "{view:?}");
        Ok(Frame {
            image: xrack_assets::decode_png(&png)?,
            stats: gpu.scene_draw_stats(),
        })
    };
    let plain = draw(initial)?;
    assert_eq!(plain.pixel(10, 10), backdrop);
    assert_eq!(plain.pixel(158, 145), [255, 230, 144, 255]);
    assert!(plain.stats.alpha_composite_resolves > 0);
    let changed = draw(View {
        alternate: true,
        ..initial
    })?;
    assert_eq!(changed.pixel(10, 10), alternative);
    assert_eq!(changed.pixel(158, 145), plain.pixel(158, 145));
    assert_ne!(changed.pixel(442, 145), plain.pixel(442, 145));
    assert_eq!(changed.stats.viewport_renders, plain.stats.viewport_renders);
    assert_eq!(
        changed.stats.alpha_composite_resolves,
        plain.stats.alpha_composite_resolves
    );
    assert!(changed.stats.viewport_cache_hits > plain.stats.viewport_cache_hits);

    let close = |actual: [u8; 4], expected: [u8; 4]| {
        assert!(
            actual
                .into_iter()
                .zip(expected)
                .all(|(a, b)| a.abs_diff(b) <= 2),
            "{actual:?} vs {expected:?}"
        );
    };
    let tinted = draw(View {
        clear: "tint",
        ..initial
    })?;
    close(tinted.pixel(10, 10), [142, 74, 52, 255]);
    let opaque = draw(View {
        clear: "opaque",
        ..initial
    })?;
    assert_eq!(opaque.pixel(10, 10), [168, 64, 32, 255]);
    assert_eq!(
        opaque.stats.alpha_composite_resolves,
        tinted.stats.alpha_composite_resolves
    );

    for quality in [
        "msaa",
        "ssaa",
        "hdr",
        "weighted",
        "screen",
        "lut",
        "focus",
        "bloom",
        "progressive",
        "temporal",
        "particles",
    ] {
        let state = View { quality, ..initial };
        let frame = draw(state)?;
        assert_eq!(frame.pixel(10, 10), backdrop, "{quality}");
        let before_controls = 600 * 290 * 4;
        if matches!(quality, "focus" | "bloom" | "screen" | "lut" | "particles") {
            assert!(frame.image.rgba[..before_controls] != plain.image.rgba[..before_controls]);
        }
        match quality {
            "msaa" => assert!(frame.stats.multisample_resolves > 0),
            "ssaa" => assert!(frame.stats.supersample_resolves > 0),
            "hdr" => assert!(frame.stats.hdr_resolves > 0),
            "weighted" => assert!(frame.stats.transparency_composites > 0),
            "screen" => assert!(frame.stats.screen_reflection_resolves > 0),
            "lut" => assert!(frame.stats.lut_resolves > 0),
            "focus" => assert!(frame.stats.depth_of_field_passes > 0),
            "particles" => {
                assert!(frame.stats.particle_draws > 0);
                assert_ne!(frame.pixel(103, 217), backdrop);
            }
            _ => {}
        }
        if quality == "bloom" {
            assert_ne!(frame.pixel(360, 145), backdrop, "glow spans beyond the orb");
        }
        if matches!(quality, "temporal" | "progressive") {
            let next = draw(state)?;
            assert_eq!(next.pixel(10, 10), backdrop, "{quality} history");
            assert!(next.stats.viewport_renders > frame.stats.viewport_renders);
        }
    }

    let glass = draw(View {
        glass: true,
        ..initial
    })?;
    let glass_alt = draw(View {
        glass: true,
        alternate: true,
        ..initial
    })?;
    assert_eq!(glass.pixel(10, 10), backdrop);
    assert!(glass.pixel(442, 145)[0].abs_diff(glass_alt.pixel(442, 145)[0]) > 45);
    assert!(glass.stats.transmission_captures > 0);
    let fog = draw(View {
        fog: true,
        ..initial
    })?;
    assert_ne!(fog.pixel(506, 47), backdrop);
    assert_eq!(fog.pixel(10, 10), backdrop);
    let sky = draw(View {
        sky: true,
        ..initial
    })?;
    let other_sky = draw(View {
        sky: true,
        alternate: true,
        ..initial
    })?;
    assert_ne!(sky.pixel(10, 10), backdrop);
    assert_eq!(sky.pixel(10, 10), other_sky.pixel(10, 10));

    let bars = draw(View {
        camera: "rig/Hero",
        clear: "tint",
        ..initial
    })?;
    close(bars.pixel(10, 10), [142, 74, 52, 255]);
    close(bars.pixel(360, 145), bars.pixel(10, 10));
    let empty = draw(View {
        objects: false,
        ..initial
    })?;
    assert_eq!(empty.pixel(300, 145), backdrop);
    let no_camera = draw(View {
        camera: "absent",
        ..initial
    })?;
    assert_eq!(no_camera.pixel(300, 145), backdrop);
    Ok(())
}

#[test]
fn live_item_mipmaps_filter_alpha_coverage_and_keep_warm_gpu_textures() -> TestResult {
    use item_texture_ui::ItemTextureDemo;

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
    let mut app = weak.upgrade().ok_or("missing live mipmap fixture")?;
    app.set_fine_grid(true);
    app.set_offscreen_only(true);
    dynamic.set("fine-grid", Value::Bool(true))?;
    dynamic.set("offscreen-only", Value::Bool(true))?;

    let mut draw = |app: &mut ItemTextureDemo, mips, height, active| -> TestResult<_> {
        app.set_mipmaps(mips);
        app.set_camera_height(height);
        app.set_active(active);
        dynamic.set("mipmaps", Value::Bool(mips))?;
        dynamic.set("camera-height", Value::Float(height))?;
        dynamic.set("active", Value::Bool(active))?;
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(png == interpreted.render(&mut preview_gpu)?);
        Ok((xrack_assets::decode_png(&png)?, gpu.scene_draw_stats()))
    };
    let colors = |image: &xrack_assets::Raster| {
        let texels = image.rgba.as_chunks::<4>().0;
        (110..115)
            .flat_map(|y| (287..294).map(move |x| texels[y * 600 + x]))
            .collect::<Vec<_>>()
    };
    let spread = |colors: &[[u8; 4]]| -> u8 {
        let channels = colors.iter().map(|rgba| rgba[0]);
        channels.clone().max().unwrap_or_default() - channels.min().unwrap_or_default()
    };
    let (unfiltered, before) = draw(&mut app, false, 54.0, false)?;
    assert_eq!(before.item_texture_mip_passes, 0);
    let (filtered, after) = draw(&mut app, true, 54.0, false)?;
    assert_eq!(after.item_texture_mip_allocations, 1);
    assert_eq!(after.item_texture_mip_passes, 8);
    assert_eq!(
        after.item_texture_allocations,
        before.item_texture_allocations
    );
    let direct = colors(&unfiltered);
    let mip = colors(&filtered);
    assert!(spread(&direct) > 50, "{direct:?}");
    assert!(spread(&mip) < 12, "{mip:?}");
    // Half white premultiplied coverage over the blue viewport. Filtering
    // straight color would leave a dark fringe around the transparent stripes.
    assert!(
        mip.iter().all(|pixel| (179..=203).contains(&pixel[0])),
        "{mip:?}"
    );

    app.set_sample_mips(false);
    dynamic.set("sample-mips", Value::Bool(false))?;
    let (base_level, base_stats) = draw(&mut app, true, 54.0, false)?;
    assert!(spread(&colors(&base_level)) > 50);
    assert_eq!(
        base_stats.item_texture_mip_allocations,
        after.item_texture_mip_allocations
    );
    assert_eq!(
        base_stats.item_texture_mip_passes,
        after.item_texture_mip_passes
    );
    assert_eq!(
        base_stats.item_texture_captures,
        after.item_texture_captures
    );
    app.set_sample_mips(true);
    dynamic.set("sample-mips", Value::Bool(true))?;
    let (filtered_again, _) = draw(&mut app, true, 54.0, false)?;
    assert_eq!(colors(&filtered_again), mip);

    let (_, camera) = draw(&mut app, true, 50.0, false)?;
    assert_eq!(
        camera.item_texture_mip_passes,
        after.item_texture_mip_passes
    );
    assert_eq!(camera.item_texture_captures, after.item_texture_captures);
    let (changed_color, repaint) = draw(&mut app, true, 54.0, true)?;
    assert_eq!(repaint.item_texture_mip_allocations, 1);
    assert_eq!(
        repaint.item_texture_mip_passes,
        after.item_texture_mip_passes + 8
    );
    assert_eq!(
        repaint.item_texture_captures,
        camera.item_texture_captures + 1
    );
    assert_eq!(
        repaint.item_texture_allocations,
        before.item_texture_allocations
    );
    assert!(
        colors(&changed_color)
            .iter()
            .all(|pixel| pixel[0] < 105 && pixel[1] > 145)
    );
    let (_, stable) = draw(&mut app, true, 54.0, true)?;
    assert_eq!(
        stable.item_texture_mip_passes,
        repaint.item_texture_mip_passes
    );
    assert_eq!(stable.viewport_renders, repaint.viewport_renders);
    let (restored, off) = draw(&mut app, false, 54.0, false)?;
    assert_eq!(off.item_texture_mip_passes, stable.item_texture_mip_passes);
    assert_eq!(colors(&restored), direct);
    Ok(())
}

#[test]
fn effect_file_and_live_inputs_share_images_and_decode_alpha_correctly() -> TestResult {
    use effect_texture_inputs_ui::EffectTextureInputsDemo;

    const NAME: &str = "examples/puzzle3d/effect_texture_inputs.xr";
    const BACKGROUND: [u8; 4] = [36, 57, 78, 255];
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, inputs) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    assert!(
        inputs
            .iter()
            .any(|path| path.ends_with("models/channel-swatch.png"))
    );
    let dynamic = program.create("EffectTextureInputsDemo")?;
    let app = EffectTextureInputsDemo::new();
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
    let mut draw = || -> TestResult<([[u8; 4]; 4], xrack_renderer_wgpu::SceneDrawStats)> {
        let png = aot.render(&mut gpu)?;
        assert!(png == interpreted.render(&mut preview_gpu)?);
        let stats = gpu.scene_draw_stats();
        let other = preview_gpu.scene_draw_stats();
        assert_eq!(stats.scene_image_uploads, other.scene_image_uploads);
        assert_eq!(stats.item_texture_captures, other.item_texture_captures);
        assert_eq!(stats.custom_effect_pipelines, other.custom_effect_pipelines);
        let raster = xrack_assets::decode_png(png)?;
        let pixels = [60, 180, 300, 390].map(|x| {
            let offset = ((120 * raster.size[0] + x) * 4) as usize;
            raster.rgba[offset..offset + 4]
                .try_into()
                .expect("RGBA texel")
        });
        Ok((pixels, stats))
    };
    let near = |actual: [u8; 4], expected: [u8; 4]| {
        assert!(
            actual
                .into_iter()
                .zip(expected)
                .all(|(a, b)| a.abs_diff(b) <= 3),
            "{actual:?} vs {expected:?}"
        );
    };

    let mut app = weak.upgrade().ok_or("missing texture input demo")?;
    app.set_show_object(false);
    dynamic.set("show-object", Value::Bool(false))?;
    let (colors, initial) = draw()?;
    near(colors[0], [218, 92, 26, 255]);
    near(colors[1], [238, 162, 90, 255]);
    near(colors[2], [64, 160, 208, 255]);
    assert_eq!(colors[3], BACKGROUND);
    assert_eq!(initial.scene_image_uploads, 1);
    assert_eq!(initial.material_mip_levels_uploaded, 0);
    assert_eq!(initial.item_texture_captures, 1);

    app.set_show_object(true);
    dynamic.set("show-object", Value::Bool(true))?;
    let (shared, after_object) = draw()?;
    assert_eq!(&shared[..3], &colors[..3]);
    assert_ne!(shared[3], BACKGROUND);
    assert_eq!(
        after_object.scene_image_uploads, 1,
        "material and effect share the uploaded image"
    );

    app.set_cool(false);
    dynamic.set("cool", Value::Bool(false))?;
    let (live, updated) = draw()?;
    near(live[2], [208, 128, 96, 255]);
    assert_eq!(updated.scene_image_uploads, 1);
    assert_eq!(
        updated.item_texture_captures,
        initial.item_texture_captures + 1
    );
    assert_eq!(
        updated.item_texture_allocations,
        initial.item_texture_allocations
    );

    app.set_item_mips(true);
    dynamic.set("item-mips", Value::Bool(true))?;
    let (mips, mipmapped) = draw()?;
    near(mips[2], live[2]);
    assert!(mipmapped.item_texture_mip_passes > updated.item_texture_mip_passes);

    app.set_live_enabled(false);
    app.set_file_enabled(false);
    dynamic.set("live-enabled", Value::Bool(false))?;
    dynamic.set("file-enabled", Value::Bool(false))?;
    let (disabled, stats) = draw()?;
    assert_eq!(&disabled[..3], &[BACKGROUND; 3]);
    assert_eq!(disabled[3], shared[3]);
    assert_eq!(
        stats.custom_effect_pipelines,
        initial.custom_effect_pipelines
    );
    assert_eq!(stats.scene_image_uploads, 1);
    Ok(())
}

#[test]
fn authored_material_shader_is_slot_local_and_keeps_alpha_coverage_in_both_backends() -> TestResult
{
    use material_shader_ui::MaterialShaderDemo;

    const NAME: &str = "examples/puzzle3d/material_shader.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, inputs) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    for asset in [
        "effects/material_surface.wgsl",
        "effects/material_trim.wgsl",
    ] {
        assert!(inputs.iter().any(|path| path.ends_with(asset)), "{asset}");
    }
    let dynamic = program.create("MaterialShaderDemo")?;
    let app = MaterialShaderDemo::new();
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
    let mut draw = || -> TestResult<([[u8; 4]; 3], [u64; 3])> {
        let png = aot.render(&mut gpu)?;
        assert!(png == interpreted.render(&mut preview_gpu)?);
        let work = |gpu: &Renderer| {
            [
                gpu.scene_draw_stats().custom_material_pipeline_builds,
                gpu.scene_draw_stats().mesh_vertex_bytes_uploaded,
                gpu.scene_shadow_passes(),
            ]
        };
        assert_eq!(work(&gpu), work(&preview_gpu));
        let raster = xrack_assets::decode_png(png)?;
        let pixels = [183, 317, 451].map(|x| {
            let i = (162 * 634 + x) * 4;
            raster.rgba[i..i + 4].try_into().expect("RGBA texel")
        });
        Ok((pixels, work(&gpu)))
    };
    let mut app = weak.upgrade().ok_or("missing material shader demo")?;
    let (initial, compiled) = draw()?;
    assert!(initial[0][2] > initial[0][0] + 35);
    assert!(initial[1][0] > initial[1][2] + 35);
    assert_eq!(compiled[0], 2);
    assert_eq!(app.get_body_hit(), "model");
    assert_eq!(dynamic.get("body-hit")?, Value::String("model".into()));

    app.set_intensity(0.18);
    dynamic.set("intensity", Value::Float(0.18))?;
    let (changed, reused) = draw()?;
    assert_ne!(changed[0], initial[0]);
    assert_eq!(&changed[1..], &initial[1..]);
    assert_eq!(
        reused, compiled,
        "shader parameters reuse color pipelines, geometry and shadows"
    );

    app.set_trim_program(false);
    dynamic.set("trim-program", Value::Bool(false))?;
    let (plain_trim, reused) = draw()?;
    assert_eq!(plain_trim[0], changed[0]);
    assert_ne!(plain_trim[1], changed[1]);
    assert_eq!(plain_trim[2], changed[2]);
    assert_eq!(reused, compiled);
    assert_eq!(dynamic.get("body-hit")?, Value::String("model".into()));

    app.set_cutout(true);
    dynamic.set("cutout", Value::Bool(true))?;
    let (cut, _) = draw()?;
    assert_ne!(cut[0], plain_trim[0]);
    assert_eq!(app.get_body_hit(), "wall");
    assert_eq!(dynamic.get("body-hit")?, Value::String("wall".into()));
    Ok(())
}

#[test]
fn named_capture_depth_occludes_forward_glass_in_both_backends() -> TestResult {
    use capture_composite_ui::CaptureCompositeDemo;

    const NAME: &str = "examples/puzzle3d/capture_composite.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, resources) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    assert!(
        resources
            .iter()
            .any(|path| path.ends_with("capture_composite_light.wgsl"))
    );
    let dynamic = program.create("CaptureCompositeDemo")?;
    let app = CaptureCompositeDemo::new();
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
        let image = aot.render(&mut gpu)?;
        assert!(image == interpreted.render(&mut preview_gpu)?);
        let image = xrack_assets::decode_png(image)?;
        let pixels = [220, 72].map(|x| {
            let start = 4 * (144 * 480 + x);
            std::array::from_fn(|channel| image.rgba[start + channel])
        });
        let work = |renderer: &Renderer| {
            let stats = renderer.scene_draw_stats();
            [
                stats.scene_capture_passes,
                stats.scene_capture_composite_draws,
                stats.scene_capture_bytes_allocated,
                stats.transparency_composites,
                stats.screen_reflection_resolves,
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
    let (occluded, first) = draw()?;
    assert!(occluded[0][2] > occluded[0][0] + 85, "{occluded:?}");
    assert!(occluded[1][0] > occluded[1][2] + 55, "{occluded:?}");
    assert_eq!(first, [2, 1, 480 * 288 * 36, 0, 0]);
    assert_eq!(draw()?.1, first, "clean view reuses the completed frame");

    let mut app = weak.upgrade().ok_or("missing capture composition demo")?;
    app.set_share_depth(false);
    dynamic.set("share-depth", Value::Bool(false))?;
    let (color_only, second) = draw()?;
    assert!(color_only[0][0] > occluded[0][0] + 85, "{color_only:?}");
    near(color_only[1], occluded[1]);
    assert_eq!(
        second,
        [2, 2, first[2], 0, 0],
        "switching depth reuses both captures"
    );

    app.set_share_depth(true);
    dynamic.set("share-depth", Value::Bool(true))?;
    app.set_different_camera(true);
    dynamic.set("different-camera", Value::Bool(true))?;
    let (mismatched, work) = draw()?;
    assert_eq!(
        mismatched, color_only,
        "foreign projection cannot seed viewport depth"
    );
    assert_eq!(
        work,
        [2, 3, first[2], 0, 0],
        "incompatible depth never allocates a target"
    );

    app.set_different_camera(false);
    dynamic.set("different-camera", Value::Bool(false))?;
    app.set_glass_depth(2.0);
    dynamic.set("glass-depth", Value::Float(2.0))?;
    let (foreground, _) = draw()?;
    near(foreground[0], color_only[0]);
    near(foreground[1], color_only[1]);

    app.set_weighted(true);
    dynamic.set("weighted", Value::Bool(true))?;
    app.set_antialias(true);
    dynamic.set("antialias", Value::Bool(true))?;
    app.set_reflections(true);
    dynamic.set("reflections", Value::Bool(true))?;
    let (weighted_front, weighted) = draw()?;
    near(weighted_front[0], foreground[0]);
    near(weighted_front[1], foreground[1]);
    assert!(weighted[3] > 0 && weighted[4] > 0, "{weighted:?}");
    app.set_glass_depth(0.0);
    dynamic.set("glass-depth", Value::Float(0.0))?;
    let (weighted_back, _) = draw()?;
    near(weighted_back[0], occluded[0]);
    near(weighted_back[1], occluded[1]);

    app.set_use_color(false);
    dynamic.set("use-color", Value::Bool(false))?;
    let (depth_only, _) = draw()?;
    near(depth_only[0], [25, 45, 68]);
    assert!(depth_only[1][0] > depth_only[1][2] + 55, "{depth_only:?}");
    app.set_share_depth(false);
    dynamic.set("share-depth", Value::Bool(false))?;
    let (normal, _) = draw()?;
    assert!(normal[0][0] > depth_only[0][0] + 85, "{normal:?}");

    // Editor previews use fractional pixel scales. The capture must keep the
    // viewport's logical camera even when the GPU texture aspect rounds.
    let mut aot_scaled = PreviewScene::new(Box::new(CaptureCompositeDemo::new()));
    let mut interp_scaled = PreviewScene::new(Box::new(program.create("CaptureCompositeDemo")?));
    let scaled = aot_scaled.render_scaled(&mut gpu, 1.37)?;
    assert!(scaled == interp_scaled.render_scaled(&mut preview_gpu, 1.37)?);
    let bitmap = xrack_assets::decode_png(scaled)?;
    let [width, height] = bitmap.size.map(|side| side as usize);
    let index = 4 * ((144 * height / 350) * width + 220 * width / 480);
    let scaled_center = std::array::from_fn(|channel| bitmap.rgba[index + channel]);
    near(scaled_center, occluded[0]);
    Ok(())
}

#[test]
fn capture_pipeline_state_controls_depth_culling_and_direct_blending() -> TestResult {
    use capture_composite_ui::CaptureCompositeDemo;

    const NAME: &str = "examples/puzzle3d/capture_composite.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("CaptureCompositeDemo")?;
    dynamic.set("offscreen-composition", Value::Bool(true))?;
    let mut app = CaptureCompositeDemo::new();
    app.set_offscreen_composition(true);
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
    let mut draw_number = 0;
    let mut draw = || -> TestResult<([[u8; 3]; 4], [u64; 5])> {
        let image = aot.render(&mut gpu)?;
        draw_number += 1;
        assert!(
            image == interpreted.render(&mut other_gpu)?,
            "different output on draw {draw_number}"
        );
        let image = xrack_assets::decode_png(image)?;
        let pixels = [(220, 144), (72, 144), (326, 54), (397, 54)].map(|(x, y)| {
            let start = 4 * (y * 480 + x);
            std::array::from_fn(|channel| image.rgba[start + channel])
        });
        let counts = |renderer: &Renderer| {
            let stats = renderer.scene_draw_stats();
            [
                stats.scene_capture_passes,
                stats.scene_capture_bytes_allocated,
                stats.mesh_vertex_bytes_uploaded,
                stats.transparency_composites,
                stats.particle_model_draws,
            ]
        };
        let stats = counts(&gpu);
        assert_eq!(stats, counts(&other_gpu));
        Ok((pixels, stats))
    };
    let (occluded, first) = draw()?;
    assert!(occluded[0][2] > occluded[0][0] + 80);
    assert!(occluded[1][0] > occluded[1][2] + 55);

    let mut app = weak.upgrade().ok_or("missing capture composition demo")?;
    app.set_pipeline_enabled(true);
    dynamic.set("pipeline-enabled", Value::Bool(true))?;
    let (bypassed, second) = draw()?;
    assert!(bypassed[0][0] > occluded[0][0] + 100);
    assert_eq!(bypassed[1], occluded[1]);
    assert_eq!(
        second,
        [first[0] + 1, first[1], first[2], first[3], first[4]]
    );

    app.set_capture_depth_test(true);
    dynamic.set("capture-depth-test", Value::Bool(true))?;
    app.set_capture_depth_compare("greater".into());
    dynamic.set("capture-depth-compare", Value::String("greater".into()))?;
    let (farther, _) = draw()?;
    assert_eq!(farther[0], bypassed[0], "test against the imported depth");
    assert!(farther[1][0] < 40, "{farther:?}");

    app.set_capture_cull_mode("front".into());
    dynamic.set("capture-cull-mode", Value::String("front".into()))?;
    assert_eq!(draw()?.0[0], occluded[0], "front-facing glass is culled");

    app.set_capture_depth_test(false);
    dynamic.set("capture-depth-test", Value::Bool(false))?;
    app.set_capture_cull_mode("material".into());
    dynamic.set("capture-cull-mode", Value::String("material".into()))?;
    app.set_weighted(true);
    dynamic.set("weighted", Value::Bool(true))?;
    app.set_capture_blend_mode("replace".into());
    dynamic.set("capture-blend-mode", Value::String("replace".into()))?;
    let (replace, ordered) = draw()?;
    assert!(replace[0][2] + 50 < bypassed[0][2], "{replace:?}");
    assert_eq!(
        ordered[3], first[3],
        "a fixed blend state uses direct color output"
    );

    app.set_capture_blend_mode("additive".into());
    dynamic.set("capture-blend-mode", Value::String("additive".into()))?;
    app.set_particle_fixture(true);
    dynamic.set("particle-fixture", Value::Bool(true))?;
    let (additive, particles) = draw()?;
    assert!(additive[0][2] > bypassed[0][2] + 30, "{additive:?}");
    assert!(additive[2][0] > occluded[2][0] + 30, "{additive:?}");
    assert!(additive[3][0] > occluded[3][0] + 30, "{additive:?}");
    assert_eq!(particles[3], first[3]);
    assert!(
        particles[4] > ordered[4],
        "translucent model particles reach the direct pass"
    );

    app.set_particle_fixture(false);
    dynamic.set("particle-fixture", Value::Bool(false))?;
    app.set_depth_fixture(true);
    dynamic.set("depth-fixture", Value::Bool(true))?;
    app.set_share_depth(false);
    dynamic.set("share-depth", Value::Bool(false))?;
    app.set_use_color(false);
    dynamic.set("use-color", Value::Bool(false))?;
    app.set_capture_blend_mode("material".into());
    dynamic.set("capture-blend-mode", Value::String("material".into()))?;
    app.set_capture_depth_test(true);
    dynamic.set("capture-depth-test", Value::Bool(true))?;
    app.set_capture_depth_compare("less".into());
    dynamic.set("capture-depth-compare", Value::String("less".into()))?;
    let green = draw()?.0[0];
    assert!(green[1] > green[0] + 95, "{green:?}");
    app.set_capture_depth_write(true);
    dynamic.set("capture-depth-write", Value::Bool(true))?;
    let red = draw()?.0[0];
    assert!(red[0] > red[1] + 130, "{red:?}");
    Ok(())
}

#[test]
fn capture_target_blend_writes_selected_channels_and_reuses_fixed_state() -> TestResult {
    use capture_composite_ui::CaptureCompositeDemo;

    const NAME: &str = "examples/puzzle3d/capture_composite.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("CaptureCompositeDemo")?;
    let mut app = CaptureCompositeDemo::new();
    app.set_offscreen_composition(true);
    app.set_pipeline_enabled(true);
    app.set_custom_blend(true);
    app.set_particle_fixture(true);
    app.set_weighted(true);
    app.set_capture_write_mask(0);
    let red = xrack_runtime::Color(0xff00_0066);
    app.set_capture_blend_constant(red);
    for field in [
        "offscreen-composition",
        "pipeline-enabled",
        "custom-blend",
        "particle-fixture",
        "weighted",
    ] {
        dynamic.set(field, Value::Bool(true))?;
    }
    dynamic.set("capture-write-mask", Value::Int(0))?;
    dynamic.set("capture-blend-constant", Value::Color(red))?;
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
    let mut draw = || -> TestResult<([[u8; 3]; 3], [u64; 5])> {
        let image = aot.render(&mut gpu)?;
        assert!(image == interpreted.render(&mut other_gpu)?);
        let image = xrack_assets::decode_png(image)?;
        let pixels = [(220, 144), (326, 54), (397, 54)].map(|(x, y)| {
            let start = 4 * (y * 480 + x);
            std::array::from_fn(|channel| image.rgba[start + channel])
        });
        let counts = |renderer: &Renderer| {
            let stats = renderer.scene_draw_stats();
            [
                stats.scene_capture_passes,
                stats.scene_capture_bytes_allocated,
                stats.mesh_vertex_bytes_uploaded,
                stats.transparency_composites,
                stats.custom_material_pipeline_builds,
            ]
        };
        let stats = counts(&gpu);
        assert_eq!(stats, counts(&other_gpu));
        Ok((pixels, stats))
    };
    let (unchanged, initial) = draw()?;
    let mut app = weak.upgrade().ok_or("missing capture composition demo")?;
    app.set_capture_write_mask(1);
    dynamic.set("capture-write-mask", Value::Int(1))?;
    let (added, red_only) = draw()?;
    for (after, before) in added.into_iter().zip(unchanged) {
        assert!(after[0] > before[0] + 20, "{added:?} {unchanged:?}");
        assert_eq!(after[1..], before[1..], "the RGB mask retains G and B");
    }
    assert_eq!(
        red_only[1..4],
        initial[1..4],
        "fixed blending reuses the capture and draws directly"
    );
    app.set_capture_color_operation("reverse-subtract".into());
    dynamic.set(
        "capture-color-operation",
        Value::String("reverse-subtract".into()),
    )?;
    let (subtracted, _) = draw()?;
    assert!(subtracted[0][0] + 10 < unchanged[0][0], "{subtracted:?}");
    assert_eq!(subtracted[0][1..], unchanged[0][1..]);

    app.set_capture_color_operation("add".into());
    dynamic.set("capture-color-operation", Value::String("add".into()))?;
    app.set_inspect_blend_alpha(true);
    dynamic.set("inspect-blend-alpha", Value::Bool(true))?;
    let (alpha_preserved, _) = draw()?;
    app.set_capture_write_mask(15);
    dynamic.set("capture-write-mask", Value::Int(15))?;
    let (scaled_alpha, _) = draw()?;
    assert!(scaled_alpha[0][0] + 70 < alpha_preserved[0][0]);
    assert_eq!(scaled_alpha[0], [scaled_alpha[0][0]; 3]);
    app.set_capture_alpha_operation("max".into());
    dynamic.set("capture-alpha-operation", Value::String("max".into()))?;
    assert_eq!(draw()?.0[0], alpha_preserved[0], "max compares raw alpha");
    app.set_capture_blend_enabled(false);
    dynamic.set("capture-blend-enabled", Value::Bool(false))?;
    let (unblended_alpha, _) = draw()?;
    assert!(unblended_alpha[0][0] > scaled_alpha[0][0] + 30);
    assert!(unblended_alpha[0][0] + 20 < alpha_preserved[0][0]);

    app.set_capture_blend_enabled(true);
    app.set_inspect_blend_alpha(false);
    app.set_override_enabled(true);
    app.set_override_shader(true);
    for (field, value) in [
        ("capture-blend-enabled", true),
        ("inspect-blend-alpha", false),
        ("override-enabled", true),
        ("override-shader", true),
    ] {
        dynamic.set(field, Value::Bool(value))?;
    }
    let (before, compiled) = draw()?;
    assert!(compiled[4] > initial[4]);
    let green = xrack_runtime::Color(0x00ff_0066);
    app.set_capture_blend_constant(green);
    dynamic.set("capture-blend-constant", Value::Color(green))?;
    let (after, reused) = draw()?;
    assert_ne!(after, before);
    assert_eq!(reused[0], compiled[0] + 1);
    assert_eq!(
        reused[1..],
        compiled[1..],
        "changing the dynamic constant reuses geometry, textures and pipelines"
    );
    assert_eq!(draw()?.1, reused);
    Ok(())
}

#[test]
fn named_attachment_blends_ignore_physical_slot_order_in_both_backends() -> TestResult {
    use capture_attachment_blends_ui::CaptureNamedBlendDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const SOURCE: &str = "examples/puzzle3d/capture_attachment_blends.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let dynamic = program.create("CaptureNamedBlendDemo")?;
    let native = CaptureNamedBlendDemo::new();
    let weak = native.as_weak();
    let mut aot = PreviewScene::new(Box::new(native));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut app = weak.upgrade().ok_or("missing named blend demo")?;
    let mut frame = || -> TestResult<_> {
        let png = aot.render(&mut gpu)?;
        assert_eq!(png, interpreted.render(&mut other)?);
        let image = xrack_assets::decode_png(png)?;
        let offset = (image.size[0] as usize * 60 + 104) * 4;
        let pixel: [u8; 4] = image.rgba[offset..offset + 4].try_into()?;
        let counts = |renderer: &Renderer| {
            let stats = renderer.scene_draw_stats();
            [
                stats.scene_capture_passes,
                stats.scene_capture_bytes_allocated,
                stats.scene_capture_mrt_passes,
            ]
        };
        let work = counts(&gpu);
        assert_eq!(work, counts(&other));
        Ok((pixel, work))
    };
    let (replacement, _) = frame()?;
    assert_eq!(replacement, [32, 128, 0, 255]);

    app.set_mix(true);
    dynamic.set("mix", true.into())?;
    let (mixed, _) = frame()?;
    assert!((131..=133).contains(&mixed[0]), "{mixed:?}");
    assert_eq!(mixed[1..], [0, 0, 255]);

    app.set_swapped(true);
    dynamic.set("swapped", true.into())?;
    let (swapped, work) = frame()?;
    assert_eq!(swapped, mixed);
    assert_eq!(frame()?, (swapped, work));

    app.set_staged(true);
    dynamic.set("staged", true.into())?;
    let (staged, _) = frame()?;
    assert_eq!(staged, [mixed[0], 64, 0, 255]);
    app.set_swapped(false);
    dynamic.set("swapped", false.into())?;
    let (reordered, mrt) = frame()?;
    assert_eq!(reordered, staged);
    assert!(mrt[2] > work[2]);

    app.set_combine(false);
    dynamic.set("combine", false.into())?;
    let (separate, split) = frame()?;
    assert_eq!(separate, staged);
    assert_eq!(split[2], mrt[2]);
    assert_eq!(split[0] - mrt[0], 2);
    app.set_mix(false);
    dynamic.set("mix", false.into())?;
    assert_eq!(frame()?.0, replacement);
    Ok(())
}

#[test]
fn capture_attachment_blends_are_independent_in_mrt_and_subpasses() -> TestResult {
    use capture_attachment_blends_ui::CaptureAttachmentBlendDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const SOURCE: &str = "examples/puzzle3d/capture_attachment_blends.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let dynamic = program.create("CaptureAttachmentBlendDemo")?;
    let mut app = CaptureAttachmentBlendDemo::new();
    app.set_combine(false);
    dynamic.set("combine", Value::Bool(false))?;
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderer = Renderer::with_device(device.clone())?;
    let mut interpreter_renderer = Renderer::with_device(device)?;
    let mut app = weak.upgrade().ok_or("missing attachment blend fixture")?;

    let mut frame = || -> TestResult<_> {
        let png = aot.render(&mut renderer)?;
        assert_eq!(png, interpreted.render(&mut interpreter_renderer)?);
        let image = xrack_assets::decode_png(png)?;
        let center = (60 * image.size[0] as usize + 80) * 4;
        let pixel: [u8; 4] = image.rgba[center..center + 4].try_into()?;
        let counts = |renderer: &Renderer| {
            let stats = renderer.scene_draw_stats();
            [
                stats.scene_capture_passes,
                stats.scene_capture_mrt_passes,
                stats.scene_capture_subpasses,
            ]
        };
        let work = counts(&renderer);
        assert_eq!(work, counts(&interpreter_renderer));
        Ok((pixel, work, image.rgba[..160 * 120 * 4].to_vec()))
    };

    let (original, _, _) = frame()?;
    app.set_mix_data(true);
    dynamic.set("mix-data", Value::Bool(true))?;
    let (mixed, split, _) = frame()?;
    assert!(mixed[0] > original[0], "{original:?} -> {mixed:?}");
    assert_eq!(mixed[1], original[1], "main color remains unchanged");
    assert!(mixed[2] < original[2], "{original:?} -> {mixed:?}");
    assert_eq!(split[1], 0);

    app.set_combine(true);
    dynamic.set("combine", Value::Bool(true))?;
    let (combined, mrt, _) = frame()?;
    assert_eq!(combined, mixed);
    assert!(mrt[1] > split[1], "MRT path was not used");
    assert_eq!(frame()?.1, mrt, "retain all unwritten capture attachments");

    app.set_combine(false);
    dynamic.set("combine", Value::Bool(false))?;
    app.set_staged(true);
    dynamic.set("staged", Value::Bool(true))?;
    let (staged, subpasses, split_pixels) = frame()?;
    assert_eq!(
        staged[0], mixed[0],
        "add to the previous stage's base color"
    );
    assert_eq!(staged[2], original[2], "keep the previous stage's normals");
    assert!(subpasses[2] > mrt[2], "draw the staged geometry");
    assert_eq!(subpasses[0] - mrt[0], 2);
    app.set_combine(true);
    dynamic.set("combine", Value::Bool(true))?;
    let (_, merged, merged_pixels) = frame()?;
    assert_eq!(merged_pixels, split_pixels);
    assert_eq!(merged[0] - subpasses[0], 1);
    assert_eq!(merged[1] - subpasses[1], 1);
    assert_eq!(merged[2] - subpasses[2], 2);

    Ok(())
}
