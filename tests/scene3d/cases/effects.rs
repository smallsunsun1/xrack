use crate::*;

#[test]
fn capture_color_attachments_route_named_shader_outputs_in_both_backends() -> TestResult {
    use capture_data_outputs_ui::CaptureNamedOutputsDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const SOURCE: &str = "examples/puzzle3d/capture_data_outputs.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let dynamic = program.create("CaptureNamedOutputsDemo")?;
    let native = CaptureNamedOutputsDemo::new();
    let weak = native.as_weak();
    let mut aot = PreviewScene::new(Box::new(native));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let full_precision = output_format_supported(&gpu, wgpu::TextureFormat::R32Float, false);
    let mut app = weak
        .upgrade()
        .ok_or("missing named color attachment demo")?;
    let mut frame = || -> TestResult<_> {
        let png = aot.render(&mut gpu)?;
        assert_eq!(png, interpreted.render(&mut other)?);
        let image = xrack_assets::decode_png(png)?;
        let offset = (image.size[0] as usize * 52 + 120) * 4;
        let pixel: [u8; 4] = image.rgba[offset..offset + 4].try_into()?;
        let counts = |gpu: &Renderer| {
            let stats = gpu.scene_draw_stats();
            [
                stats.scene_capture_passes,
                stats.scene_capture_bytes_allocated,
                stats.scene_capture_feedback_edges,
            ]
        };
        let work = counts(&gpu);
        assert_eq!(work, counts(&other));
        Ok((pixel, work))
    };
    let (one, initial) = frame()?;
    assert_eq!(one, [137, 0, 0, 255]);
    assert_eq!(frame()?, (one, initial));

    app.set_extra(true);
    dynamic.set("extra", true.into())?;
    let (all, expanded) = frame()?;
    assert_eq!(all, [137, 225, if full_precision { 225 } else { 188 }, 255]);
    assert!(expanded[1] > initial[1]);

    app.set_reversed(true);
    dynamic.set("reversed", true.into())?;
    let (reversed, stable) = frame()?;
    assert_eq!(reversed, all);
    assert_eq!(stable[2], 0);
    assert_eq!(frame()?, (reversed, stable));

    app.set_retire_mask(true);
    dynamic.set("retire-mask", true.into())?;
    let (renamed, _) = frame()?;
    assert_eq!(renamed, [0, all[1], all[2], 255]);
    app.set_retire_mask(false);
    dynamic.set("retire-mask", false.into())?;
    assert_eq!(frame()?.0, all);
    Ok(())
}

#[test]
fn custom_viewport_pipeline_schedules_only_explicit_passes() -> TestResult {
    use custom_pipeline_ui::CustomPipelineDemo;

    const NAME: &str = "examples/puzzle3d/custom_pipeline.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("CustomPipelineDemo")?;
    let app = CustomPipelineDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let mut aot_gpu = renderer()?;
    let mut interpreted_gpu = renderer()?;
    let mut frame = || -> TestResult<_> {
        let png = aot.render(&mut aot_gpu)?;
        assert_eq!(png, interpreted.render(&mut interpreted_gpu)?);
        let stats = aot_gpu.scene_draw_stats();
        let other = interpreted_gpu.scene_draw_stats();
        assert_eq!(stats.scene_capture_passes, other.scene_capture_passes);
        assert_eq!(stats.raster_pixels, other.raster_pixels);
        Ok((xrack_assets::decode_png(png)?.rgba, stats))
    };
    let pixel = |rgba: &[u8], x: usize| -> [u8; 4] {
        let offset = (282 * 50 + x) * 4;
        std::array::from_fn(|channel| rgba[offset + channel])
    };
    let black = [0, 0, 0, 255];
    let green = [0, 255, 0, 255];
    let red = [255, 0, 0, 255];
    let magenta = [255, 0, 255, 255];

    let (capture, stats) = frame()?;
    assert_eq!(pixel(&capture, 82), black, "default layer is not drawn");
    assert_eq!(pixel(&capture, 200), green);
    assert_eq!(stats.scene_capture_passes, 2);
    assert_eq!(stats.raster_pixels, 0);
    assert_eq!(stats.supersample_resolves, 0);
    assert_eq!(stats.viewport_renders, 1);
    assert_eq!(
        frame()?.1.viewport_renders,
        1,
        "reuse the complete viewport"
    );

    let mut app = weak.upgrade().ok_or("missing custom pipeline demo")?;
    app.set_output(false);
    dynamic.set("output", false.into())?;
    let (empty, stats) = frame()?;
    assert_eq!(pixel(&empty, 82), black);
    assert_eq!(pixel(&empty, 200), black);
    assert_eq!(stats.scene_capture_passes, 2);
    assert_eq!(stats.raster_pixels, 0);

    app.set_effect(true);
    dynamic.set("effect", true.into())?;
    let (effect, stats) = frame()?;
    assert_eq!(pixel(&effect, 82), black);
    assert_eq!(pixel(&effect, 200), magenta);
    assert_eq!(stats.scene_capture_passes, 2);
    assert_eq!(stats.custom_effect_passes, 1);
    assert_eq!(stats.raster_pixels, 0);
    assert_eq!(stats.supersample_resolves, 0);

    app.set_effect(false);
    dynamic.set("effect", false.into())?;
    app.set_output(true);
    dynamic.set("output", true.into())?;
    app.set_custom(false);
    dynamic.set("custom", false.into())?;
    let (default, stats) = frame()?;
    assert_eq!(pixel(&default, 82), red);
    assert_eq!(pixel(&default, 200), green);
    assert!(stats.raster_pixels > 0);
    assert_eq!(stats.supersample_resolves, 1);
    Ok(())
}

#[test]
fn named_effect_uniforms_match_in_single_chain_and_capture_passes() -> TestResult {
    use effect_uniforms_ui::EffectUniformDemo;

    const SOURCE: &str = "examples/puzzle3d/effect_uniforms.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let dynamic = program.create("EffectUniformDemo")?;
    let app = EffectUniformDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreter = PreviewScene::new(Box::new(dynamic.clone()));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut app = weak
        .upgrade()
        .ok_or("missing named effect uniforms fixture")?;
    let mut draw = || -> TestResult<_> {
        let png = aot.render(&mut renderer)?.to_vec();
        assert!(
            png.as_slice() == interpreter.render(&mut renderer)?,
            "shader uniforms differ between backends"
        );
        Ok((
            xrack_assets::decode_png(&png)?.rgba,
            renderer.scene_draw_stats().custom_effect_pipelines,
        ))
    };
    let pixel = |rgba: &[u8], x: usize| {
        let i = (476 * 64 + x) * 4;
        [rgba[i], rgba[i + 1], rgba[i + 2]]
    };
    let (before, pipelines) = draw()?;
    assert!(pipelines > 0);
    let background = pixel(&before, 4);
    for x in [80, 236, 392] {
        let [r, g, b] = pixel(&before, x);
        assert!(
            (89..=96).contains(&r) && r.abs_diff(g) <= 1 && r.abs_diff(b) <= 1,
            "linear half-intensity #808080 with missing field zero at {x}: {r}, {g}, {b}"
        );
    }

    app.set_adjusted(true);
    dynamic.set("adjusted", Value::Bool(true))?;
    let (updated, reused) = draw()?;
    assert_eq!(reused, pipelines);
    for x in [80, 236, 392] {
        let [r, g, b] = pixel(&updated, x);
        assert!(
            r > b && b > g && (126..=130).contains(&g),
            "named int and vector fields at {x}: {r}, {g}, {b}"
        );
    }
    for x in [38, 194, 350] {
        assert_ne!(pixel(&before, x), background);
        assert_eq!(
            pixel(&updated, x),
            background,
            "vertex uniforms moved the quad at {x}"
        );
    }

    app.set_enabled(false);
    dynamic.set("enabled", Value::Bool(false))?;
    let (disabled, reused) = draw()?;
    assert_eq!(reused, pipelines);
    for x in [80, 236, 392] {
        let [r, g, b] = pixel(&disabled, x);
        assert!(b > g && g > r, "bool named uniform at {x}: {r}, {g}, {b}");
    }
    Ok(())
}

#[test]
fn named_effect_uniforms_validate_resolved_shader_types() -> TestResult {
    const SOURCE: &str = "examples/puzzle3d/effect_uniforms.xr";
    for bindings in [
        r#"scene-effect: @shader-url("effects/effect_uniforms.wgsl");
           scene-effect-uniforms: Wrong { gain: true };"#,
        r#"scene-effects: [Pass { shader: @shader-url("effects/effect_uniforms.wgsl"),
                                  uniforms: Wrong { gain: true } }];"#,
        r#"scene-color-capture: "filtered";
           scene-captures: [Capture { name: "filtered", effects: [
               Pass { shader: @shader-url("effects/effect_uniforms.wgsl"),
                      uniforms: Wrong { gain: true } }
           ] }];"#,
    ] {
        let source = format!(
            r#"struct Wrong {{ gain: bool }}
               struct Pass {{ shader: string, uniforms: Wrong }}
               struct Capture {{ name: string, effects: [Pass] }}
               export component BadUniform inherits Window {{ SceneView3D {{ {bindings} }} }}"#
        );
        let preview = xrack_compiler::prepare_preview(&source, SOURCE, Default::default())?;
        let Err(error) = xrack_interpreter::Program::from_module_with_file_resources(
            &preview.module,
            SOURCE,
            None,
        ) else {
            return Err(format!("a mismatched shader uniform compiled for {bindings}").into());
        };
        assert!(
            error
                .to_string()
                .contains(r#"3D shader uniform "gain" expects Float, got bool"#),
            "{error}"
        );
    }
    Ok(())
}

#[test]
fn scene_effect_chain_reuses_half_resolution_targets_and_composites_the_original() -> TestResult {
    use effect_chain_ui::EffectChainDemo;
    use xrack_renderer_wgpu::SceneDrawStats;

    const NAME: &str = "examples/puzzle3d/effect_chain.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, inputs) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    for name in ["effects/blur.wgsl", "effects/halo.wgsl"] {
        assert!(inputs.iter().any(|path| path.ends_with(name)));
    }
    let dynamic = program.create("EffectChainDemo")?;
    let app = EffectChainDemo::new();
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
    let mut draw = || -> TestResult<(Vec<u8>, SceneDrawStats)> {
        let png = aot.render(&mut gpu)?;
        assert!(png == interpreted.render(&mut preview_gpu)?);
        let stats = gpu.scene_draw_stats();
        let interpreted_stats = preview_gpu.scene_draw_stats();
        assert_eq!(
            stats.custom_effect_passes,
            interpreted_stats.custom_effect_passes
        );
        assert_eq!(
            stats.custom_effect_pixels,
            interpreted_stats.custom_effect_pixels
        );
        assert_eq!(
            stats.custom_effect_target_allocations,
            interpreted_stats.custom_effect_target_allocations,
        );
        assert_eq!(
            stats.custom_effect_pipelines,
            interpreted_stats.custom_effect_pipelines
        );
        let raster = xrack_assets::decode_png(png)?;
        assert_eq!(raster.size, [481, 310]);
        Ok((raster.rgba[..481 * 245 * 4].to_vec(), stats))
    };
    let mut app = weak.upgrade().ok_or("missing scene effect chain demo")?;
    app.set_apply_effects(false);
    dynamic.set("apply-effects", Value::Bool(false))?;
    let (original, baseline) = draw()?;
    assert_eq!(baseline.custom_effect_passes, 0);
    assert_eq!(baseline.custom_effect_target_allocations, 0);

    app.set_apply_effects(true);
    app.set_composite(false);
    dynamic.set("apply-effects", Value::Bool(true))?;
    dynamic.set("composite", Value::Bool(false))?;
    let (blurred, blur) = draw()?;
    const HALF_PIXELS: u64 = 241 * 123;
    const FULL_PIXELS: u64 = 481 * 245;
    assert_eq!(blur.custom_effect_passes, 2);
    assert_eq!(blur.custom_effect_pixels, 2 * HALF_PIXELS);
    assert_eq!(blur.custom_effect_pipelines, 1);
    assert_eq!(blur.custom_effect_target_allocations, 2);
    assert_ne!(blurred, original);

    app.set_composite(true);
    dynamic.set("composite", Value::Bool(true))?;
    let (halo, composed) = draw()?;
    assert_eq!(composed.custom_effect_passes - blur.custom_effect_passes, 3);
    assert_eq!(
        composed.custom_effect_pixels - blur.custom_effect_pixels,
        2 * HALF_PIXELS + FULL_PIXELS
    );
    assert_eq!(composed.custom_effect_pipelines, 2);
    assert_eq!(composed.custom_effect_target_allocations, 3);
    let center = (122 * 481 + 240) * 4;
    assert_eq!(&halo[center..center + 4], &original[center..center + 4]);
    assert!(
        original
            .chunks_exact(4)
            .zip(halo.chunks_exact(4))
            .any(|(before, after)| { before == [36, 57, 78, 255] && after[2] > before[2] + 12 }),
        "composite should add a blue halo outside the original geometry"
    );

    let (_, cached) = draw()?;
    assert_eq!(cached.custom_effect_passes, composed.custom_effect_passes);
    assert_eq!(cached.viewport_renders, composed.viewport_renders);
    app.set_radius(14.0);
    dynamic.set("radius", Value::Float(14.0))?;
    let (wider, active) = draw()?;
    assert_ne!(wider, halo);
    assert_eq!(
        active.custom_effect_pipelines,
        composed.custom_effect_pipelines
    );
    assert_eq!(
        active.custom_effect_target_allocations,
        composed.custom_effect_target_allocations
    );

    app.set_composite_first(true);
    dynamic.set("composite-first", Value::Bool(true))?;
    let (reordered, active) = draw()?;
    assert_ne!(reordered, wider);
    assert_eq!(
        active.custom_effect_pipelines,
        composed.custom_effect_pipelines
    );
    assert_eq!(
        active.custom_effect_target_allocations,
        composed.custom_effect_target_allocations
    );
    Ok(())
}

#[test]
fn named_effect_buffers_survive_intervening_passes_and_release_after_the_last_read() -> TestResult {
    use named_effect_buffers_ui::NamedEffectBuffersDemo;
    use xrack_renderer_wgpu::SceneDrawStats;

    const NAME: &str = "examples/puzzle3d/named_effect_buffers.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let interpreted_instance = program.create("NamedEffectBuffersDemo")?;
    let app = NamedEffectBuffersDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(interpreted_instance.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut preview_gpu) = (renderer()?, renderer()?);
    let mut draw = || -> TestResult<(Vec<u8>, SceneDrawStats)> {
        let png = aot.render(&mut gpu)?;
        assert!(png == interpreted.render(&mut preview_gpu)?);
        let stats = gpu.scene_draw_stats();
        let interpreted_stats = preview_gpu.scene_draw_stats();
        assert_eq!(
            stats.custom_effect_passes,
            interpreted_stats.custom_effect_passes
        );
        assert_eq!(
            stats.custom_effect_pipelines,
            interpreted_stats.custom_effect_pipelines
        );
        assert_eq!(
            stats.custom_effect_target_allocations,
            interpreted_stats.custom_effect_target_allocations
        );
        let raster = xrack_assets::decode_png(png)?;
        Ok((raster.rgba[..481 * 245 * 4].to_vec(), stats))
    };
    let center = (122 * 481 + 240) * 4;
    let mut app = weak.upgrade().ok_or("missing named effect buffers demo")?;
    let (cool, initial) = draw()?;
    assert!(cool[center + 2] > cool[center] + 25);
    assert_eq!(initial.custom_effect_passes, 5);
    // The fifth pass can overwrite the first pass's full-size scratch texture.
    assert_eq!(initial.custom_effect_target_allocations, 4);
    assert_eq!(initial.custom_effect_pipelines, 3);

    app.set_tint_amount(0.95);
    interpreted_instance.set("tint-amount", Value::Float(0.95))?;
    let (stronger, refreshed) = draw()?;
    assert!(stronger[center + 2] > cool[center + 2]);
    assert_eq!(
        refreshed.custom_effect_target_allocations,
        initial.custom_effect_target_allocations
    );
    assert_eq!(
        refreshed.custom_effect_pipelines,
        initial.custom_effect_pipelines
    );

    app.set_sharp_input(false);
    interpreted_instance.set("sharp-input", Value::Bool(false))?;
    let (blurred, routed) = draw()?;
    assert_ne!(blurred, stronger);
    assert_eq!(
        routed.custom_effect_target_allocations,
        initial.custom_effect_target_allocations
    );

    app.set_sharp_input(true);
    app.set_use_accent(false);
    interpreted_instance.set("sharp-input", Value::Bool(true))?;
    interpreted_instance.set("use-accent", Value::Bool(false))?;
    let (warm, fallback) = draw()?;
    assert!(warm[center] > warm[center + 2] + 25);
    assert_eq!(
        fallback.custom_effect_passes - routed.custom_effect_passes,
        4
    );
    assert_eq!(
        fallback.custom_effect_target_allocations,
        initial.custom_effect_target_allocations
    );
    assert_eq!(
        fallback.custom_effect_pipelines,
        initial.custom_effect_pipelines
    );
    Ok(())
}

#[test]
fn scene_effect_clock_synchronizes_captures_and_resets_in_both_backends() -> TestResult {
    use effect_clock_ui::EffectClockDemo;

    const SOURCE: &str = "examples/puzzle3d/effect_clock.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let dynamic = program.create("EffectClockDemo")?;
    let app = EffectClockDemo::new();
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
    let mut app = weak.upgrade().ok_or("missing effect clock fixture")?;
    let mut draw = || -> TestResult<([u8; 3], u64, bool)> {
        let png = aot.render(&mut gpu)?;
        assert!(
            png == interpreted.render(&mut preview_gpu)?,
            "effect frame pixels differ between backends"
        );
        assert_eq!(gpu.needs_redraw(), preview_gpu.needs_redraw());
        let image = xrack_assets::decode_png(png)?;
        let red = [65, 240, 367].map(|x| {
            let offset = (70 * image.size[0] as usize + x) * 4;
            assert!(
                image.rgba[offset + 1] > 100,
                "invalid elapsed and delta at pixel {x}"
            );
            image.rgba[offset]
        });
        assert!(
            red[0].abs_diff(red[1]) <= 2,
            "capture and viewport clocks diverged: {red:?}"
        );
        Ok((
            red,
            gpu.scene_draw_stats().custom_effect_passes,
            gpu.needs_redraw(),
        ))
    };

    let (initial, passes, redraw) = draw()?;
    assert!(!redraw);
    assert_eq!(
        draw()?,
        (initial, passes, false),
        "cached views keep the last clock sample"
    );

    app.set_running(true);
    dynamic.set("running", Value::Bool(true))?;
    let (first, _, redraw) = draw()?;
    assert!(
        redraw,
        "clock effects schedule a frame without a history buffer"
    );
    assert!(first[0] > initial[0]);
    let (second, _, redraw) = draw()?;
    assert!(redraw && second[0] > first[0]);
    assert_eq!(
        second[2], initial[2],
        "local frame counts don't leak into another viewport"
    );

    app.set_running(false);
    dynamic.set("running", Value::Bool(false))?;
    let (paused, passes, redraw) = draw()?;
    assert!(!redraw);
    assert_eq!(draw()?, (paused, passes, false));

    app.set_revision(1);
    dynamic.set("revision", Value::Int(1))?;
    let (reset, _, redraw) = draw()?;
    assert_eq!(reset, initial);
    assert!(!redraw);
    Ok(())
}

#[test]
fn aborted_effect_frame_and_other_viewport_generations_do_not_publish_history() -> TestResult {
    use effect_history_ui::EffectHistoryDemo;
    use xrack_layout::Interaction;
    use xrack_runtime::Length;

    let mut app = EffectHistoryDemo::new();
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let interaction = Interaction::default();
    let pixel = |rgba: &[u8], x: usize| -> [u8; 4] {
        let offset = (121 * 480 + x) * 4;
        rgba[offset..offset + 4].try_into().expect("RGBA texel")
    };
    let background = [36, 57, 78, 255];
    gpu.set_scene_observation(700, false);
    gpu.snapshot(&app.render(), 480, 310, 1.0, &interaction)?;

    app.set_object_x(1.4);
    let registration = xrack_renderer_wgpu::register_gpu("abort-effect-history", |_| {
        Err("failed after recording history output".into())
    })?;
    let mut failed = app.render();
    let mut broken = Node::new("CustomRender", Some("abort"));
    for (name, value) in [
        ("renderer", Value::String("abort-effect-history".into())),
        ("width", Value::Length(Length(12.0))),
        ("height", Value::Length(Length(12.0))),
        ("z", Value::Float(200.0)),
    ] {
        broken.try_set_property(name, value).unwrap();
    }
    failed.push_child(broken);
    let aborted = gpu
        .snapshot(&failed, 480, 310, 1.0, &interaction)
        .err()
        .ok_or("expected failed frame")?;
    assert!(aborted.contains("failed after recording history output"));
    assert_eq!(gpu.scene_draw_stats().custom_effect_passes, 2);
    drop(registration);

    app.set_object_x(0.0);
    let recovered = gpu.snapshot(&app.render(), 480, 310, 1.0, &interaction)?;
    assert_ne!(pixel(&recovered.rgba, 170), background);
    assert_eq!(pixel(&recovered.rgba, 310), background);

    gpu.set_scene_observation(701, false);
    let new_generation = gpu.snapshot(&app.render(), 480, 310, 1.0, &interaction)?;
    assert_eq!(pixel(&new_generation.rgba, 170), background);
    assert_eq!(pixel(&new_generation.rgba, 310), background);

    gpu.set_scene_observation(700, false);
    let old_generation = gpu.snapshot(&app.render(), 480, 310, 1.0, &interaction)?;
    assert_eq!(old_generation.rgba, recovered.rgba);
    Ok(())
}
