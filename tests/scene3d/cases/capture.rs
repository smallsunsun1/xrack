use crate::*;

#[test]
fn tone_curves_and_color_adjustments_match_aot_and_interpreter() -> TestResult {
    use xrack_runtime::SceneToneMap;
    const NAME: &str = "examples/puzzle3d/tone.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let interpreted = program.create("ToneDemo")?;
    let generated = tone_ui::ToneDemo::new();
    let weak = generated.as_weak();
    let mut dynamic_view = PreviewScene::new(Box::new(interpreted.clone()));
    let mut aot_view = PreviewScene::new(Box::new(generated));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;

    #[derive(Clone, Copy)]
    struct View {
        curve: SceneToneMap,
        exposure: f64,
        white: f64,
        brightness: f64,
        contrast: f64,
        saturation: f64,
        glow: bool,
        guide_blur: bool,
    }
    let base = View {
        curve: SceneToneMap::Reinhard,
        exposure: 0.7,
        white: 11.2,
        brightness: 1.0,
        contrast: 1.0,
        saturation: 1.0,
        glow: false,
        guide_blur: false,
    };
    let mut render = |view: View| -> TestResult<_> {
        let mut aot = weak.upgrade().ok_or("missing generated tone demo")?;
        aot.set_curve(view.curve);
        aot.set_exposure(view.exposure);
        aot.set_white_point(view.white);
        aot.set_brightness(view.brightness);
        aot.set_contrast(view.contrast);
        aot.set_saturation(view.saturation);
        aot.set_glow(view.glow);
        aot.set_guide_blur(view.guide_blur);
        for (name, value) in [
            ("curve", Value::SceneToneMap(view.curve)),
            ("exposure", Value::Float(view.exposure)),
            ("white-point", Value::Float(view.white)),
            ("brightness", Value::Float(view.brightness)),
            ("contrast", Value::Float(view.contrast)),
            ("saturation", Value::Float(view.saturation)),
            ("glow", Value::Bool(view.glow)),
            ("guide-blur", Value::Bool(view.guide_blur)),
        ] {
            interpreted.set(name, value)?;
        }
        let before = renderer.scene_draw_stats();
        let png = aot_view.render(&mut renderer)?.to_vec();
        let after = renderer.scene_draw_stats();
        assert!(
            png.as_slice() == dynamic_view.render(&mut renderer)?,
            "typed curves and grades render identically"
        );
        assert_eq!(
            interpreted.get("curve")?,
            Value::SceneToneMap(aot.get_curve())
        );
        assert_eq!(
            after.hdr_resolves - before.hdr_resolves,
            1,
            "only one pane selects HDR"
        );
        let image = xrack_assets::decode_png(&png)?;
        assert_eq!(image.size, [480, 300]);
        Ok((
            image,
            [
                after.color_adjustment_resolves - before.color_adjustment_resolves,
                after.color_draws - before.color_draws,
                after.bloom_stages() - before.bloom_stages(),
                after.depth_of_field_passes - before.depth_of_field_passes,
                renderer.scene_mesh_uploads(),
            ],
        ))
    };

    let pixel = |image: &xrack_assets::Raster, x: usize, y: usize| -> [u8; 4] {
        std::array::from_fn(|channel| image.rgba[4 * (480 * y + x) + channel])
    };
    let (reinhard, counts) = render(base)?;
    let ldr = pixel(&reinhard, 475, 12);
    assert_eq!(ldr, [48, 67, 91, 255]);
    let mut signatures = std::collections::HashSet::new();
    for curve in [
        SceneToneMap::None,
        SceneToneMap::Linear,
        SceneToneMap::Reinhard,
        SceneToneMap::Aces,
        SceneToneMap::HejlDawson,
        SceneToneMap::Filmic,
    ] {
        let (frame, work) = render(View { curve, ..base })?;
        assert_eq!(
            work, counts,
            "tone curves reuse draw calls and uploaded meshes"
        );
        assert_eq!(pixel(&frame, 475, 12), ldr);
        let signature = [
            pixel(&frame, 6, 12),
            pixel(&frame, 119, 163),
            pixel(&frame, 119, 82),
        ];
        assert!(
            signatures.insert(signature),
            "{curve:?} has a distinct tone curve"
        );
    }
    let (unmapped, _) = render(View {
        curve: SceneToneMap::None,
        exposure: 0.0,
        ..base
    })?;
    assert_eq!(pixel(&unmapped, 6, 12), ldr);
    let (linear, _) = render(View {
        curve: SceneToneMap::Linear,
        exposure: 0.0,
        ..base
    })?;
    assert_eq!(pixel(&linear, 6, 12), [0, 0, 0, 255]);

    let (filmic, _) = render(View {
        curve: SceneToneMap::Filmic,
        ..base
    })?;
    let (normalized, _) = render(View {
        curve: SceneToneMap::Filmic,
        white: 4.0,
        ..base
    })?;
    assert!(pixel(&normalized, 6, 12)[0] > pixel(&filmic, 6, 12)[0]);

    let (dark, grade) = render(View {
        brightness: 0.0,
        ..base
    })?;
    assert_eq!(grade[0], 2);
    assert_eq!(pixel(&dark, 6, 12), [0, 0, 0, 255]);
    assert_eq!(pixel(&dark, 475, 12), [0, 0, 0, 255]);
    let (flat, _) = render(View {
        contrast: 0.0,
        ..base
    })?;
    let pivot = pixel(&flat, 6, 12);
    assert!(pivot[0].abs_diff(118) <= 1);
    assert_eq!(pixel(&flat, 119, 163), pivot);
    assert_eq!(pixel(&flat, 475, 12), pivot);

    let (gray, effects) = render(View {
        glow: true,
        guide_blur: true,
        saturation: 0.0,
        ..base
    })?;
    assert_eq!(&effects[..4], &[2, counts[1], 9, 3]);
    for x in [119, 360] {
        let [r, g, b, a] = pixel(&gray, x, 163);
        assert!(
            r == g && g == b && a == 255,
            "grade is applied after bloom and focus"
        );
    }
    eprintln!(
        "All six tone maps produced distinct swatch signatures; {} mesh draws reused",
        counts[1]
    );
    Ok(())
}

#[test]
fn viewport_render_samples_publish_once_and_keep_their_gpu_owner() -> TestResult {
    use std::time::Duration;
    use texture_size_ui::RenderStatsDemo;
    use xrack_runtime::RenderStats3D;

    const NAME: &str = "examples/puzzle3d/texture_size.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("RenderStatsDemo")?;
    let app = RenderStatsDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let read = |name: &str| -> TestResult<RenderStats3D> {
        match dynamic.get(name)? {
            Value::RenderStats3D(stats) => Ok(stats),
            _ => Err(format!("{name} did not return render statistics").into()),
        }
    };
    let mut app = weak.upgrade().ok_or("missing 3D statistics demo")?;
    aot.render(&mut renderer)?;
    let first_present = renderer.presentation_cadence_feedback();
    aot.render(&mut renderer)?;
    let second_present = renderer.presentation_cadence_feedback();
    second_present.record(1_016_667);
    first_present.record(1_000_000);
    assert!(!app.get_left_sample().valid && !read("left-sample")?.valid);
    assert!(!renderer.viewport_gpu_timing_pending());

    app.set_left_ticket(11);
    app.set_right_ticket(22);
    aot.render(&mut renderer)?;
    let aot_left = app.get_left_sample();
    let aot_right = app.get_right_sample();
    assert!(aot_left.presentation_timing_valid && aot_right.presentation_timing_valid);
    assert_eq!(aot_left.presentation_frame, aot_left.frame - 1);
    assert_eq!(aot_left.presentation_frame, aot_right.presentation_frame);
    assert_eq!(aot_left.presentation_interval_micros, 16_667);
    assert_eq!(aot_left.max_presentation_interval_micros, 16_667);
    assert_eq!(aot_left.presentations_per_second, 2);
    assert_eq!(app.get_presented_per_second(), 2);

    // A separate preview has a separate model identity. Warm each preview
    // immediately before requesting a sample of its retained viewport.
    interpreted.render(&mut renderer)?;
    dynamic.set("left-ticket", 11_i64.into())?;
    dynamic.set("right-ticket", 22_i64.into())?;
    interpreted.render(&mut renderer)?;

    let dynamic_left = read("left-sample")?;
    let dynamic_right = read("right-sample")?;
    for (left, right) in [(&aot_left, &aot_right), (&dynamic_left, &dynamic_right)] {
        assert!(left.valid && right.valid);
        assert_eq!((left.revision, right.revision), (11, 22));
        assert_eq!(left.frame, right.frame);
        assert!(left.frame_timing_valid && right.frame_timing_valid);
        assert_eq!(left.frame_interval_micros, right.frame_interval_micros);
        assert_eq!(left.frames_per_second, right.frames_per_second);
        assert!(left.frames_per_second > 0);
        assert!(left.max_frame_interval_micros >= left.frame_interval_micros);
        assert_eq!(
            (left.resource_frame, right.resource_frame),
            (left.frame, right.frame)
        );
        assert_eq!(left.graphics_backend, right.graphics_backend);
        assert!(!left.graphics_backend.is_empty());
        assert_eq!(left.cached_mesh_bytes, right.cached_mesh_bytes);
        assert_eq!(left.cached_mesh_buffers, right.cached_mesh_buffers);
        assert!(left.cached_mesh_bytes > 0 && left.cached_mesh_buffers > 0);
        assert!(left.scene_draw_pipelines > 0);
        assert!(left.viewport_cache_bytes >= 200 * 132 * 4);
        assert_eq!(left.viewport_cache_bytes, right.viewport_cache_bytes);
        assert_eq!(left.allocator_available, right.allocator_available);
        if left.allocator_available {
            assert!(left.device_allocations > 0);
            assert!(left.device_reserved_bytes >= left.device_allocated_bytes);
        }
        assert_eq!((left.output_width, right.output_width), (168, 200));
        assert_eq!((left.output_height, right.output_height), (132, 132));
        assert_eq!(
            (left.work.as_str(), right.work.as_str()),
            ("offscreen", "retained")
        );
        assert_eq!((left.raster_width, right.raster_width), (168, 0));
        assert!(left.mesh_draws > 0 && left.mesh_vertices > 0);
        assert_eq!(right.mesh_draws, 0);
        assert!(left.commands_complete && right.commands_complete);
        assert_eq!(left.render_passes, 2, "scene color plus HDR display");
        assert_eq!(left.draw_calls, left.mesh_draws + 1);
        assert_eq!(left.draw_vertex_references, left.mesh_vertices + 3);
        assert_eq!([left.compute_passes, left.compute_dispatches], [0, 0]);
        assert_eq!(
            [
                right.render_passes,
                right.compute_passes,
                right.compute_dispatches,
                right.draw_calls,
                right.draw_vertex_references
            ],
            [0; 5],
        );
    }
    assert_ne!(aot_left.frame, dynamic_left.frame);
    assert_eq!(aot_left.mesh_draws, dynamic_left.mesh_draws);
    assert_eq!(aot_left.mesh_vertices, dynamic_left.mesh_vertices);
    assert_eq!(aot_left.cached_mesh_bytes, dynamic_left.cached_mesh_bytes);
    assert_eq!(app.get_left_mesh_bytes(), aot_left.cached_mesh_bytes);
    assert_eq!(app.get_gpu_backend(), aot_left.graphics_backend);
    assert_eq!(app.get_submitted_per_second(), aot_left.frames_per_second);
    assert_eq!(
        dynamic.get("submitted-per-second")?,
        Value::Int(dynamic_left.frames_per_second)
    );
    assert_eq!(
        dynamic.get("left-mesh-bytes")?,
        Value::Int(dynamic_left.cached_mesh_bytes)
    );
    assert_eq!(
        dynamic.get("gpu-backend")?,
        Value::String(dynamic_left.graphics_backend.clone())
    );
    assert_eq!(app.get_left_draw_calls(), aot_left.draw_calls);
    assert!(app.get_left_commands_complete());
    assert_eq!(
        dynamic.get("left-draw-calls")?,
        Value::Int(dynamic_left.draw_calls)
    );
    assert_eq!(dynamic.get("left-commands-complete")?, Value::Bool(true));

    // Toggling the inspector cannot discard a pending application sample.
    renderer.set_viewport_statistics_enabled(true);
    renderer.set_viewport_statistics_enabled(false);
    for _ in 0..120 {
        renderer.poll_viewport_gpu_timing();
        if !renderer.render_stats_pending() {
            break;
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    let latest_aot = app.get_left_sample();
    let latest_dynamic = read("left-sample")?;
    assert_eq!(latest_aot.frame, aot_left.frame);
    assert_eq!(latest_dynamic.frame, dynamic_left.frame);
    if latest_aot.gpu_supported {
        assert!(latest_aot.gpu_valid && latest_aot.gpu_passes > 0);
        assert!(latest_dynamic.gpu_valid && latest_dynamic.gpu_passes > 0);
    }
    assert!(!app.get_right_sample().gpu_valid && !read("right-sample")?.gpu_valid);
    aot.render(&mut renderer)?;
    interpreted.render(&mut renderer)?;
    assert_eq!(latest_aot, app.get_left_sample());
    assert_eq!(latest_dynamic, read("left-sample")?);
    assert!(!renderer.needs_redraw());
    assert!(!renderer.render_stats_pending());

    app.set_left_ticket(0);
    dynamic.set("left-ticket", 0_i64.into())?;
    aot.render(&mut renderer)?;
    interpreted.render(&mut renderer)?;
    assert!(!app.get_left_sample().valid && !read("left-sample")?.valid);
    assert_eq!(aot_right, app.get_right_sample());
    assert_eq!(dynamic_right, read("right-sample")?);
    Ok(())
}

#[test]
fn capture_subpasses_augment_independently_in_aot_and_interpreter() -> TestResult {
    use augment_texture_inputs_ui::CaptureSubpassAugmentDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const SOURCE: &str = "examples/puzzle3d/augment_texture_inputs.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let dynamic = program.create("CaptureSubpassAugmentDemo")?;
    let native = CaptureSubpassAugmentDemo::new();
    let weak = native.as_weak();
    let mut aot = PreviewScene::new(Box::new(native));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let available = gpu
        .device
        .limits()
        .max_sampled_textures_per_shader_stage
        .saturating_sub(13);
    let mut app = weak.upgrade().ok_or("missing subpass augmentation demo")?;
    let mut frame = || -> TestResult<_> {
        let png = aot.render(&mut gpu)?;
        assert_eq!(png, interpreted.render(&mut other)?);
        let image = xrack_assets::decode_png(png)?;
        let pixels: [[u8; 4]; 2] = [188, 249].map(|x| {
            let offset = (image.size[0] as usize * 56 + x) * 4;
            std::array::from_fn(|channel| image.rgba[offset + channel])
        });
        let stats = |gpu: &Renderer| {
            let stats = gpu.scene_draw_stats();
            [
                stats.scene_capture_passes,
                stats.item_texture_captures,
                stats.mesh_vertex_bytes_uploaded,
                stats.custom_material_pipeline_builds,
            ]
        };
        let work = stats(&gpu);
        assert_eq!(work, stats(&other));
        Ok((pixels, work))
    };

    let (color, color_work) = frame()?;
    assert_eq!(color[0], color[1]);
    assert_eq!(color_work[1], 0);
    assert_eq!(color_work[3], 0);
    app.set_dim_blue(true);
    dynamic.set("dim-blue", true.into())?;
    assert_eq!(frame()?, (color, color_work));
    if available < 2 {
        return Ok(());
    }

    app.set_read_data(true);
    dynamic.set("read-data", true.into())?;
    let (augmented, augmented_work) = frame()?;
    assert_eq!(augmented[0], [255, 255, 0, 255]);
    assert!(
        augmented[1][2] > 120 && augmented[1][2] < 160,
        "{augmented:?}"
    );
    assert_eq!(augmented_work[1], 1);
    assert_eq!(frame()?, (augmented, augmented_work));

    app.set_dim_red(true);
    dynamic.set("dim-red", true.into())?;
    let (dimmed, dimmed_work) = frame()?;
    assert_eq!(dimmed, [[128, 255, 0, 255], augmented[1]]);
    assert_eq!(dimmed_work[0], augmented_work[0] + 2);
    assert_eq!(dimmed_work[1..], augmented_work[1..]);

    app.set_dim_blue(false);
    dynamic.set("dim-blue", false.into())?;
    let (adjusted, adjusted_work) = frame()?;
    assert_eq!(adjusted[0], dimmed[0]);
    assert_eq!(adjusted[1][2], 255);
    assert_eq!(adjusted_work[0], dimmed_work[0] + 1);
    assert_eq!(adjusted_work[1..], dimmed_work[1..]);

    app.set_use_first(false);
    dynamic.set("use-first", false.into())?;
    let (original, original_work) = frame()?;
    assert_ne!(original[0], adjusted[0]);
    assert_eq!(original[1], adjusted[1]);
    app.set_dim_red(false);
    dynamic.set("dim-red", false.into())?;
    assert_eq!(frame()?, (original, original_work));
    Ok(())
}

#[test]
fn published_named_attachments_feed_images_and_other_capture_passes() -> TestResult {
    use capture_data_outputs_ui::CaptureNamedPublicationDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const SOURCE: &str = "examples/puzzle3d/capture_data_outputs.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let dynamic = program.create("CaptureNamedPublicationDemo")?;
    let native = CaptureNamedPublicationDemo::new();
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
        .ok_or("missing published color attachment demo")?;
    let mut frame = || -> TestResult<_> {
        let png = aot.render(&mut gpu)?;
        assert_eq!(png, interpreted.render(&mut other)?);
        let image = xrack_assets::decode_png(png)?;
        let pixels: [[u8; 4]; 4] = [40, 120, 200, 280].map(|x| {
            let offset = (image.size[0] as usize * 40 + x) * 4;
            std::array::from_fn(|channel| image.rgba[offset + channel])
        });
        let counts = |gpu: &Renderer| {
            let stats = gpu.scene_draw_stats();
            [
                stats.scene_capture_passes,
                stats.scene_capture_feedback_edges,
            ]
        };
        let work = counts(&gpu);
        assert_eq!(work, counts(&other));
        Ok((pixels, work))
    };
    let (initial, work) = frame()?;
    let peak = if full_precision { 225 } else { 188 };
    assert_eq!(
        initial[0], initial[1],
        "named and indexed paths share the same output"
    );
    assert!(initial[0][0] > 100);
    assert_eq!(initial[2..], [[188, 225, peak, 255]; 2]);
    assert_eq!(frame()?, (initial, work));

    app.set_reversed(true);
    dynamic.set("reversed", true.into())?;
    let (moved, moved_work) = frame()?;
    assert_eq!(moved[0], initial[0]);
    assert!(moved[1][0] > initial[1][0]);
    assert_eq!(moved[2..], initial[2..]);
    assert_eq!(moved_work[1], 0);
    assert_eq!(frame()?, (moved, moved_work));

    app.set_rename_mask(true);
    dynamic.set("rename-mask", true.into())?;
    let (missing, _) = frame()?;
    assert_eq!(missing[0], [0, 0, 0, 255]);
    assert_eq!(missing[1], moved[1]);
    assert_eq!(missing[2..], [[0, 225, peak, 255]; 2]);
    app.set_rename_mask(false);
    dynamic.set("rename-mask", false.into())?;
    assert_eq!(frame()?.0, moved);
    Ok(())
}

#[test]
fn viewport_outputs_share_color_targets_and_resolve_dependency_chains() -> TestResult {
    use viewport_texture_ui::ViewportTextureDemo;

    const NAME: &str = "examples/puzzle3d/viewport_texture.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ViewportTextureDemo")?;
    let app = ViewportTextureDemo::new();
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
    let mut frame = |expected: u64| -> TestResult<_> {
        let before = [
            aot_gpu.scene_draw_stats(),
            interpreted_gpu.scene_draw_stats(),
        ];
        let png = aot.render(&mut aot_gpu)?;
        assert_eq!(png, interpreted.render(&mut interpreted_gpu)?);
        let pixels = xrack_assets::decode_png(png)?.rgba;
        let stats = [
            aot_gpu.scene_draw_stats(),
            interpreted_gpu.scene_draw_stats(),
        ];
        for (before, after) in before.into_iter().zip(stats) {
            assert_eq!(after.viewport_renders - before.viewport_renders, expected);
            assert_eq!(
                after.viewport_inline_renders, 0,
                "exported source composition uses the same offscreen output"
            );
        }
        Ok((pixels, stats[0]))
    };
    let pixel = |rgba: &[u8], x: usize, y: usize| {
        let offset = (474 * y + x) * 4;
        rgba[offset..offset + 4].to_vec()
    };
    let (initial, stats) = frame(3)?;
    assert_eq!(stats.item_texture_captures, 2, "including the hidden relay");
    assert_eq!(stats.viewport_texture_composites, 2);
    assert_eq!(frame(0)?.0, initial);
    let mut app = weak.upgrade().ok_or("missing viewport texture demo")?;
    assert_eq!(
        [app.get_source_pixels(), app.get_relay_pixels()],
        [200, 148]
    );
    assert_eq!(dynamic.get("source-pixels")?, Value::Int(200));
    assert_eq!(dynamic.get("relay-pixels")?, Value::Int(148));
    app.set_orange(true);
    dynamic.set("orange", true.into())?;
    let (orange, stats) = frame(3)?;
    assert_ne!(pixel(&orange, 116, 116), pixel(&initial, 116, 116));
    assert_ne!(pixel(&orange, 348, 116), pixel(&initial, 348, 116));
    assert_eq!(stats.item_texture_captures, 4);
    assert_eq!(frame(0)?.0, orange);

    app.set_hide_source(true);
    dynamic.set("hide-source", true.into())?;
    let (hidden, _) = frame(0)?;
    assert_ne!(pixel(&hidden, 116, 116), pixel(&orange, 116, 116));
    assert_eq!(pixel(&hidden, 348, 116), pixel(&orange, 348, 116));

    app.set_mips(true);
    dynamic.set("mips", true.into())?;
    let (_, stats) = frame(2)?;
    assert!(stats.item_texture_mip_passes > 1);
    assert_eq!(stats.item_texture_mip_allocations, 1);
    frame(0)?;

    app.set_feedback(true);
    dynamic.set("feedback", true.into())?;
    let (cycle, _) = frame(3)?;
    assert_eq!(
        frame(0)?.0,
        cycle,
        "back edges never read prior-frame outputs"
    );
    app.set_feedback(false);
    dynamic.set("feedback", false.into())?;
    let (restored, _) = frame(3)?;
    assert_ne!(pixel(&cycle, 348, 116), pixel(&restored, 348, 116));

    app.set_show_consumer(false);
    dynamic.set("show-consumer", Value::Bool(false))?;
    frame(0)?;
    assert_eq!([app.get_source_pixels(), app.get_relay_pixels()], [0, 0]);
    assert_eq!(dynamic.get("source-pixels")?, Value::Int(0));
    assert_eq!(dynamic.get("relay-pixels")?, Value::Int(0));
    Ok(())
}

#[test]
fn stationary_viewport_accumulates_linear_color_and_reuses_it_in_both_backends() -> TestResult {
    const NAME: &str = "examples/puzzle3d/quality.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("QualityDemo")?;
    let generated = quality_ui::QualityDemo::new();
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

    struct Frame {
        viewport: Vec<u8>,
        work: [u64; 2],
        pending: bool,
    }
    let viewport_bytes = 480 * 248 * 4;
    let mut draw = |samples, yaw, hdr, supersampling| -> TestResult<Frame> {
        let mut app = weak.upgrade().ok_or("missing viewport quality demo")?;
        app.set_aa_frames(samples);
        app.set_yaw(yaw);
        app.set_hdr(hdr);
        app.set_aa_scale(supersampling);
        for (name, value) in [
            ("aa-frames", Value::Int(samples)),
            ("yaw", Value::Float(yaw)),
            ("hdr", Value::Bool(hdr)),
            ("aa-scale", Value::Float(supersampling)),
        ] {
            dynamic.set(name, value)?;
        }
        let before = gpu.scene_draw_stats();
        let png = aot.render_animated(&mut gpu)?.to_vec();
        assert!(png.as_slice() == interpreted.render_animated(&mut preview_gpu)?);
        let after = gpu.scene_draw_stats();
        let pending = aot.next_frame_delay().is_some();
        assert_eq!(pending, interpreted.next_frame_delay().is_some());
        assert_eq!(pending, gpu.needs_redraw());
        assert_eq!(app.get_picked(), "near");
        assert_eq!(dynamic.get("picked")?, Value::String("near".into()));
        Ok(Frame {
            viewport: xrack_assets::decode_png(&png)?.rgba[..viewport_bytes].to_vec(),
            work: [
                after.viewport_renders - before.viewport_renders,
                after.progressive_aa_samples - before.progressive_aa_samples,
            ],
            pending,
        })
    };

    let baseline = draw(0, 0.0, false, 1.0)?;
    let unsupported = draw(3, 0.0, false, 1.0)?;
    assert!(!baseline.pending && !unsupported.pending);
    assert_eq!(baseline.viewport, unsupported.viewport);
    for samples in [2, 4, 8] {
        let centered = draw(samples, 0.0, false, 1.0)?;
        assert_eq!(centered.work, [1, 0]);
        assert!(centered.pending);
        assert_eq!(centered.viewport, baseline.viewport);
        let mut image = centered.viewport;
        for index in 0..samples {
            let accumulated = draw(samples, 0.0, false, 1.0)?;
            assert_eq!(accumulated.work, [1, 1]);
            assert_eq!(accumulated.pending, index + 1 < samples);
            image = accumulated.viewport;
        }
        let background = [0x17, 0x23, 0x33, 0xff];
        let covered = baseline
            .viewport
            .chunks_exact(4)
            .zip(image.chunks_exact(4))
            .filter(|(before, after)| *before == background && *after != background)
            .count();
        assert!(
            covered > 20,
            "{samples} samples added coverage to {covered} pixels"
        );
        let reused = draw(samples, 0.0, false, 1.0)?;
        assert_eq!(reused.work, [0, 0]);
        assert!(!reused.pending);
        assert!(reused.viewport == image);
        eprintln!("{samples} accumulated samples add coverage to {covered} pixels");
    }

    // Moving mid-sequence displays the new centered HDR image without ghosting.
    let reference = draw(0, 16.0, true, 1.5)?;
    assert_eq!(draw(4, 0.0, true, 1.5)?.work, [1, 0]);
    assert_eq!(draw(4, 0.0, true, 1.5)?.work, [1, 1]);
    let moved = draw(4, 16.0, true, 1.5)?;
    assert_eq!(moved.work, [1, 0]);
    assert!(moved.viewport == reference.viewport);
    for index in 0..4 {
        let frame = draw(4, 16.0, true, 1.5)?;
        assert_eq!(frame.work, [1, 1]);
        assert_eq!(frame.pending, index < 3);
    }
    assert_eq!(draw(4, 16.0, true, 1.5)?.work, [0, 0]);
    Ok(())
}

#[test]
fn failed_viewport_sample_restarts_without_partial_history() -> TestResult {
    use xrack_layout::Interaction;
    use xrack_runtime::Length;

    let mut app = quality_ui::QualityDemo::new();
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let input = Interaction::default();
    app.set_aa_frames(2);
    let scene = app.render();
    let centered = gpu.snapshot(&scene, 480, 300, 1.0, &input)?;
    assert!(gpu.needs_redraw());

    let registration =
        xrack_renderer_wgpu::register_gpu("abort-progressive-aa", |_| Err("bad sample".into()))?;
    let mut broken = Node::new("CustomRender", Some("abort"));
    for (name, value) in [
        ("renderer", Value::String("abort-progressive-aa".into())),
        ("width", Value::Length(Length(24.0))),
        ("height", Value::Length(Length(24.0))),
        ("z", Value::Float(200.0)),
    ] {
        broken.try_set_property(name, value).unwrap();
    }
    let mut failing = scene.clone();
    failing.push_child(broken);
    let failed = gpu
        .snapshot(&failing, 480, 300, 1.0, &input)
        .err()
        .ok_or("expected failed frame")?;
    assert!(failed.contains("bad sample"));
    assert_eq!(gpu.scene_draw_stats().progressive_aa_samples, 1);
    drop(registration);

    let restarted = gpu.snapshot(&scene, 480, 300, 1.0, &input)?;
    assert!(restarted.rgba == centered.rgba);
    assert!(gpu.needs_redraw());
    assert_eq!(gpu.scene_draw_stats().progressive_aa_samples, 1);
    let _ = gpu.snapshot(&scene, 480, 300, 1.0, &input)?;
    assert!(gpu.needs_redraw());
    let _ = gpu.snapshot(&scene, 480, 300, 1.0, &input)?;
    assert!(!gpu.needs_redraw());
    assert_eq!(gpu.scene_draw_stats().progressive_aa_samples, 3);
    Ok(())
}

#[test]
fn paired_capture_shares_the_opaque_draw_and_preserves_its_attachments() -> TestResult {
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
    dynamic.set("offscreen-composition", Value::Bool(true))?;
    dynamic.set("paired-capture", Value::Bool(true))?;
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
    let mut draw = || -> TestResult<(Vec<u8>, [u64; 5])> {
        draw_number += 1;
        let png = aot.render(&mut gpu)?;
        assert!(
            png == interpreted.render(&mut other_gpu)?,
            "backend pixels differ at draw {draw_number}"
        );
        let image = xrack_assets::decode_png(png)?;
        let counts = |renderer: &Renderer| {
            let stats = renderer.scene_draw_stats();
            [
                stats.scene_capture_passes,
                stats.scene_capture_mrt_passes,
                stats.scene_capture_bytes_allocated,
                stats.mesh_vertex_bytes_uploaded,
                stats.scene_capture_geometry_draws,
            ]
        };
        let work = counts(&gpu);
        assert_eq!(work, counts(&other_gpu));
        Ok((image.rgba[4 * 480 * 50..4 * 480 * 245].to_vec(), work))
    };

    let (separate, first) = draw()?;
    assert_eq!(first[..3], [2, 0, PIXELS * 20], "{first:?}");
    assert!(first[4] > 0);
    let sample = |pixels: &[u8], x: usize, y: usize| -> [u8; 3] {
        std::array::from_fn(|channel| pixels[4 * (480 * (y - 50) + x) + channel])
    };
    assert_ne!(sample(&separate, 180, 144), sample(&separate, 300, 144));
    let mut app = weak.upgrade().ok_or("missing paired capture fixture")?;
    app.set_combine_capture_attachments(true);
    dynamic.set("combine-capture-attachments", Value::Bool(true))?;
    let (paired, second) = draw()?;
    assert!(
        paired == separate,
        "MRT preserves lit color and depth/normal data"
    );
    assert_eq!(
        second,
        [
            first[0] + 1,
            1,
            first[2] + PIXELS * 20,
            first[3],
            first[4] * 2
        ]
    );
    assert_eq!(draw()?.1, second, "retained joint capture needs no redraw");

    app.set_paired_all_attachments(true);
    dynamic.set("paired-all-attachments", Value::Bool(true))?;
    let (over_budget, third) = draw()?;
    assert_ne!(sample(&over_budget, 300, 144), sample(&paired, 300, 144));
    assert_eq!(
        third[0..2],
        [second[0] + 1, 1],
        "wide HDR uses separate passes"
    );
    assert_eq!(third[2], second[2] + PIXELS * 16);
    assert_eq!(third[3], first[3]);

    app.set_paired_capture_format("r8".into());
    dynamic.set("paired-capture-format", Value::String("r8".into()))?;
    let (packed, fourth) = draw()?;
    assert_eq!(sample(&packed, 180, 144)[1..], [0, 0]);
    assert_eq!(sample(&packed, 300, 144), sample(&over_budget, 300, 144));
    assert_eq!(
        fourth[0..2],
        [third[0] + 1, 2],
        "packed color fits all attachments"
    );
    assert_eq!(fourth[2], third[2] + PIXELS * 17);
    assert_eq!(fourth[3], first[3]);
    assert_eq!(draw()?.1, fourth);

    app.set_combine_capture_attachments(false);
    dynamic.set("combine-capture-attachments", Value::Bool(false))?;
    assert!(
        draw()?.0 == packed,
        "all four material attachments match separate draws"
    );
    Ok(())
}

#[test]
fn named_capture_loads_selected_attachments_across_frames() -> TestResult {
    use capture_subpasses_ui::CaptureSubpassesDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const SOURCE: &str = "examples/puzzle3d/capture_subpasses.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let interpreted =
        xrack_interpreter::Program::from_module(&preview.module)?.create("CaptureSubpassesDemo")?;
    let native = CaptureSubpassesDemo::new();
    let weak = native.as_weak();
    let mut aot = PreviewScene::new(Box::new(native));
    let mut app = weak.upgrade().ok_or("missing subpass demo")?;
    let mut dynamic = PreviewScene::new(Box::new(interpreted.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut frame = || -> TestResult<([[u8; 4]; 3], u64, u64)> {
        let png = aot.render(&mut gpu)?;
        assert_eq!(png, dynamic.render(&mut preview_gpu)?);
        let image = xrack_assets::decode_png(png)?;
        let mut pixels = [[0; 4]; 3];
        for (pixel, x) in pixels.iter_mut().zip([50, 82, 112]) {
            let offset = (60 * image.size[0] as usize + x) * 4;
            pixel.copy_from_slice(&image.rgba[offset..offset + 4]);
        }
        let stats = gpu.scene_draw_stats();
        Ok((
            pixels,
            stats.scene_capture_passes,
            stats.scene_capture_bytes_allocated,
        ))
    };

    app.set_preserve_color(true);
    interpreted.set("preserve-color", Value::Bool(true))?;
    let ([red, _, background], first_passes, bytes) = frame()?;
    app.set_move_near(true);
    interpreted.set("move-near", Value::Bool(true))?;
    let (trail, next_passes, next_bytes) = frame()?;
    assert_eq!([trail[0], trail[2]], [red; 2], "{trail:?}");
    assert_eq!(next_passes, first_passes + 1);
    assert_eq!(next_bytes, bytes, "reuse the color allocation");
    assert_eq!(frame()?, (trail, next_passes, next_bytes), "idle capture");
    app.set_attachment_reset_revision(1);
    interpreted.set("attachment-reset-revision", Value::Int(1))?;
    let (reset, _, reset_bytes) = frame()?;
    assert_eq!([reset[0], reset[2]], [background, red]);
    assert_eq!(reset_bytes, bytes, "reset clears the existing allocation");

    app.set_move_near(false);
    interpreted.set("move-near", Value::Bool(false))?;
    app.set_preserve_color(false);
    interpreted.set("preserve-color", Value::Bool(false))?;
    app.set_preserve_depth_stencil(true);
    interpreted.set("preserve-depth-stencil", Value::Bool(true))?;
    assert_eq!(frame()?.0, [red, red, background]);
    app.set_draw_near(false);
    interpreted.set("draw-near", Value::Bool(false))?;
    assert_eq!(
        frame()?.0,
        [background; 3],
        "retained depth occludes the far model"
    );
    app.set_ignore_depth(true);
    interpreted.set("ignore-depth", Value::Bool(true))?;
    let (masked, _, _) = frame()?;
    assert!(
        masked[1][2] > masked[1][0] && masked[1] != background,
        "{masked:?}"
    );
    assert_eq!(
        masked[2], background,
        "retained stencil masks the far model"
    );
    app.set_attachment_reset_revision(2);
    interpreted.set("attachment-reset-revision", Value::Int(2))?;
    assert_eq!(frame()?.0, [background; 3], "reset clears retained stencil");
    Ok(())
}
