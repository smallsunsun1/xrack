use crate::*;

#[test]
fn a_failed_frame_preserves_only_completed_viewport_content() -> TestResult {
    use viewport_cache_ui::ViewportCacheDemo;
    use xrack_layout::Interaction;
    use xrack_runtime::Length;

    let source =
        xrack_renderer_wgpu::register_gpu("viewport-cache-abort", |_| Err("frame failure".into()))?;
    let mut broken = Node::new("CustomRender", Some("abort"));
    broken.write_input("renderer", "viewport-cache-abort");
    broken.write_input("width", Length(24.0));
    broken.write_input("height", Length(24.0));
    broken.write_input("z", 200.0);
    let mut app = ViewportCacheDemo::new();
    app.set_reference(false);
    let scene = app.render();
    let mut failing = scene.clone();
    failing.push_child(broken);
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let mut gpu = renderer()?;
    let input = Interaction::default();
    let error = gpu
        .snapshot(&failing, 552, 310, 1.0, &input)
        .err()
        .ok_or("expected failed frame")?;
    assert!(error.contains("frame failure"));
    assert_eq!(gpu.scene_draw_stats().viewport_renders, 1);
    drop(source);
    let recovery = gpu.snapshot(&scene, 552, 310, 1.0, &input)?;
    assert_eq!(gpu.scene_draw_stats().viewport_renders, 2);
    assert_eq!(gpu.scene_draw_stats().viewport_cache_hits, 0);
    let reused = gpu.snapshot(&scene, 552, 310, 1.0, &input)?;
    assert_eq!(gpu.scene_draw_stats().viewport_renders, 2);
    assert_eq!(gpu.scene_draw_stats().viewport_cache_hits, 1);
    let fresh = renderer()?.snapshot(&scene, 552, 310, 1.0, &input)?;
    assert!(fresh.rgba == recovery.rgba && fresh.rgba == reused.rgba);
    Ok(())
}

#[test]
fn inline_viewports_preserve_pixels_and_paint_order_in_both_backends() -> TestResult {
    use inline_view_ui::InlineViewDemo;

    const NAME: &str = "examples/puzzle3d/inline_view.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let dynamic =
        xrack_interpreter::Program::from_module(&preview.module)?.create("InlineViewDemo")?;
    let app = InlineViewDemo::new();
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
    let mut sync_gpu = renderer()?;
    let mut app = weak.upgrade().ok_or("missing inline viewport demo")?;
    for (msaa, transparent, dimmed, second, prepass, scale) in [
        (false, false, false, false, false, 1.0),
        (false, false, false, false, true, 1.0),
        (false, false, false, true, true, 2.0),
        (true, false, false, false, true, 1.0),
        (false, true, false, false, true, 1.0),
        (false, false, true, false, false, 1.0),
    ] {
        app.set_msaa(msaa);
        app.set_transparent(transparent);
        app.set_dimmed(dimmed);
        app.set_second(second);
        app.set_prepass(prepass);
        for (property, value) in [
            ("msaa", msaa),
            ("transparent", transparent),
            ("dimmed", dimmed),
            ("second", second),
            ("prepass", prepass),
        ] {
            dynamic.set(property, value.into())?;
        }
        let count = 1 + u64::from(second);
        let can_inline = !msaa && !transparent && !dimmed;
        let mut frames = Vec::new();
        for inline in [false, true] {
            app.set_inline(inline);
            dynamic.set("inline", inline.into())?;
            let before = [aot_gpu.scene_draw_stats(), sync_gpu.scene_draw_stats()];
            let pixels = aot.render_scaled(&mut aot_gpu, scale)?;
            assert_eq!(pixels, interpreted.render_scaled(&mut sync_gpu, scale)?);
            frames.push(xrack_assets::decode_png(pixels)?.rgba);
            let direct = u64::from(inline && can_inline) * count;
            for (before, after) in before
                .into_iter()
                .zip([aot_gpu.scene_draw_stats(), sync_gpu.scene_draw_stats()])
            {
                assert_eq!(
                    after.viewport_inline_renders - before.viewport_inline_renders,
                    direct
                );
                assert_eq!(
                    after.viewport_texture_composites - before.viewport_texture_composites,
                    count - direct
                );
                assert_eq!(
                    after.material_depth_prepass_draws - before.material_depth_prepass_draws,
                    u64::from(prepass) * count * 2
                );
            }
        }
        let main_bytes = (408.0 * scale) as usize * (221.0 * scale) as usize * 4;
        let error = frames[0][..main_bytes]
            .iter()
            .zip(&frames[1][..main_bytes])
            .map(|(offscreen, inline)| offscreen.abs_diff(*inline))
            .max()
            .unwrap_or(0);
        assert!(
            error <= 1,
            "pixel delta={error}, second={second}, scale={scale}"
        );
    }
    Ok(())
}

#[test]
fn viewport_statistics_report_two_views_and_distinguish_retained_work() -> TestResult {
    use inline_view_ui::InlineViewDemo;
    use xrack_runtime::{ViewportCommandStats, ViewportPassKind, ViewportRenderWork};

    const NAME: &str = "examples/puzzle3d/inline_view.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let dynamic =
        xrack_interpreter::Program::from_module(&preview.module)?.create("InlineViewDemo")?;
    let mut app = InlineViewDemo::new();
    app.set_second(true);
    dynamic.set("second", Value::Bool(true))?;
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(xrack_renderer_wgpu::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let (mut aot_gpu, mut preview_gpu) = (
        Renderer::with_device(device.clone())?,
        Renderer::with_device(device)?,
    );
    assert!(aot_gpu.viewport_statistics().is_none());
    aot_gpu.set_viewport_statistics_enabled(true);
    preview_gpu.set_viewport_statistics_enabled(true);

    let module = |renderer: &Renderer| -> TestResult<_> {
        let report = renderer
            .viewport_statistics()
            .ok_or("missing viewport statistics")?;
        assert!(!report.truncated);
        assert_eq!(report.views.len(), 2);
        Ok(report
            .views
            .iter()
            .map(|view| {
                assert!(!view.command_passes_truncated);
                let sum = |read: fn(&ViewportCommandStats) -> u64| {
                    view.command_passes
                        .iter()
                        .map(|pass| read(&pass.commands))
                        .sum::<u64>()
                };
                assert_eq!(sum(|c| c.draw_calls), view.commands.draw_calls);
                assert_eq!(
                    sum(|c| c.draw_vertex_references),
                    view.commands.draw_vertex_references
                );
                assert_eq!(sum(|c| c.render_passes), view.commands.render_passes);
                assert_eq!(sum(|c| c.compute_passes), view.commands.compute_passes);
                assert_eq!(
                    sum(|c| c.compute_dispatches),
                    view.commands.compute_dispatches
                );
                if view.work == ViewportRenderWork::Retained {
                    assert!(view.command_passes.is_empty());
                    assert!(view.assets.meshes.is_empty());
                    assert!(view.assets.textures.is_empty());
                } else {
                    assert!(view.command_passes.iter().any(|pass| {
                        pass.name == "XRack 3D viewport" && pass.kind == ViewportPassKind::Render
                    }));
                }
                assert!(!view.assets.truncated);
                assert!(
                    view.assets.textures.is_empty(),
                    "placeholder textures are omitted"
                );
                (
                    view.id.clone(),
                    view.path.clone(),
                    view.work,
                    view.output_size,
                    view.raster_size,
                    view.samples,
                    view.mesh_draws,
                    view.mesh_vertices,
                    view.commands,
                    view.command_passes.clone(),
                    view.assets.clone(),
                )
            })
            .collect::<Vec<_>>())
    };
    assert_eq!(
        aot.render(&mut aot_gpu)?,
        interpreted.render(&mut preview_gpu)?
    );
    let inline = module(&aot_gpu)?;
    assert_eq!(inline, module(&preview_gpu)?);
    for (view, id, size) in [
        (&inline[0], "main-view", [296, 184]),
        (&inline[1], "mini-view", [108, 82]),
    ] {
        assert_eq!(view.0.as_deref(), Some(id));
        assert_eq!(view.2, ViewportRenderWork::Inline);
        assert_eq!(view.3, size);
        assert_eq!(view.4, Some(size));
        assert_eq!(view.5, Some(1));
        assert_eq!(view.6, 2);
        assert!(view.7 > 0);
        assert!(view.8.complete);
        assert_eq!(view.10.meshes.len(), 2);
        assert_eq!(
            view.10
                .meshes
                .iter()
                .map(|mesh| mesh.label)
                .collect::<Vec<_>>(),
            ["Box", "Sphere"]
        );
        assert!(view.10.meshes.iter().all(|mesh| mesh.vertex_bytes > 0));
        assert_eq!(
            view.10.meshes.iter().map(|mesh| mesh.draws).sum::<u64>(),
            view.8.draw_calls
        );
        if id == "mini-view" {
            assert_eq!(view.8.render_passes, 1);
            assert_eq!(view.8.draw_calls, view.6);
            assert_eq!(view.8.draw_vertex_references, view.7);
        } else {
            assert!(view.8.render_passes > 1, "shadow passes must be counted");
            assert!(view.8.draw_calls > view.6);
            assert!(view.8.draw_vertex_references > view.7);
        }
    }
    assert_ne!(inline[0].1, inline[1].1);

    let gpu_supported = aot_gpu
        .device
        .features()
        .contains(wgpu::Features::TIMESTAMP_QUERY);
    for renderer in [&aot_gpu, &preview_gpu] {
        let statistics = renderer
            .viewport_statistics()
            .ok_or("missing viewport statistics")?;
        assert_eq!(statistics.gpu_timing_supported, gpu_supported);
        if gpu_supported {
            let gpu = statistics
                .gpu
                .as_ref()
                .ok_or("missing completed GPU timings")?;
            assert_eq!(gpu.frame, statistics.frame);
            assert!(!gpu.truncated);
            assert_eq!(gpu.views.len(), 2);
            for (viewport, expected) in gpu.views.iter().zip(&inline) {
                assert_eq!(viewport.id, expected.0);
                assert_eq!(viewport.path, expected.1);
                assert!(viewport.gpu_nanos > 0);
                assert!(
                    viewport
                        .passes
                        .iter()
                        .any(|pass| pass.name == "XRack 3D viewport")
                );
                assert_eq!(
                    viewport.gpu_nanos,
                    viewport
                        .passes
                        .iter()
                        .map(|pass| pass.gpu_nanos)
                        .sum::<u64>()
                );
            }
        } else {
            assert!(statistics.gpu.is_none());
        }
    }

    let mut state = weak.upgrade().ok_or("missing inline demo")?;
    state.set_inline(false);
    state.set_cached(true);
    dynamic.set("inline", Value::Bool(false))?;
    dynamic.set("cached", Value::Bool(true))?;
    for work in [ViewportRenderWork::Offscreen, ViewportRenderWork::Retained] {
        assert_eq!(
            aot.render(&mut aot_gpu)?,
            interpreted.render(&mut preview_gpu)?
        );
        let views = module(&aot_gpu)?;
        assert_eq!(views, module(&preview_gpu)?);
        let primary = &views[0];
        assert_eq!(primary.2, work);
        let rendered = work == ViewportRenderWork::Offscreen;
        assert_eq!(primary.6, if rendered { 2 } else { 0 });
        assert_eq!(primary.8.draw_calls > 0, rendered);
        assert_eq!(primary.8.render_passes > 0, rendered);
        assert_eq!(primary.4, rendered.then_some([296, 184]));
        assert_eq!(primary.5, rendered.then_some(1));
        assert_eq!(views[1].2, ViewportRenderWork::Offscreen);
        assert_eq!(views[1].6, 2);
        if gpu_supported && work == ViewportRenderWork::Retained {
            let statistics = aot_gpu
                .viewport_statistics()
                .ok_or("missing retained statistics")?;
            let gpu = statistics
                .gpu
                .as_ref()
                .ok_or("missing retained GPU frame")?;
            assert_eq!(gpu.frame, statistics.frame);
            assert_eq!(gpu.views.len(), 1);
            assert_eq!(gpu.views[0].id.as_deref(), Some("mini-view"));
        }
    }
    aot_gpu.set_viewport_statistics_enabled(false);
    aot.render(&mut aot_gpu)?;
    assert!(aot_gpu.viewport_statistics().is_none());
    assert!(!aot_gpu.viewport_gpu_timing_pending());
    Ok(())
}

#[test]
fn scene_node_coordinate_mapping_matches_backends_and_layout() -> TestResult {
    use node_mapping_ui::NodeMappingDemo;
    use xrack_runtime::{Point3D, Vector3D};

    const NAME: &str = "examples/puzzle3d/node_mapping.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("NodeMappingDemo")?;
    let generated = NodeMappingDemo::new();
    let weak = generated.as_weak();
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;

    fn close(actual: [f64; 3], expected: [f64; 3]) {
        assert!(
            actual
                .into_iter()
                .zip(expected)
                .all(|(a, b)| (a - b).abs() < 2e-6),
            "{actual:?} vs {expected:?}"
        );
    }

    let mut render = |yaw: f64, stretch: f64, visible: bool, target: &str| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing node mapping instance")?;
        app.set_yaw(yaw);
        app.set_stretch(stretch);
        app.set_show_rig(visible);
        app.set_destination(target.into());
        for (name, value) in [
            ("yaw", Value::Float(yaw)),
            ("stretch", Value::Float(stretch)),
            ("show-rig", Value::Bool(visible)),
            ("destination", Value::String(target.into())),
        ] {
            dynamic.set(name, value)?;
        }
        for (name, point) in [
            ("socket-world", app.get_socket_world()),
            ("socket-relative", app.get_socket_relative()),
            ("round-trip", app.get_round_trip()),
        ] {
            assert_eq!(dynamic.get(name)?, Value::Point3D(point));
        }
        for (name, direction) in [
            ("aim-world", app.get_aim_world()),
            ("aim-relative", app.get_aim_relative()),
            ("aim-round-trip", app.get_aim_round_trip()),
            ("socket-scale", app.get_socket_scale()),
            ("displacement-world", app.get_displacement_world()),
            ("displacement-relative", app.get_displacement_relative()),
            ("displacement-round-trip", app.get_displacement_round_trip()),
        ] {
            assert_eq!(dynamic.get(name)?, Value::Vector3D(direction));
        }
        let point = app.get_socket_world();
        let length = (0.8 - 0.25) * stretch;
        let (sin, cos) = yaw.to_radians().sin_cos();
        close(
            [point.x, point.y, point.z],
            [0.65 + length * cos, 0.1125, -length * sin],
        );
        let (child_sin, child_cos) = 30.0_f64.to_radians().sin_cos();
        let world = app.get_displacement_world();
        let dx = 1.65 * child_sin * stretch;
        let dz = 1.65 * child_cos * 0.65;
        close(
            [world.x, world.y, world.z],
            [dx * cos + dz * sin, 0.0, -dx * sin + dz * cos],
        );
        let scale = app.get_socket_scale();
        close(
            [scale.x, scale.y, scale.z],
            [
                (stretch * child_cos).hypot(0.65 * child_sin),
                0.45,
                (stretch * child_sin).hypot(0.65 * child_cos),
            ],
        );
        let heading = app.get_aim_world();
        let (sin, cos) = (yaw + 30.0).to_radians().sin_cos();
        close(
            [heading.x, heading.y, heading.z],
            [1.65 * sin, 0.0, 1.65 * cos],
        );
        let orientation = app.get_socket_orientation();
        assert_eq!(
            dynamic.get("socket-orientation")?,
            Value::Quaternion3D(orientation)
        );
        let rotated = orientation.rotate(Vector3D::new(0.0, 0.0, 1.65));
        close(
            [rotated.x, rotated.y, rotated.z],
            [heading.x, heading.y, heading.z],
        );
        if target == "absent" {
            assert_eq!(app.get_socket_relative(), Point3D::new(-99.0, -99.0, -99.0));
            assert_eq!(app.get_aim_relative(), Vector3D::new(-99.0, -99.0, -99.0));
            assert_eq!(
                app.get_displacement_relative(),
                Vector3D::new(-99.0, -99.0, -99.0)
            );
        } else {
            let round_trip = app.get_round_trip();
            close([round_trip.x, round_trip.y, round_trip.z], [0.0; 3]);
            let aim = app.get_aim_round_trip();
            close([aim.x, aim.y, aim.z], [0.0, 0.0, 1.65]);
            let displacement = app.get_displacement_round_trip();
            close(
                [displacement.x, displacement.y, displacement.z],
                [0.0, 0.0, 1.65],
            );
        }
        let png = aot.render(&mut gpu)?.to_vec();
        assert_eq!(png.as_slice(), interpreted.render(&mut gpu)?);
        Ok(png)
    };
    let initial = render(0.0, 1.5, true, "dock")?;
    let rotated = render(62.0, 1.5, true, "dock")?;
    assert!(initial != rotated);
    let scaled = render(62.0, 2.5, true, "")?;
    assert!(rotated != scaled);
    let hidden = render(62.0, 2.5, false, "")?;
    assert!(scaled != hidden);
    let _ = render(62.0, 2.5, false, "absent")?;
    let _ = render(30.0, -1.5, true, "dock")?;
    Ok(())
}
