use crate::*;

#[test]
fn viewport_cache_reuses_completed_color_across_2d_frames_and_compares_both_backends() -> TestResult
{
    use viewport_cache_ui::ViewportCacheDemo;
    use xrack_runtime::{Color, Length};

    const NAME: &str = "examples/puzzle3d/viewport_cache.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ViewportCacheDemo")?;
    let mut app = ViewportCacheDemo::new();
    for fps in [12, 0] {
        app.set_reference_fps(fps);
        dynamic.set("reference-fps", Value::Int(fps))?;
        for root in [app.render_shared(), dynamic.try_render()?] {
            let reference = root
                .children
                .iter()
                .find(|v| v.element_id() == Some("reference-view"))
                .ok_or("missing reference viewport")?;
            assert_eq!(reference.int("render-fps"), Some(fps));
        }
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
    let mut gpu = renderer()?;
    let mut preview_gpu = renderer()?;
    #[derive(Clone, Copy, Debug)]
    struct Settings {
        cache: bool,
        reference: bool,
        tick: i64,
        angle: f64,
        light: f64,
        color: Color,
        offset: f64,
        opacity: f64,
        pixels: i64,
        effects: bool,
        dpi: f32,
    }
    struct Frame {
        image: xrack_assets::Raster,
        work: [u64; 3],
        allocations: u64,
        shadow_passes: u64,
        effects: [u64; 2],
    }
    let mut draw = |frame: Settings| -> TestResult<Frame> {
        let mut app = weak.upgrade().ok_or("missing viewport cache demo")?;
        app.set_use_cache(frame.cache);
        app.set_reference(frame.reference);
        app.set_tick(frame.tick);
        app.set_angle(frame.angle);
        app.set_light_angle(frame.light);
        app.set_ball_color(frame.color);
        app.set_offset(Length(frame.offset));
        app.set_scene_alpha(frame.opacity);
        app.set_fixed_size(frame.pixels);
        app.set_effects(frame.effects);
        for (name, value) in [
            ("use-cache", Value::Bool(frame.cache)),
            ("reference", Value::Bool(frame.reference)),
            ("tick", Value::Int(frame.tick)),
            ("angle", Value::Float(frame.angle)),
            ("light-angle", Value::Float(frame.light)),
            ("ball-color", Value::Color(frame.color)),
            ("offset", Value::Length(Length(frame.offset))),
            ("scene-alpha", Value::Float(frame.opacity)),
            ("fixed-size", Value::Int(frame.pixels)),
            ("effects", Value::Bool(frame.effects)),
        ] {
            dynamic.set(name, value)?;
        }
        let prior = gpu.scene_draw_stats();
        let png = aot.render_scaled(&mut gpu, frame.dpi)?.to_vec();
        let after = gpu.scene_draw_stats();
        assert!(
            png.as_slice() == interpreted.render_scaled(&mut preview_gpu, frame.dpi)?,
            "{frame:?}"
        );
        Ok(Frame {
            image: xrack_assets::decode_png(&png)?,
            work: [
                after.viewport_renders - prior.viewport_renders,
                after.viewport_cache_hits - prior.viewport_cache_hits,
                after.raster_pixels - prior.raster_pixels,
            ],
            allocations: after.viewport_cache_allocations,
            shadow_passes: gpu.scene_shadow_passes(),
            effects: [after.bloom_stages(), after.depth_of_field_passes],
        })
    };
    let base = Settings {
        cache: true,
        reference: false,
        tick: 0,
        angle: 0.0,
        light: -34.0,
        color: Color(0xe8b158ff),
        offset: 0.0,
        opacity: 1.0,
        pixels: 0,
        effects: true,
        dpi: 1.0,
    };
    let first = draw(base)?;
    assert_eq!(first.work, [1, 0, 256 * 202]);
    assert_eq!(first.allocations, 1);
    assert!(first.shadow_passes > 0 && first.effects.into_iter().all(|passes| passes > 0));
    let count = draw(Settings { tick: 1, ..base })?;
    assert_eq!(count.work, [0, 1, 0]);
    assert_eq!(count.shadow_passes, first.shadow_passes);
    assert_eq!(count.effects, first.effects);
    let view_bytes = 552 * 236 * 4;
    assert!(count.image.rgba[..view_bytes] == first.image.rgba[..view_bytes]);
    assert!(count.image.rgba[view_bytes..] != first.image.rgba[view_bytes..]);

    let moved = draw(Settings {
        offset: 7.0,
        opacity: 0.7,
        ..base
    })?;
    assert_eq!(moved.work, [0, 1, 0]);
    assert!(moved.image.rgba[..view_bytes] != first.image.rgba[..view_bytes]);
    let both = Settings {
        reference: true,
        ..base
    };
    let shared = draw(both)?;
    assert_eq!(shared.work, [0, 2, 0]);
    let rotated = draw(Settings {
        angle: 25.0,
        ..both
    })?;
    assert_eq!(rotated.work, [1, 1, 256 * 202]);
    assert_eq!(
        rotated.allocations, 2,
        "the sampled texture stays intact for the other view"
    );
    let right_pixels = |frame: &Frame| -> Vec<u8> {
        (34..236)
            .flat_map(|y| {
                frame.image.rgba[4 * (552 * y + 284)..4 * (552 * y + 540)]
                    .iter()
                    .copied()
            })
            .collect()
    };
    assert!(right_pixels(&rotated) == right_pixels(&shared));
    assert!(rotated.image.rgba[..view_bytes] != shared.image.rgba[..view_bytes]);

    let relit = draw(Settings {
        light: -55.0,
        ..base
    })?;
    assert_eq!(relit.work, [1, 0, 256 * 202]);
    assert_eq!(relit.allocations, rotated.allocations);
    let recolored = draw(Settings {
        color: Color(0xc7658aff),
        light: -55.0,
        ..base
    })?;
    assert_eq!(recolored.work, [1, 0, 256 * 202]);
    assert!(recolored.image.rgba[..view_bytes] != relit.image.rgba[..view_bytes]);
    let without_effects = draw(Settings {
        effects: false,
        ..base
    })?;
    assert_eq!(without_effects.work, [1, 0, 256 * 202]);
    assert!(without_effects.image.rgba[..view_bytes] != first.image.rgba[..view_bytes]);

    let fixed = Settings {
        pixels: 128,
        ..base
    };
    let fixed_first = draw(fixed)?;
    assert_eq!(fixed_first.work, [1, 0, 128 * 128]);
    let retina = draw(Settings { dpi: 2.0, ..fixed })?;
    assert_eq!(retina.image.size, [1104, 620]);
    assert_eq!(retina.work, [0, 1, 0]);
    let uncached = draw(Settings {
        cache: false,
        ..fixed
    })?;
    assert_eq!(uncached.work, [1, 0, 128 * 128]);
    assert!(uncached.image.rgba[..view_bytes] == fixed_first.image.rgba[..view_bytes]);
    Ok(())
}

#[test]
fn prepared_scene_preloads_meshes_and_images_over_frames_in_both_backends() -> TestResult {
    use resource_preload_ui::ResourcePreloadDemo;

    const NAME: &str = "examples/puzzle3d/resource_preload.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ResourcePreloadDemo")?;
    let app = ResourcePreloadDemo::new();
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
    let blank = aot.render_animated(&mut aot_gpu)?.to_vec();
    assert_eq!(blank, interpreted.render_animated(&mut interpreted_gpu)?);
    for gpu in [&aot_gpu, &interpreted_gpu] {
        let stats = gpu.scene_draw_stats();
        assert_eq!(stats.preloaded_meshes, 2, "bounded work in first frame");
        assert_eq!(gpu.scene_mesh_uploads(), 2);
        assert!(stats.scene_image_uploads > 0);
        assert_eq!(gpu.scene_instance_uploads(), 0, "preload does not draw");
    }
    assert!(aot.next_frame_delay().is_some());
    assert!(interpreted.next_frame_delay().is_some());
    let mut handle = weak.upgrade().ok_or("missing preload demo")?;
    assert_eq!(handle.get_picked(), "");
    assert_eq!(dynamic.get("picked")?, Value::String("".into()));

    // Removing an in-flight request ends its work. Resuming it reuses
    // buffers and images held by the underlying geometry and material assets.
    handle.set_warm(false);
    dynamic.set("warm", false.into())?;
    assert_eq!(
        aot.render_animated(&mut aot_gpu)?,
        interpreted.render_animated(&mut interpreted_gpu)?
    );
    assert_eq!(aot_gpu.scene_draw_stats().preloaded_meshes, 2);
    assert_eq!(interpreted_gpu.scene_draw_stats().preloaded_meshes, 2);
    assert!(aot.next_frame_delay().is_none());
    handle.set_warm(true);
    dynamic.set("warm", true.into())?;
    assert_eq!(blank, aot.render_animated(&mut aot_gpu)?);
    assert_eq!(blank, interpreted.render_animated(&mut interpreted_gpu)?);
    assert_eq!(aot_gpu.scene_draw_stats().preloaded_meshes, 4);
    assert_eq!(interpreted_gpu.scene_draw_stats().preloaded_meshes, 4);
    assert!(aot.next_frame_delay().is_some());
    assert!(interpreted.next_frame_delay().is_some());
    assert_eq!(blank, aot.render_animated(&mut aot_gpu)?);
    assert_eq!(blank, interpreted.render_animated(&mut interpreted_gpu)?);
    let images = aot_gpu.scene_draw_stats().scene_image_uploads;
    assert_eq!(
        images,
        interpreted_gpu.scene_draw_stats().scene_image_uploads
    );
    for (backend, gpu) in [("AOT", &aot_gpu), ("interpreter", &interpreted_gpu)] {
        let stats = gpu.scene_draw_stats();
        assert_eq!(
            stats.preloaded_meshes,
            5,
            "{backend}, mesh uploads: {}",
            gpu.scene_mesh_uploads()
        );
        assert_eq!(
            stats.viewport_renders, 1,
            "preloads reuse the visible texture"
        );
        assert_eq!(gpu.scene_mesh_uploads(), 5);
    }
    assert!(aot.next_frame_delay().is_none());
    assert!(interpreted.next_frame_delay().is_none());

    handle.set_show_gallery(true);
    dynamic.set("show-gallery", true.into())?;
    let shown = aot.render_animated(&mut aot_gpu)?.to_vec();
    assert_eq!(shown, interpreted.render_animated(&mut interpreted_gpu)?);
    assert_ne!(shown, blank);
    assert_eq!(handle.get_picked(), "crate");
    assert_eq!(dynamic.get("picked")?, Value::String("crate".into()));
    let mut view = xrack_assets::decode_png(&shown)?.rgba;
    for detail in [1, 2, 0] {
        handle.set_detail(detail);
        dynamic.set("detail", detail.into())?;
        let image = aot.render_animated(&mut aot_gpu)?;
        assert_eq!(image, interpreted.render_animated(&mut interpreted_gpu)?);
        let next = xrack_assets::decode_png(image)?.rgba;
        let viewport = 480 * 240 * 4;
        assert_ne!(view[..viewport], next[..viewport], "LOD {detail}");
        view = next;
        assert_eq!(handle.get_picked(), "crate");
        assert_eq!(dynamic.get("picked")?, Value::String("crate".into()));
        assert_eq!(aot_gpu.scene_mesh_uploads(), 5, "AOT LOD {detail}");
        assert_eq!(
            interpreted_gpu.scene_mesh_uploads(),
            5,
            "interpreter LOD {detail}"
        );
    }
    for gpu in [&aot_gpu, &interpreted_gpu] {
        assert_eq!(gpu.scene_mesh_uploads(), 5, "first draw reuses vertex data");
        assert_eq!(
            gpu.scene_draw_stats().scene_image_uploads,
            images,
            "first draw reuses material images"
        );
    }

    let mut cold = ResourcePreloadDemo::new();
    cold.set_warm(false);
    let mut cold_gpu = renderer()?;
    let weak = cold.as_weak();
    let mut cold = PreviewScene::new(Box::new(cold));
    cold.render_animated(&mut cold_gpu)?;
    assert_eq!(cold_gpu.scene_mesh_uploads(), 0);
    assert_eq!(cold_gpu.scene_draw_stats().scene_image_uploads, 0);
    let mut handle = weak.upgrade().ok_or("missing cold demo")?;
    handle.set_show_gallery(true);
    for (detail, uploads) in [(0, 3), (1, 4), (2, 5)] {
        handle.set_detail(detail);
        cold.render_animated(&mut cold_gpu)?;
        assert_eq!(cold_gpu.scene_mesh_uploads(), uploads, "cold LOD {detail}");
    }
    assert_eq!(cold_gpu.scene_draw_stats().scene_image_uploads, images);
    Ok(())
}

#[test]
fn programmable_capture_outputs_allocate_on_demand_and_split_by_budget() -> TestResult {
    use capture_data_outputs_ui::CaptureDataOutputsDemo;

    const PATH: &str = "examples/puzzle3d/capture_data_outputs.xr";
    const PIXELS: u64 = 216 * 88;
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(PATH)?, PATH, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, PATH, None)?;
    let dynamic = program.create("CaptureDataOutputsDemo")?;
    let app = CaptureDataOutputsDemo::new();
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
    let r32 = output_format_supported(&gpu, wgpu::TextureFormat::R32Float, false);
    let rgba32 = output_format_supported(&gpu, wgpu::TextureFormat::Rgba32Float, false);
    let wide_bytes = if rgba32 { 16 } else { 8 };
    let byte_limit = u64::from(gpu.device.limits().max_color_attachment_bytes_per_sample);
    let mut frame = || -> TestResult<([u8; 4], [u64; 3])> {
        let png = aot.render(&mut gpu)?;
        assert!(png == interpreted.render(&mut preview_gpu)?);
        let image = xrack_assets::decode_png(png)?;
        let offset = (240 * 52 + 120) * 4;
        let pixel = std::array::from_fn(|channel| image.rgba[offset + channel]);
        let counts = |renderer: &Renderer| {
            let stats = renderer.scene_draw_stats();
            [
                stats.scene_capture_passes,
                stats.scene_capture_mrt_passes,
                stats.scene_capture_bytes_allocated,
            ]
        };
        let work = counts(&gpu);
        assert_eq!(work, counts(&preview_gpu));
        Ok((pixel, work))
    };
    let (first, work) = frame()?;
    assert_eq!(first, [137, 0, 0, 255]);
    assert_eq!(work, [1, 1, PIXELS * 10]);
    assert_eq!(frame()?.1, work);

    let mut app = weak.upgrade().ok_or("missing programmable capture demo")?;
    app.set_extra(true);
    dynamic.set("extra", true.into())?;
    let (compact, work) = frame()?;
    assert_eq!(compact[..2], [137, 188]);
    let blue = if r32 { 255u8 } else { 187u8 };
    assert!(compact[2].abs_diff(blue) <= 1, "{compact:?}");
    assert_eq!(work, [2, 2, PIXELS * (if r32 { 16 } else { 14 })]);
    assert_eq!(frame()?.1, work);

    app.set_wide(true);
    dynamic.set("wide", true.into())?;
    let (wide, resized) = frame()?;
    assert_eq!(wide[..2], compact[..2]);
    let blue = if rgba32 { 255u8 } else { 187u8 };
    assert!(wide[2].abs_diff(blue) <= 1, "{wide:?}");
    assert_eq!(resized[2] - work[2], PIXELS * 3 * wide_bytes);
    if 8 + 3 * wide_bytes > byte_limit {
        assert!(
            resized[0] - work[0] > 1,
            "separate passes fit the device attachment budget"
        );
    } else {
        assert_eq!(resized[0] - work[0], 1);
    }
    assert_eq!(frame()?.1, resized);
    Ok(())
}

#[test]
fn color_captures_load_upstream_attachments_and_share_resolved_aliases() -> TestResult {
    use capture_composite_ui::CaptureCompositeDemo;

    const NAME: &str = "examples/puzzle3d/capture_composite.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("CaptureCompositeDemo")?;
    dynamic.set("offscreen-composition", Value::Bool(true))?;
    dynamic.set("compare-capture-alias", Value::Bool(true))?;
    let mut app = CaptureCompositeDemo::new();
    app.set_offscreen_composition(true);
    app.set_compare_capture_alias(true);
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
    let mut draw = || -> TestResult<([[u8; 3]; 2], [u64; 4])> {
        let rendered = aot.render(&mut gpu)?;
        assert!(rendered == interpreted.render(&mut preview_gpu)?);
        let image = xrack_assets::decode_png(rendered)?;
        let pixels = [220, 72].map(|x| {
            let start = 4 * (144 * 480 + x);
            std::array::from_fn(|channel| image.rgba[start + channel])
        });
        let counts = |renderer: &Renderer| {
            let stats = renderer.scene_draw_stats();
            [
                stats.scene_capture_passes,
                stats.scene_capture_bytes_allocated,
                stats.scene_capture_composite_draws,
                stats.scene_capture_feedback_edges,
            ]
        };
        let work = counts(&gpu);
        assert_eq!(work, counts(&preview_gpu));
        Ok((pixels, work))
    };
    let (occluded, first) = draw()?;
    assert!(occluded[0][2] > occluded[0][0] + 85, "{occluded:?}");
    assert!(occluded[1][0] > occluded[1][2] + 55, "{occluded:?}");
    assert_eq!(
        first,
        [3, 480 * 288 * 44, 2, 0],
        "two aliases share one forward pass"
    );
    assert_eq!(draw()?.1, first);

    let mut app = weak.upgrade().ok_or("missing capture composition demo")?;
    app.set_share_depth(false);
    dynamic.set("share-depth", Value::Bool(false))?;
    let (no_depth, unchanged_allocation) = draw()?;
    assert!(no_depth[0][0] > occluded[0][0] + 85, "{no_depth:?}");
    assert_eq!(no_depth[1], occluded[1]);
    assert_eq!(unchanged_allocation, [4, first[1], first[2] + 2, 0]);

    app.set_share_depth(true);
    dynamic.set("share-depth", Value::Bool(true))?;
    app.set_different_camera(true);
    dynamic.set("different-camera", Value::Bool(true))?;
    assert_eq!(draw()?, (no_depth, [4, first[1], first[2] + 3, 0]));

    app.set_different_camera(false);
    dynamic.set("different-camera", Value::Bool(false))?;
    app.set_compare_capture_alias(false);
    dynamic.set("compare-capture-alias", Value::Bool(false))?;
    app.set_lighting_source("relay".to_string());
    dynamic.set("lighting-source", Value::String("relay".to_string()))?;
    let (cycle, work) = draw()?;
    assert!(
        cycle[0]
            .into_iter()
            .zip([25, 45, 68])
            .all(|(a, b)| a.abs_diff(b) <= 2),
        "{cycle:?}"
    );
    assert!(cycle[1][0] > cycle[1][2] + 55, "{cycle:?}");
    assert_eq!(work[3], 2, "both feedback edges are removed");
    assert_eq!(
        work[1], first[1],
        "unused relay never allocates a color target"
    );

    app.set_lighting_source("lighting".to_string());
    dynamic.set("lighting-source", Value::String("lighting".to_string()))?;
    assert_eq!(draw()?.0, occluded);
    Ok(())
}

#[test]
fn capture_mrt_schedules_upstream_reads_without_merging_dependent_outputs() -> TestResult {
    use capture_composite_ui::CaptureCompositeDemo;

    const NAME: &str = "examples/puzzle3d/capture_composite.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let render = |combine: bool,
                  background: &str,
                  source: &str,
                  mask: bool|
     -> TestResult<(Vec<u8>, [u64; 6])> {
        let dynamic = program.create("CaptureCompositeDemo")?;
        let mut app = CaptureCompositeDemo::new();
        app.set_offscreen_composition(true);
        app.set_paired_capture(true);
        app.set_paired_material_data(true);
        app.set_data_sample_input(true);
        app.set_combine_capture_attachments(combine);
        app.set_paired_background_capture(background.into());
        app.set_data_input_capture(source.into());
        app.set_paired_stencil(mask);
        for (name, value) in [
            ("offscreen-composition", true),
            ("paired-capture", true),
            ("paired-material-data", true),
            ("data-sample-input", true),
            ("combine-capture-attachments", combine),
            ("paired-stencil", mask),
        ] {
            dynamic.set(name, Value::Bool(value))?;
        }
        dynamic.set(
            "paired-background-capture",
            Value::String(background.into()),
        )?;
        dynamic.set("data-input-capture", Value::String(source.into()))?;
        let mut aot = PreviewScene::new(Box::new(app));
        let mut interpreted = PreviewScene::new(Box::new(dynamic));
        let renderer = || {
            pollster::block_on(Renderer::new(
                wgpu::Instance::new(
                    wgpu::InstanceDescriptor::new_without_display_handle_from_env(),
                ),
                None,
            ))
        };
        let (mut gpu, mut other_gpu) = (renderer()?, renderer()?);
        let image = aot.render(&mut gpu)?.to_vec();
        assert!(
            image == interpreted.render(&mut other_gpu)?,
            "backend output for {combine} {background} {source} {mask}"
        );
        let counts = |renderer: &Renderer| {
            let stats = renderer.scene_draw_stats();
            [
                stats.scene_capture_passes,
                stats.scene_capture_mrt_passes,
                stats.scene_capture_composite_draws,
                stats.scene_capture_feedback_edges,
                stats.scene_capture_stencil_copies,
                stats.scene_capture_stencil_reuses,
            ]
        };
        let work = counts(&gpu);
        assert_eq!(work, counts(&other_gpu));
        assert!(image == aot.render(&mut gpu)?);
        assert_eq!(work, counts(&gpu), "published captures are reusable");
        let image = xrack_assets::decode_png(&image)?;
        Ok((image.rgba[4 * 480 * 50..4 * 480 * 245].to_vec(), work))
    };
    let sample = |image: &[u8], x: usize, y: usize, channel: usize| {
        image[4 * (480 * (y - 50) + x) + channel]
    };
    for (background, source, mask, split, joined, feedback, seeded) in [
        ("", "accent", false, 4, 2, 0, 1),
        ("accent", "accent", false, 4, 2, 0, 2),
        ("lighting", "accent", false, 5, 4, 0, 2),
        ("lighting", "lighting", false, 4, 3, 2, 2),
        ("accent", "accent", true, 5, 3, 0, 2),
    ] {
        let (separate, a) = render(false, background, source, mask)?;
        let (combined, b) = render(true, background, source, mask)?;
        assert!(
            separate == combined,
            "visible result for {background} {source} {mask}"
        );
        assert_eq!(a, [split, 0, seeded, feedback, 0, if mask { 3 } else { 0 }]);
        assert_eq!(b, [joined, 1, seeded, feedback, 0, u64::from(mask)]);
        if background == "accent" {
            assert!(
                sample(&combined, 50, 144, 1) > 180,
                "uncovered color inherits the source"
            );
        }
        if !mask && source == "accent" {
            assert!(
                sample(&combined, 300, 144, 1) > 200,
                "data hook sees its source"
            );
        }
    }
    Ok(())
}

#[test]
fn window_preload_reports_ready_with_no_viewport_in_both_backends() -> TestResult {
    use resource_preload_ui::StandalonePreloadDemo;

    const NAME: &str = "examples/puzzle3d/resource_preload.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("StandalonePreloadDemo")?;
    let app = StandalonePreloadDemo::new();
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
    let mut handle = weak.upgrade().ok_or("missing standalone preload demo")?;
    assert!(!handle.get_ready());
    assert_eq!(dynamic.get("ready")?, Value::Bool(false));
    for _ in 0..8 {
        assert_eq!(
            aot.render_animated(&mut aot_gpu)?,
            interpreted.render_animated(&mut interpreted_gpu)?
        );
        if handle.get_ready() {
            break;
        }
    }
    assert!(handle.get_ready());
    assert_eq!(dynamic.get("ready")?, Value::Bool(true));
    let uploads = aot_gpu.scene_mesh_uploads();
    assert_eq!(uploads, 3);
    assert_eq!(interpreted_gpu.scene_mesh_uploads(), uploads);
    assert_eq!(aot_gpu.scene_draw_stats().viewport_renders, 0);
    assert_eq!(interpreted_gpu.scene_draw_stats().viewport_renders, 0);

    handle.set_show_scene(true);
    dynamic.set("show-scene", true.into())?;
    assert_eq!(
        aot.render_animated(&mut aot_gpu)?,
        interpreted.render_animated(&mut interpreted_gpu)?
    );
    assert_eq!(aot_gpu.scene_mesh_uploads(), uploads);
    assert_eq!(interpreted_gpu.scene_mesh_uploads(), uploads);
    Ok(())
}

#[test]
fn direct_mesh_sources_preload_without_a_viewport_in_both_backends() -> TestResult {
    use resource_preload_ui::DirectMeshPreloadDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const SOURCE: &str = "examples/puzzle3d/resource_preload.xr";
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
    let live = program.create("DirectMeshPreloadDemo")?;
    let mut app = DirectMeshPreloadDemo::new();
    let mut aot = PreviewScene::new(Box::new(app.as_weak().upgrade().ok_or("missing demo")?));
    let mut interpreted = PreviewScene::new(Box::new(live.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut draw = || -> TestResult<_> {
        let png = aot.render_animated(&mut gpu)?.to_vec();
        assert!(png.as_slice() == interpreted.render_animated(&mut other)?);
        let stats = gpu.scene_draw_stats();
        let other_stats = other.scene_draw_stats();
        let uploads = gpu.scene_mesh_uploads();
        assert_eq!(uploads, other.scene_mesh_uploads());
        assert_eq!(stats.preloaded_meshes, other_stats.preloaded_meshes);
        assert_eq!(
            stats.mesh_vertex_bytes_uploaded,
            other_stats.mesh_vertex_bytes_uploaded
        );
        assert_eq!(stats.viewport_renders, other_stats.viewport_renders);
        Ok((png, uploads, stats))
    };

    assert!(!app.get_ready());
    let (_, _, first) = draw()?;
    assert_eq!(first.preloaded_meshes, 2, "first frame's transfer budget");
    let mut frame = draw()?;
    for _ in 0..8 {
        if app.get_ready() {
            break;
        }
        frame = draw()?;
    }
    assert!(app.get_ready(), "mesh source list should finish");
    let (idle, uploads, warmed) = frame;
    assert_eq!(live.get("ready")?, Value::Bool(true));
    assert!(
        uploads >= 3,
        "automatic LODs and the imported meshes are warm"
    );
    assert_eq!(warmed.viewport_renders, 0);

    let sources = app.get_mesh_sources();
    assert_eq!(sources.first(), sources.last());
    let mut with_missing_source = sources.clone();
    with_missing_source.push("missing:asset".into());
    app.set_mesh_sources(with_missing_source.clone());
    live.set("mesh-sources", Value::StringList(with_missing_source))?;
    assert_eq!(draw()?.1, uploads);
    assert!(!app.get_ready());
    assert_eq!(live.get("ready")?, Value::Bool(false));

    app.set_mesh_sources(sources.clone());
    live.set("mesh-sources", Value::StringList(sources))?;
    assert_eq!(draw()?.1, uploads);
    assert!(app.get_ready());
    app.set_show_scene(true);
    live.set("show-scene", Value::Bool(true))?;
    let (visible, visible_uploads, shown) = draw()?;
    assert_ne!(idle, visible);
    assert_eq!(
        visible_uploads, uploads,
        "first visible frame reuses the uploads"
    );
    assert_eq!(shown.preloaded_meshes, warmed.preloaded_meshes);
    assert_eq!(
        shown.mesh_vertex_bytes_uploaded,
        warmed.mesh_vertex_bytes_uploaded
    );
    assert!(shown.viewport_renders > 0);
    Ok(())
}
