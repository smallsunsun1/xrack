use crate::*;

#[test]
fn prepared_scene_preloads_fixed_and_automatic_lods_in_both_backends() -> TestResult {
    use resource_preload_ui::ResourcePreloadDemo;

    const NAME: &str = "examples/puzzle3d/resource_preload.xr";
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
    for (automatic, force_lod, uploads) in [(false, 0.0, 3), (false, 1.0, 4), (true, -1.0, 5)] {
        let mut app = ResourcePreloadDemo::new();
        app.set_automatic(automatic);
        app.set_force_lod(force_lod);
        let weak = app.as_weak();
        let dynamic = program.create("ResourcePreloadDemo")?;
        dynamic.set("automatic", automatic.into())?;
        dynamic.set("force-lod", force_lod.into())?;
        let mut aot = PreviewScene::new(Box::new(app));
        let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
        let mut aot_gpu = renderer()?;
        let mut interpreted_gpu = renderer()?;
        for _ in 0..6 {
            assert_eq!(
                aot.render_animated(&mut aot_gpu)?,
                interpreted.render_animated(&mut interpreted_gpu)?
            );
            if aot.next_frame_delay().is_none() && interpreted.next_frame_delay().is_none() {
                break;
            }
        }
        assert!(aot.next_frame_delay().is_none());
        assert!(interpreted.next_frame_delay().is_none());
        let mut handle = weak.upgrade().ok_or("missing LOD preload demo")?;
        handle.set_show_gallery(true);
        dynamic.set("show-gallery", true.into())?;
        for detail in [2, 1, 0] {
            handle.set_detail(detail);
            dynamic.set("detail", detail.into())?;
            let before = aot_gpu.scene_draw_stats().lod_objects;
            assert_eq!(
                aot.render_animated(&mut aot_gpu)?,
                interpreted.render_animated(&mut interpreted_gpu)?
            );
            if detail == 2 {
                assert_eq!(
                    aot_gpu.scene_draw_stats().lod_objects - before,
                    u64::from(force_lod != 0.0)
                );
            }
            for gpu in [&aot_gpu, &interpreted_gpu] {
                assert_eq!(
                    gpu.scene_mesh_uploads(),
                    uploads,
                    "auto={automatic}, fixed={force_lod}"
                );
                assert_eq!(gpu.scene_draw_stats().preloaded_meshes, uploads);
            }
        }
    }
    Ok(())
}

#[test]
fn reverse_device_depth_renders_the_near_panel_at_a_forward_depth_tie() -> TestResult {
    use reverse_depth_ui::ReverseDepthDemo;

    const NAME: &str = "examples/puzzle3d/reverse_depth.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let dynamic =
        xrack_interpreter::Program::from_module(&preview.module)?.create("ReverseDepthDemo")?;
    let app = ReverseDepthDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut uploads = None;
    for (reversed, msaa) in [(false, false), (true, false), (true, true), (false, true)] {
        let mut app = weak.upgrade().ok_or("missing depth demo")?;
        app.set_reversed(reversed);
        app.set_msaa(msaa);
        dynamic.set("reversed", reversed.into())?;
        dynamic.set("msaa", msaa.into())?;
        assert_eq!(app.get_picked(), "near-panel");
        assert_eq!(dynamic.get("picked")?, Value::String("near-panel".into()));

        let mut reference = None;
        for prepass in [false, true] {
            app.set_prepass(prepass);
            dynamic.set("prepass", prepass.into())?;
            let before = gpu.scene_draw_stats().material_depth_prepass_draws;
            let png = aot.render(&mut gpu)?.to_vec();
            assert_eq!(png.as_slice(), interpreted.render(&mut gpu)?);
            let current = gpu.scene_mesh_uploads();
            assert_eq!(*uploads.get_or_insert(current), current);
            let raster = xrack_assets::decode_png(&png)?;
            let work = gpu.scene_draw_stats().material_depth_prepass_draws - before;
            assert_eq!(work > 0, prepass);
            let view = raster.rgba[..432 * 252 * 4].to_vec();
            if let Some(before) = &reference {
                assert!(
                    view == *before,
                    "prepass changed depth at reversed={reversed}, msaa={msaa}"
                );
            } else {
                reference = Some(view);
            }
        }
        let raster = reference.ok_or("missing reference image")?;
        let pixel = 4 * (126 * 432 + 216);
        if reversed {
            assert!(
                raster[pixel] > raster[pixel + 2].saturating_add(30),
                "expected the orange near panel, msaa={msaa}",
            );
        }
        let (view, _) = inspect(&aot)?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(scene)) = view.properties.get("model")
        else {
            return Err("missing precision scene".into());
        };
        let camera = scene
            .camera("eye", [432.0, 252.0])
            .ok_or("missing precision camera")?;
        assert_eq!(camera.reverse_depth(), reversed);
        let [far, near] = [0.0, 0.02].map(|z| {
            let clip = camera.clip_position([0.0, 0.0, z]);
            clip[2] / clip[3]
        });
        if reversed {
            assert!(near > far);
        } else {
            assert_eq!(near, far);
        }
    }
    Ok(())
}

#[test]
fn viewport_world_queries_share_the_view_lod_and_visibility_in_both_backends() -> TestResult {
    use lod_ui::LodDemo;
    use xrack_runtime::Hit3D;

    const NAME: &str = "examples/puzzle3d/lod.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("LodDemo")?;
    let app = LodDemo::new();
    assert!(!app.get_view_ray().valid);
    assert!(!app.get_nearest().valid);
    assert_eq!(dynamic.get("view-ray")?, Value::Hit3D(Hit3D::default()));
    assert_eq!(dynamic.get("nearest")?, Value::Hit3D(Hit3D::default()));
    let weak = app.as_weak();
    let mut generated = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut app = weak.upgrade().ok_or("missing viewport query example")?;
    let device = pollster::block_on(xrack_renderer_wgpu::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderer = Renderer::with_device(device)?;
    let mut frame =
        |app: &mut LodDemo, layers: i64, max: f64, visible_distance: f64| -> TestResult<_> {
            app.set_probe_layers(layers);
            app.set_probe_max(max);
            app.set_visible_distance(visible_distance);
            dynamic.set("probe-layers", Value::Int(layers))?;
            dynamic.set("probe-max", Value::Float(max))?;
            dynamic.set("visible-distance", Value::Float(visible_distance))?;
            let image = generated.render(&mut renderer)?.to_vec();
            assert_eq!(image, interpreted.render(&mut renderer)?);
            let ray = app.get_view_ray();
            let nearest = app.get_nearest();
            for (name, value) in [
                ("view-ray", ray.clone()),
                ("view-ray-row", app.get_view_ray_row()),
                ("view-ray-instance", app.get_view_ray_instance()),
                ("nearest", nearest.clone()),
                ("nearest-row", app.get_nearest_row()),
            ] {
                assert_eq!(dynamic.get(name)?, Value::Hit3D(value), "{name}");
            }
            let all = app.get_view_rays();
            let subset = app.get_view_ray_subset();
            for (name, value) in [("view-rays", &all), ("view-ray-subset", &subset)] {
                let Value::Hit3DList(hits) = dynamic.get(name)? else {
                    return Err("world ray returned an unexpected list type".into());
                };
                assert_eq!(hits.into_snapshot(), *value, "{name}");
            }
            assert_eq!(app.get_view_ray_row(), ray);
            assert_eq!(app.get_nearest_row(), nearest);
            Ok((ray, nearest, all, subset, app.get_view_ray_instance()))
        };
    app.set_distance(40.0);
    dynamic.set("distance", Value::Float(40.0))?;
    let (ray, nearest, all, subset, _) = frame(&mut app, 1, 20.0, -1.0)?;
    assert!(ray.valid && nearest.valid);
    assert_eq!(ray.row_index, 1);
    assert!((ray.position.z - 0.5).abs() < 0.00001);
    assert!((ray.distance - 9.5).abs() < 0.00001);
    assert!((nearest.position.z - ray.position.z).abs() < 0.00001);
    assert!((nearest.distance - 9.5).abs() < 0.00001);
    assert_eq!(all, vec![ray.clone()]);
    assert_eq!(subset, vec![ray]);
    assert!((app.get_world_hit().position.z - 1.0).abs() < 0.00001);
    for (layers, max, visible_distance) in [(2, 20.0, -1.0), (1, 9.0, -1.0), (1, 20.0, 12.0)] {
        let (ray, nearest, all, subset, _) = frame(&mut app, layers, max, visible_distance)?;
        assert!(!ray.valid && !nearest.valid);
        assert!(all.is_empty() && subset.is_empty());
    }
    app.set_probe_rows(vec![9, -1]);
    dynamic.set("probe-rows", Value::IntList(vec![9, -1]))?;
    let (_, _, all, subset, _) = frame(&mut app, 1, 20.0, -1.0)?;
    assert_eq!(all.len(), 1);
    assert!(subset.is_empty());

    app.set_clip_far(12.0);
    dynamic.set("clip-far", Value::Float(12.0))?;
    let (ray, nearest, _, _, _) = frame(&mut app, 1, 20.0, -1.0)?;
    assert!(!app.get_camera_hit().valid);
    assert!(ray.valid && nearest.valid);
    app.set_clip_far(100.0);
    dynamic.set("clip-far", Value::Float(100.0))?;

    app.set_full_detail(true);
    dynamic.set("full-detail", Value::Bool(true))?;
    let (primary, nearest, _, _, _) = frame(&mut app, 1, 20.0, -1.0)?;
    assert!((primary.position.z - 1.0).abs() < 0.00001);
    assert!((nearest.position.z - 1.0).abs() < 0.00001);

    app.set_instanced(true);
    app.set_automatic(true);
    dynamic.set("instanced", Value::Bool(true))?;
    dynamic.set("automatic", Value::Bool(true))?;
    let (ray, _, _, _, instance) = frame(&mut app, 1, 20.0, -1.0)?;
    assert!(ray.valid && ray.instance_index == 0);
    assert_eq!(instance, ray);
    Ok(())
}

#[test]
fn custom_scene_effect_reads_depth_and_reuses_pipelines_in_both_backends() -> TestResult {
    use custom_effect_ui::CustomEffectDemo;
    use xrack_assets::{Raster, decode_png};
    use xrack_renderer_wgpu::SceneDrawStats;

    const NAME: &str = "examples/puzzle3d/custom_effect.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, inputs) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    assert!(
        inputs
            .iter()
            .any(|path| path.ends_with("effects/hologram.wgsl"))
    );
    let dynamic = program.create("CustomEffectDemo")?;
    let app = CustomEffectDemo::new();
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
    let mut draw = || -> TestResult<(Raster, SceneDrawStats)> {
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
        Ok((decode_png(png)?, stats))
    };
    let pixel = |image: &Raster, x: u32, y: u32| -> [u8; 4] {
        let at = ((y * image.size[0] + x) * 4) as usize;
        image.rgba[at..at + 4].try_into().expect("four channels")
    };
    let mut app = weak.upgrade().ok_or("missing effect demo")?;
    app.set_enabled_effect(false);
    dynamic.set("enabled-effect", Value::Bool(false))?;
    let (plain, stats) = draw()?;
    let original = pixel(&plain, 240, 122);
    let background = pixel(&plain, 56, 44);
    assert_eq!(stats.custom_effect_passes, 0);
    assert_eq!(stats.custom_effect_pipelines, 0);

    app.set_enabled_effect(true);
    app.set_use_depth(false);
    dynamic.set("enabled-effect", Value::Bool(true))?;
    dynamic.set("use-depth", Value::Bool(false))?;
    let (color_only, stats) = draw()?;
    assert_eq!(pixel(&color_only, 240, 122), original);
    assert_eq!(pixel(&color_only, 56, 44), background);
    assert_eq!(stats.custom_effect_passes, 1);
    assert_eq!(stats.custom_effect_pipelines, 1);

    app.set_use_depth(true);
    dynamic.set("use-depth", Value::Bool(true))?;
    let (hologram, stats) = draw()?;
    let tinted = pixel(&hologram, 240, 122);
    assert!(
        tinted[0] < original[0] && tinted[2] > original[2],
        "{original:?} vs {tinted:?}"
    );
    assert_eq!(pixel(&hologram, 56, 44), background);
    assert_eq!(stats.custom_effect_passes, 2);
    assert_eq!(stats.custom_effect_pipelines, 2);
    let (_, reused) = draw()?;
    assert_eq!(reused.custom_effect_passes, stats.custom_effect_passes);
    assert_eq!(reused.viewport_renders, stats.viewport_renders);

    app.set_amount(0.5);
    dynamic.set("amount", Value::Float(0.5))?;
    let (half, stats) = draw()?;
    let mixed = pixel(&half, 240, 122);
    assert!(original[2] < mixed[2] && mixed[2] < tinted[2]);
    assert_ne!(mixed, original);
    assert_eq!(stats.custom_effect_passes, 3);
    assert_eq!(stats.custom_effect_pipelines, 2);

    app.set_msaa(true);
    dynamic.set("msaa", Value::Bool(true))?;
    let (multisampled, stats) = draw()?;
    assert!(pixel(&multisampled, 240, 122)[2] > original[2]);
    assert_eq!(pixel(&multisampled, 56, 44), background);
    assert_eq!(stats.custom_effect_passes, 4);
    assert_eq!(stats.custom_effect_pipelines, 3);
    assert!(stats.multisample_resolves > 0);

    app.set_amount(0.0);
    dynamic.set("amount", Value::Float(0.0))?;
    let (disabled, stats) = draw()?;
    assert_eq!(pixel(&disabled, 240, 122), original);
    assert_eq!(stats.custom_effect_passes, 4);
    assert_eq!(stats.custom_effect_pipelines, 3);
    Ok(())
}

#[test]
fn programmable_effect_vertices_clip_and_interpolate_in_both_backends() -> TestResult {
    use effect_vertex_ui::EffectVertexDemo;

    const SOURCE: &str = "examples/puzzle3d/effect_vertex.xr";
    const ROW_BYTES: usize = 440 * 4;
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let dynamic = program.create("EffectVertexDemo")?;
    let app = EffectVertexDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreter = PreviewScene::new(Box::new(dynamic.clone()));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut app = weak
        .upgrade()
        .ok_or("missing programmable effect example")?;
    let mut render = || -> TestResult<(Vec<u8>, u64)> {
        let image = aot.render(&mut renderer)?.to_vec();
        assert_eq!(image.as_slice(), interpreter.render(&mut renderer)?);
        Ok((
            xrack_assets::decode_png(&image)?.rgba,
            renderer.scene_draw_stats().custom_effect_pipelines,
        ))
    };
    let color = |pixels: &[u8], x: usize, y: usize| {
        let start = y * ROW_BYTES + x * 4;
        [pixels[start], pixels[start + 1], pixels[start + 2]]
    };
    let blue = |[r, g, b]: [u8; 3]| b > r.saturating_add(35) && b > g.saturating_add(35);
    let red = |[r, g, b]: [u8; 3]| r > b.saturating_add(35) && r > g.saturating_add(35);

    let (initial, pipelines) = render()?;
    let background = color(&initial, 4, 68);
    assert_eq!(color(&initial, 22, 68), background);
    assert_eq!(color(&initial, 62, 24), background);
    assert!(blue(color(&initial, 62, 68)), "left vertex tint");
    assert!(red(color(&initial, 156, 68)), "right vertex tint");
    assert!(blue(color(&initial, 270, 68)), "named capture vertex tint");
    assert!(
        red(color(&initial, 356, 68)),
        "named capture interpolates the tint"
    );

    app.set_offset(0.28);
    dynamic.set("offset", Value::Float(0.28))?;
    let (moved, reused) = render()?;
    assert_eq!(color(&moved, 62, 68), background);
    assert!(blue(color(&moved, 90, 68)), "shifted vertex position");
    assert!(
        red(color(&moved, 184, 68)),
        "right edge moved with the pass"
    );
    for y in 12..192 {
        let row = y * ROW_BYTES;
        let capture = row + 230 * 4..row + 430 * 4;
        assert_eq!(moved[capture.clone()], initial[capture]);
    }
    assert_eq!(
        pipelines, reused,
        "changing uniforms reuses the effect pipelines"
    );
    Ok(())
}

#[test]
fn capture_viewport_and_scissor_align_color_depth_and_world_positions() -> TestResult {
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
    let mut draw = || -> TestResult<([[u8; 3]; 4], [u64; 5])> {
        let image = aot.render(&mut gpu)?;
        assert!(image == interpreted.render(&mut other_gpu)?);
        let image = xrack_assets::decode_png(image)?;
        let pixels = [220, 72, 270, 192].map(|x| {
            let start = 4 * (144 * 480 + x);
            std::array::from_fn(|channel| image.rgba[start + channel])
        });
        let counts = |renderer: &Renderer| {
            let stats = renderer.scene_draw_stats();
            [
                stats.scene_capture_passes,
                stats.scene_capture_bytes_allocated,
                stats.mesh_vertex_bytes_uploaded,
                stats.color_instances,
                stats.transparency_composites,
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
    app.set_capture_viewport(true);
    dynamic.set("capture-viewport", Value::Bool(true))?;
    let (inset, moved) = draw()?;
    assert!(inset[0][0] > occluded[0][0] + 100);
    assert!(inset[1][0] < 40, "{inset:?}");
    assert_eq!(moved[..3], [first[0] + 1, first[1], first[2]]);

    app.set_capture_scissor(true);
    dynamic.set("capture-scissor", Value::Bool(true))?;
    let (clipped, _) = draw()?;
    assert_eq!(clipped, [occluded[0], inset[1], inset[2], occluded[3]]);

    app.set_weighted(true);
    dynamic.set("weighted", Value::Bool(true))?;
    let (weighted, work) = draw()?;
    assert_eq!(
        [weighted[0], weighted[1], weighted[3]],
        [clipped[0], clipped[1], clipped[3]]
    );
    assert!(weighted[2][0] > occluded[2][0] + 80);
    assert!(work[4] > moved[4]);

    app.set_capture_scissor_width(0.2501);
    dynamic.set("capture-scissor-width", Value::Float(0.2501))?;
    assert_eq!(
        draw()?,
        (weighted, work),
        "the same scissor pixels reuse the capture"
    );

    app.set_capture_scissor_width(0.0);
    dynamic.set("capture-scissor-width", Value::Float(0.0))?;
    let (empty, outside) = draw()?;
    assert_eq!(empty, [occluded[0], inset[1], occluded[2], occluded[3]]);
    assert_eq!(outside, [work[0] + 1, work[1], work[2], work[3], work[4]]);

    app.set_capture_scissor(false);
    dynamic.set("capture-scissor", Value::Bool(false))?;
    app.set_capture_depth_test(true);
    dynamic.set("capture-depth-test", Value::Bool(true))?;
    let (foreign, _) = draw()?;
    assert!(
        foreign[0][0] > occluded[0][0] + 90,
        "depth from the original viewport cannot occlude an inset"
    );

    app.set_map_surface(true);
    dynamic.set("map-surface", Value::Bool(true))?;
    let (matched, _) = draw()?;
    assert!(
        matched[0][2] > matched[0][0] + 90,
        "matching raster projections share depth"
    );

    app.set_capture_renderables("none".into());
    dynamic.set("capture-renderables", Value::String("none".into()))?;
    app.set_probe_position(true);
    dynamic.set("probe-position", Value::Bool(true))?;
    let (position, _) = draw()?;
    let check_position = |actual: [u8; 3]| {
        // Pixel (192,144) maps to approximately (-1.32, -0.014, 1)
        // on the inset orthographic plane before channel encoding.
        assert!(
            actual
                .into_iter()
                .zip([157, 187, 99])
                .all(|(a, b)| a.abs_diff(b) <= 3),
            "{actual:?}"
        );
    };
    check_position(position[3]);
    let image = aot.render_scaled(&mut gpu, 1.37)?;
    assert!(image == interpreted.render_scaled(&mut other_gpu, 1.37)?);
    let image = xrack_assets::decode_png(image)?;
    let [width, height] = image.size.map(|side| side as usize);
    let start = 4 * ((144 * height / 350) * width + 192 * width / 480);
    check_position(std::array::from_fn(|channel| image.rgba[start + channel]));
    Ok(())
}

#[test]
fn named_depth_clear_seeds_comparison_and_preserves_invalid_positions() -> TestResult {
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
    app.set_capture_depth_test(true);
    app.set_capture_depth_compare("greater".into());
    app.set_share_depth(false);
    for field in [
        "offscreen-composition",
        "pipeline-enabled",
        "capture-depth-test",
    ] {
        dynamic.set(field, Value::Bool(true))?;
    }
    dynamic.set("capture-depth-compare", Value::String("greater".into()))?;
    dynamic.set("share-depth", Value::Bool(false))?;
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
    let mut draw = || -> TestResult<([[u8; 3]; 2], [u64; 3])> {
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
            ]
        };
        let stats = counts(&gpu);
        assert_eq!(stats, counts(&other_gpu));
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
    let (far, first) = draw()?;
    assert!(far[0][2] > far[0][0] + 80 && far[1][0] < 40, "{far:?}");
    let mut app = weak.upgrade().ok_or("missing capture composition demo")?;

    app.set_capture_depth_clear(0.0);
    dynamic.set("capture-depth-clear", Value::Float(0.0))?;
    let (visible, near_stats) = draw()?;
    assert!(visible[0][0] > far[0][0] + 100 && visible[1][0] > far[1][0] + 100);
    assert_eq!(near_stats, [first[0] + 1, first[1], first[2]]);

    app.set_capture_depth_clear(1.5);
    dynamic.set("capture-depth-clear", Value::Float(1.5))?;
    assert_eq!(draw()?.0, far);
    app.set_share_depth(true);
    dynamic.set("share-depth", Value::Bool(true))?;
    app.set_seed_depth(true);
    dynamic.set("seed-depth", Value::Bool(true))?;
    let (imported, seed_stats) = draw()?;
    assert_eq!(
        imported, visible,
        "a capture with no renderables can seed depth"
    );
    assert_eq!(
        seed_stats[..2],
        [near_stats[0] + 3, first[1] + 480 * 288 * 4]
    );
    app.set_seed_depth_clear(0.75);
    dynamic.set("seed-depth-clear", Value::Float(0.75))?;
    let (rejected, later) = draw()?;
    assert_eq!(rejected, far);
    assert_eq!(later, [seed_stats[0] + 2, seed_stats[1], seed_stats[2]]);

    app.set_seed_depth_clear(0.0);
    dynamic.set("seed-depth-clear", Value::Float(0.0))?;
    assert_eq!(draw()?.0, visible, "zero is a valid imported clear");

    app.set_use_color(false);
    dynamic.set("use-color", Value::Bool(false))?;
    let (_, seed_only) = draw()?;
    app.set_glass_depth(0.2);
    dynamic.set("glass-depth", Value::Float(0.2))?;
    let (_, moved) = draw()?;
    assert_eq!(
        moved,
        [seed_only[0] + 1, seed_only[1], seed_only[2]],
        "moving the glass reuses the uniform producer"
    );
    app.set_use_color(true);
    dynamic.set("use-color", Value::Bool(true))?;

    app.set_capture_renderables("none".into());
    dynamic.set("capture-renderables", Value::String("none".into()))?;
    app.set_surface_depth_clear(0.24);
    dynamic.set("surface-depth-clear", Value::Float(0.24))?;
    app.set_inspect_clear(true);
    dynamic.set("inspect-clear", Value::Bool(true))?;
    let (decoded, _) = draw()?;
    near(decoded[0], [180, 231, 203]);
    near(decoded[1], [134, 124, 89]);
    app.set_effect_inspect_clear(true);
    dynamic.set("effect-inspect-clear", Value::Bool(true))?;
    let (effect, _) = draw()?;
    near(effect[0], decoded[0]);
    near(effect[1], decoded[1]);
    app.set_surface_depth_clear(5.0 / 11.0);
    dynamic.set("surface-depth-clear", Value::Float(5.0 / 11.0))?;
    let (equal, _) = draw()?;
    near(equal[0], decoded[0]);
    near(equal[1], [180, 124, 89]);

    app.set_surface_depth_clear(0.0);
    dynamic.set("surface-depth-clear", Value::Float(0.0))?;
    let (effect_zero, _) = draw()?;
    near(effect_zero[0], decoded[0]);
    near(effect_zero[1], [0, 124, 89]);
    app.set_effect_inspect_clear(false);
    dynamic.set("effect-inspect-clear", Value::Bool(false))?;
    let (material_zero, _) = draw()?;
    near(material_zero[1], effect_zero[1]);
    Ok(())
}

#[test]
fn capture_subpasses_share_color_depth_and_stencil_in_order() -> TestResult {
    use capture_subpasses_ui::CaptureSubpassesDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const SOURCE: &str = "examples/puzzle3d/capture_subpasses.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic =
        xrack_interpreter::Program::from_module(&preview.module)?.create("CaptureSubpassesDemo")?;
    let native = CaptureSubpassesDemo::new();
    let weak = native.as_weak();
    let mut native_scene = PreviewScene::new(Box::new(native));
    let mut dynamic_scene = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut app = weak.upgrade().ok_or("missing subpass demo")?;

    let mut frame = || -> TestResult<_> {
        let image = native_scene.render(&mut gpu)?;
        assert_eq!(image, dynamic_scene.render(&mut other)?);
        let image = xrack_assets::decode_png(image)?;
        let pixel = |x: usize| -> TestResult<[u8; 4]> {
            let start = (60 * image.size[0] as usize + x) * 4;
            Ok(image.rgba[start..start + 4].try_into()?)
        };
        let aot = gpu.scene_draw_stats();
        let other = other.scene_draw_stats();
        assert_eq!(aot.scene_capture_subpasses, other.scene_capture_subpasses);
        assert_eq!(aot.scene_capture_passes, other.scene_capture_passes);
        assert_eq!(aot.scene_capture_mrt_passes, other.scene_capture_mrt_passes);
        assert_eq!(aot.scene_capture_stencil_copies, 0);
        assert_eq!(other.scene_capture_stencil_copies, 0);
        Ok((
            [pixel(50)?, pixel(82)?, pixel(112)?],
            aot,
            image.rgba[..160 * 120 * 4].to_vec(),
        ))
    };
    let (initial, stats, _) = frame()?;
    assert_eq!(stats.scene_capture_passes, 1);
    assert_eq!(stats.scene_capture_subpasses, 2);
    assert!(initial[0][0] > initial[0][2]);
    assert_eq!(
        initial[1], initial[0],
        "far stage must respect existing depth"
    );
    assert_ne!(initial[2], initial[1], "background outside the stencil");
    let (stable, reused, _) = frame()?;
    assert_eq!(stable, initial);
    assert_eq!(
        reused.scene_capture_subpasses,
        stats.scene_capture_subpasses
    );
    assert_eq!(reused.scene_capture_passes, stats.scene_capture_passes);

    app.set_ignore_depth(true);
    dynamic.set("ignore-depth", Value::Bool(true))?;
    let (ordered, changed, _) = frame()?;
    assert_eq!(ordered[0], initial[0]);
    assert!(
        ordered[1][2] > ordered[1][0],
        "far draw should paint the overlapping region: {ordered:?}"
    );
    assert_eq!(
        ordered[2], initial[2],
        "far draw must respect the earlier stencil"
    );
    assert_eq!(
        changed.scene_capture_bytes_allocated,
        stats.scene_capture_bytes_allocated
    );
    assert_eq!(
        changed.mesh_vertex_bytes_uploaded,
        stats.mesh_vertex_bytes_uploaded
    );

    app.set_reverse_order(true);
    dynamic.set("reverse-order", Value::Bool(true))?;
    let (reversed, reversed_stats, _) = frame()?;
    assert_eq!(
        reversed, initial,
        "draw stages execute in list order against a fresh mask"
    );
    app.set_inspect_depth(true);
    dynamic.set("inspect-depth", Value::Bool(true))?;
    let (sampled_depth, captured_depth, _) = frame()?;
    assert_eq!(sampled_depth[0], initial[0]);
    assert_eq!(
        sampled_depth[1], initial[1],
        "the downstream view must load the shared depth"
    );
    assert!(sampled_depth[2][1] > sampled_depth[2][0] && sampled_depth[2][1] > sampled_depth[2][2]);
    assert!(captured_depth.scene_capture_passes > reversed_stats.scene_capture_passes);
    app.set_reverse_order(false);
    dynamic.set("reverse-order", Value::Bool(false))?;
    let (overlay, split, split_pixels) = frame()?;
    assert_eq!(
        split.scene_capture_passes - captured_depth.scene_capture_passes,
        2
    );
    assert_eq!(
        overlay[1], ordered[1],
        "the color-only overlay remains visible"
    );

    app.set_combine(true);
    dynamic.set("combine", Value::Bool(true))?;
    let (_, merged, merged_pixels) = frame()?;
    assert_eq!(merged_pixels, split_pixels);
    assert_eq!(
        merged.scene_capture_mrt_passes - split.scene_capture_mrt_passes,
        1
    );
    assert_eq!(merged.scene_capture_passes - split.scene_capture_passes, 1);
    assert_eq!(
        merged.scene_capture_subpasses - split.scene_capture_subpasses,
        2
    );
    assert_eq!(
        merged.mesh_vertex_bytes_uploaded,
        split.mesh_vertex_bytes_uploaded
    );
    assert_eq!(frame()?.1.scene_capture_passes, merged.scene_capture_passes);

    app.set_write_overlay_stencil(true);
    dynamic.set("write-overlay-stencil", Value::Bool(true))?;
    let (_, separate, separate_pixels) = frame()?;
    assert_eq!(separate_pixels, split_pixels);
    assert_eq!(
        separate.scene_capture_mrt_passes,
        merged.scene_capture_mrt_passes
    );
    assert_eq!(
        separate.scene_capture_passes - merged.scene_capture_passes,
        2
    );

    app.set_write_overlay_stencil(false);
    dynamic.set("write-overlay-stencil", Value::Bool(false))?;
    app.set_transparent_overlay(true);
    dynamic.set("transparent-overlay", Value::Bool(true))?;
    app.set_combine(false);
    dynamic.set("combine", Value::Bool(false))?;
    let (transparent, split, split_pixels) = frame()?;
    assert_ne!(transparent[1], overlay[1]);
    assert_ne!(transparent[1], initial[1]);
    app.set_combine(true);
    dynamic.set("combine", Value::Bool(true))?;
    let (_, merged, merged_pixels) = frame()?;
    assert_eq!(merged_pixels, split_pixels);
    assert_eq!(
        merged.scene_capture_mrt_passes - split.scene_capture_mrt_passes,
        1
    );

    Ok(())
}

#[test]
fn capture_model_selection_reuses_geometry_for_stencil_outlines() -> TestResult {
    use capture_model_outline_ui::CaptureModelOutlineDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const SOURCE: &str = "examples/puzzle3d/capture_model_outline.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic = xrack_interpreter::Program::from_module(&preview.module)?
        .create("CaptureModelOutlineDemo")?;
    let app = CaptureModelOutlineDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut app = weak.upgrade().ok_or("missing stencil outline demo")?;
    let mut frame = || -> TestResult<_> {
        let png = aot.render(&mut gpu)?;
        assert_eq!(png, interpreted.render(&mut other)?);
        let image = xrack_assets::decode_png(png)?;
        let mut outlined = [0, 0];
        let mut details = [0, 0];
        for (y, row) in image.rgba.chunks_exact(180 * 4).take(100).enumerate() {
            for (x, pixel) in row.chunks_exact(4).enumerate() {
                if pixel[1] > 180 && pixel[0] < 95 && pixel[2] > 80 && pixel[2] < 180 {
                    let side = usize::from(x >= 90);
                    outlined[side] += 1;
                    details[side] += usize::from(y < 24);
                }
            }
        }
        let sample = |x: usize, y: usize| {
            let start = (y * 180 + x) * 4;
            <[u8; 4]>::try_from(&image.rgba[start..start + 4])
        };
        let stats = gpu.scene_draw_stats();
        assert_eq!(
            stats.scene_capture_subpasses,
            other.scene_draw_stats().scene_capture_subpasses
        );
        Ok((
            outlined,
            [
                sample(10, 50)?,
                sample(56, 50)?,
                sample(124, 50)?,
                sample(80, 21)?,
                sample(100, 21)?,
            ],
            stats,
            details,
        ))
    };
    let (left, colors, first, details) = frame()?;
    assert!(left[0] > 80 && left[1] == 0, "{left:?}");
    assert!(details[0] > 0 && details[1] == 0, "{details:?}");
    assert_ne!(colors[0], colors[1]);
    assert_ne!(colors[1], colors[2]);
    assert_eq!(first.scene_capture_passes, 1);
    assert_eq!(first.scene_capture_subpasses, 2);
    assert_eq!(frame()?.2.scene_capture_passes, first.scene_capture_passes);

    app.set_selected("right-group".into());
    dynamic.set("selected", Value::String("right-group".into()))?;
    let (right, updated, switched, details) = frame()?;
    assert!(right[1] > 80 && right[0] == 0, "{right:?}");
    assert!(details[1] > 0 && details[0] == 0, "{details:?}");
    assert_eq!(updated, colors, "the stencil keeps original model colors");
    assert_eq!(
        switched.mesh_vertex_bytes_uploaded,
        first.mesh_vertex_bytes_uploaded
    );
    assert_eq!(
        switched.scene_capture_bytes_allocated,
        first.scene_capture_bytes_allocated
    );

    app.set_hide_detail(true);
    dynamic.set("hide-detail", Value::Bool(true))?;
    let (outlined, unchanged, _, details) = frame()?;
    assert!(outlined[1] > 80);
    assert_eq!(
        details,
        [0, 0],
        "exclude removes a nested branch from the outline"
    );
    assert_eq!(unchanged, colors);

    app.set_recursive_selection(false);
    dynamic.set("recursive-selection", Value::Bool(false))?;
    assert_eq!(frame()?.0, [0, 0], "the group itself has no mesh");
    app.set_selected("right".into());
    dynamic.set("selected", Value::String("right".into()))?;
    assert_eq!(
        frame()?.0,
        outlined,
        "a direct match selects only that model"
    );
    app.set_selected("right-group".into());
    dynamic.set("selected", Value::String("right-group".into()))?;
    app.set_recursive_selection(true);
    dynamic.set("recursive-selection", Value::Bool(true))?;

    app.set_outline_scale(1.0);
    dynamic.set("outline-scale", Value::Float(1.0))?;
    assert_eq!(frame()?.0, [0, 0], "equal-size shell is entirely masked");
    app.set_selected("missing".into());
    dynamic.set("selected", Value::String("missing".into()))?;
    app.set_outline_scale(1.35);
    dynamic.set("outline-scale", Value::Float(1.35))?;
    assert_eq!(frame()?.0, [0, 0], "missing names select no shell");

    app.set_hide_right(true);
    dynamic.set("hide-right", Value::Bool(true))?;
    let (_, filtered, _, _) = frame()?;
    assert_ne!(colors[0], colors[4]);
    assert_eq!(
        filtered,
        [colors[0], colors[1], colors[0], colors[3], colors[0]]
    );
    Ok(())
}

#[test]
fn native_gpu_visibility_preserves_order_motion_and_empty_frames_in_both_backends() -> TestResult {
    exercise_native_gpu_visibility(false, false)
}
