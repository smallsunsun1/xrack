use crate::*;

#[test]
fn depth_of_field_reuses_camera_depth_and_switches_the_sharp_plane() -> TestResult {
    const NAME: &str = "examples/puzzle3d/focus.xr";
    const VIEW_BYTES: usize = 480 * 248 * 4;
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, inputs) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    assert!(inputs.iter().any(|path| path.ends_with("focus-grid.png")));
    let interpreted = program.create("FocusDemo")?;
    let generated = focus_ui::FocusDemo::new();
    let weak = generated.as_weak();
    let mut dynamic_view = PreviewScene::new(Box::new(interpreted.clone()));
    let mut aot_view = PreviewScene::new(Box::new(generated));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;

    #[derive(Clone, Copy)]
    struct View {
        enabled: bool,
        orthographic: bool,
        glass: bool,
        hdr: bool,
        focus: f64,
        radius: f64,
        aa_scale: f64,
    }
    let base = View {
        enabled: false,
        orthographic: true,
        glass: false,
        hdr: false,
        focus: 12.0,
        radius: 24.0,
        aa_scale: 1.0,
    };
    let mut render = |view: View| -> TestResult<_> {
        let mut aot = weak.upgrade().ok_or("missing generated focus demo")?;
        aot.set_enabled(view.enabled);
        aot.set_orthographic(view.orthographic);
        aot.set_glass(view.glass);
        aot.set_hdr(view.hdr);
        aot.set_focus(view.focus);
        aot.set_radius(xrack_runtime::Length(view.radius));
        aot.set_aa_scale(view.aa_scale);
        for (name, value) in [
            ("enabled", Value::Bool(view.enabled)),
            ("orthographic", Value::Bool(view.orthographic)),
            ("glass", Value::Bool(view.glass)),
            ("hdr", Value::Bool(view.hdr)),
            ("focus", Value::Float(view.focus)),
            ("radius", Value::Length(xrack_runtime::Length(view.radius))),
            ("aa-scale", Value::Float(view.aa_scale)),
        ] {
            interpreted.set(name, value)?;
        }
        let before = renderer.scene_draw_stats();
        let png = aot_view.render(&mut renderer)?.to_vec();
        let after = renderer.scene_draw_stats();
        assert!(
            png.as_slice() == dynamic_view.render(&mut renderer)?,
            "depth of field image parity"
        );
        let picked = if view.glass { "glass" } else { "middle" };
        assert_eq!(aot.get_picked(), picked);
        assert_eq!(interpreted.get("picked")?, Value::String(picked.into()));
        assert_eq!(
            after.hdr_resolves - before.hdr_resolves,
            u64::from(view.hdr)
        );
        assert_eq!(
            after.transparency_composites - before.transparency_composites,
            u64::from(view.glass)
        );
        let scale = view.aa_scale.clamp(1.0, 2.0);
        let supersampled = scale > 1.0;
        assert_eq!(
            after.multisample_resolves - before.multisample_resolves,
            u64::from(view.glass && !supersampled)
        );
        assert_eq!(
            after.supersample_resolves - before.supersample_resolves,
            u64::from(supersampled)
        );
        let source_pixels = if supersampled {
            (480.0 * scale) as u64 * (248.0 * scale) as u64
        } else {
            0
        };
        assert_eq!(
            after.supersample_pixels - before.supersample_pixels,
            source_pixels
        );
        assert_eq!(
            after.occlusion_depth_draws - before.occlusion_depth_draws,
            0
        );
        let raster = xrack_assets::decode_png(&png)?;
        assert_eq!(raster.size, [480, 300]);
        Ok((
            raster,
            [
                after.depth_of_field_passes - before.depth_of_field_passes,
                after.depth_of_field_pixels - before.depth_of_field_pixels,
                after.color_draws - before.color_draws,
            ],
        ))
    };
    let pixel = |image: &xrack_assets::Raster, x: usize, y: usize| image.rgba[4 * (480 * y + x)];
    let contrast = |image: &xrack_assets::Raster, center: usize| -> u64 {
        (90..138)
            .flat_map(|y| (center - 28..center + 28).map(move |x| (x, y)))
            .map(|(x, y)| u64::from(pixel(image, x, y).abs_diff(pixel(image, x + 1, y))))
            .sum()
    };

    let (plain, ordinary) = render(base)?;
    assert_eq!(&ordinary[..2], &[0, 0]);
    // Only the checkerboard interior is sampled here. MSAA leaves the shader
    // samples there untouched, while a larger scene raster filters the pattern.
    for aa_scale in [1.5, 2.0] {
        let (smoothed, work) = render(View { aa_scale, ..base })?;
        assert_eq!(work, ordinary, "SSAA preserves mesh draw count");
        let changes = (90..138)
            .flat_map(|y| (210..270).map(move |x| (x, y)))
            .filter(|&(x, y)| pixel(&plain, x, y) != pixel(&smoothed, x, y))
            .count();
        assert!(
            changes > 200,
            "{aa_scale}× filtered {changes} interior pixels"
        );
        assert!(contrast(&smoothed, 240) < contrast(&plain, 240));
        eprintln!("{aa_scale}× SSAA filtered {changes} checkerboard interior pixels");
    }
    let (disabled, work) = render(View {
        aa_scale: 0.5,
        ..base
    })?;
    assert_eq!(work, ordinary);
    assert!(disabled.rgba == plain.rgba);

    let enabled = View {
        enabled: true,
        ..base
    };
    let (middle, focused) = render(enabled)?;
    assert_eq!(
        focused,
        [3, 59_520, ordinary[2]],
        "the effect filters half-resolution images without another mesh pass"
    );
    for (x, y) in (90..138).flat_map(|y| (210..270).map(move |x| (x, y))) {
        assert_eq!(pixel(&plain, x, y), pixel(&middle, x, y), "in-focus center");
    }
    let near_sharp = contrast(&plain, 122);
    let far_sharp = contrast(&plain, 358);
    let near_blur = contrast(&middle, 122);
    let far_blur = contrast(&middle, 358);
    assert!(
        near_blur * 2 < near_sharp && far_blur * 2 < far_sharp,
        "{near_blur}/{near_sharp}, {far_blur}/{far_sharp}"
    );
    assert!(
        pixel(&middle, 80, 110) > pixel(&plain, 80, 110),
        "defocused foreground spreads before the card edge"
    );

    let (near, _) = render(View {
        focus: 8.0,
        ..enabled
    })?;
    assert_eq!(contrast(&near, 122), near_sharp);
    assert!(contrast(&near, 240) * 2 < contrast(&plain, 240));
    let (far, _) = render(View {
        focus: 17.0,
        ..enabled
    })?;
    assert_eq!(contrast(&far, 358), far_sharp);
    let (zero, skipped) = render(View {
        radius: 0.0,
        ..enabled
    })?;
    assert_eq!(skipped, ordinary);
    assert!(zero.rgba[..VIEW_BYTES] == plain.rgba[..VIEW_BYTES]);

    let combined = View {
        orthographic: false,
        hdr: true,
        glass: true,
        ..base
    };
    let (clear, regular) = render(combined)?;
    let (processed, work) = render(View {
        enabled: true,
        ..combined
    })?;
    assert_eq!(work, [3, focused[1], regular[2]]);
    assert!(processed.rgba[..VIEW_BYTES] != clear.rgba[..VIEW_BYTES]);
    let (combined_ssaa, ssaa_work) = render(View {
        enabled: true,
        aa_scale: 1.5,
        ..combined
    })?;
    assert_eq!(ssaa_work, [3, 133_920, regular[2]]);
    assert!(combined_ssaa.rgba[..VIEW_BYTES] != processed.rgba[..VIEW_BYTES]);
    eprintln!(
        "Focus contrast near {near_sharp} → {near_blur}, far {far_sharp} → {far_blur}; {} half-resolution filter pixels",
        focused[1]
    );
    Ok(())
}

#[test]
fn automatic_view_camera_follows_visible_authored_and_imported_cameras_in_both_backends()
-> TestResult {
    use texture_size_ui::AutoCameraDemo;

    const NAME: &str = "examples/puzzle3d/texture_size.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("AutoCameraDemo")?;
    let app = AutoCameraDemo::new();
    assert!(!app.get_projected().valid);
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(xrack_renderer_wgpu::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device.clone())?;
    let mut app = weak.upgrade().ok_or("missing automatic camera demo")?;
    let selection = |app: &AutoCameraDemo, ready, name: &str, row, node| -> TestResult {
        let actual = (
            app.get_camera_ready(),
            app.get_selected_camera(),
            app.get_selected_row(),
            app.get_selected_node(),
        );
        assert_eq!(actual, (ready, name.to_owned(), row, node));
        for (property, value) in [
            ("camera-ready", Value::Bool(ready)),
            ("selected-camera", Value::String(name.into())),
            ("selected-row", Value::Int(row)),
            ("selected-node", Value::Int(node)),
        ] {
            assert_eq!(dynamic.get(property)?, value, "{property}");
        }
        Ok(())
    };
    selection(&app, false, "", -1, -1)?;

    let mut frame = |app: &AutoCameraDemo| -> TestResult<_> {
        let png = aot.render(&mut gpu)?.to_vec();
        assert_eq!(png, interpreted.render(&mut preview_gpu)?);
        let projected = app.get_projected();
        let hit = app.get_center_hit();
        assert_eq!(
            dynamic.get("projected")?,
            Value::ProjectedPoint3D(projected)
        );
        assert_eq!(dynamic.get("center-hit")?, Value::Hit3D(hit.clone()));
        Ok((png, projected, hit))
    };
    let (initial, p, hit) = frame(&app)?;
    assert!(p.valid && hit.valid);
    assert_eq!(
        hit.object_id, "blue",
        "source order, including the camera layer"
    );
    selection(&app, true, "z-primary", 5, -1)?;
    assert_eq!(frame(&app)?.0, initial);

    app.set_primary_visible(false);
    dynamic.set("primary-visible", Value::Bool(false))?;
    let (_, secondary, hit) = frame(&app)?;
    assert!(secondary.valid);
    assert_eq!(hit.object_id, "amber");
    selection(&app, true, "a-secondary", 6, -1)?;

    app.set_shared_visible(true);
    dynamic.set("shared-visible", Value::Bool(true))?;
    let (_, shared, hit) = frame(&app)?;
    assert!(shared.valid);
    assert_ne!(
        shared.point, secondary.point,
        "the unnamed shared camera has a tighter frame"
    );
    assert_eq!(hit.object_id, "amber");
    selection(&app, true, "", 1, -1)?;

    app.set_camera_name("z-primary".into());
    dynamic.set("camera-name", Value::String("z-primary".into()))?;
    let (unavailable, p, hit) = frame(&app)?;
    assert!(
        !p.valid && !hit.valid,
        "an explicit hidden camera stays unavailable"
    );
    selection(&app, false, "", -1, -1)?;
    let image = xrack_assets::decode_png(&unavailable)?;
    let center = (138 * 400 + 200) * 4;
    assert_eq!(&image.rgba[center..center + 4], &[0x26, 0x36, 0x4d, 0xff]);

    app.set_primary_visible(true);
    dynamic.set("primary-visible", Value::Bool(true))?;
    let (_, _, hit) = frame(&app)?;
    assert_eq!(
        hit.object_id, "blue",
        "the explicit camera supersedes the shared camera"
    );

    selection(&app, true, "z-primary", 5, -1)?;

    app.set_camera_name(String::new().into());
    app.set_shared_visible(false);
    app.set_primary_visible(false);
    app.set_secondary_visible(false);
    dynamic.set("camera-name", Value::String(String::new()))?;
    dynamic.set("shared-visible", Value::Bool(false))?;
    dynamic.set("primary-visible", Value::Bool(false))?;
    dynamic.set("secondary-visible", Value::Bool(false))?;
    let (_, p, hit) = frame(&app)?;
    assert!(!p.valid && !hit.valid);

    app.set_imported_visible(true);
    dynamic.set("imported-visible", Value::Bool(true))?;
    let (imported_image, p, _) = frame(&app)?;
    assert!(p.valid);
    assert_eq!(
        p,
        app.get_embedded(),
        "the first mounted glTF camera is selected"
    );
    assert_eq!(dynamic.get("embedded")?, Value::ProjectedPoint3D(p));
    selection(&app, true, "embedded/#1", 4, 1)?;

    app.set_camera_name("embedded/Hero".into());
    dynamic.set("camera-name", Value::String("embedded/Hero".into()))?;
    assert_eq!(frame(&app)?.1, p);
    selection(&app, true, "embedded/Hero", 4, 1)?;
    app.set_camera_name(String::new().into());
    dynamic.set("camera-name", Value::String(String::new()))?;

    app.set_imported_id(String::new().into());
    dynamic.set("imported-id", Value::String(String::new()))?;
    let (unnamed_image, unnamed, _) = frame(&app)?;
    assert_eq!(p, unnamed);
    selection(&app, true, "", 4, 1)?;
    let before = xrack_assets::decode_png(&imported_image)?;
    let after = xrack_assets::decode_png(&unnamed_image)?;
    let rows = before
        .rgba
        .chunks_exact(400 * 4)
        .zip(after.rgba.chunks_exact(400 * 4))
        .skip(32)
        .take(212);
    for (old, new) in rows {
        assert_eq!(&old[12 * 4..388 * 4], &new[12 * 4..388 * 4]);
    }
    assert!(!app.get_embedded().valid);

    app.set_auto(false);
    dynamic.set("auto", Value::Bool(false))?;
    let (_, orbit, _) = frame(&app)?;
    assert!(orbit.valid);
    assert_ne!(orbit, unnamed);
    selection(&app, true, "", -1, -1)?;

    app.set_auto(true);
    app.set_imported_visible(false);
    app.set_primary_visible(true);
    app.set_secondary_visible(true);
    app.set_temporal(true);
    for (name, value) in [
        ("auto", true),
        ("imported-visible", false),
        ("primary-visible", true),
        ("secondary-visible", true),
        ("temporal", true),
    ] {
        dynamic.set(name, Value::Bool(value))?;
    }
    assert_eq!(frame(&app)?.2.object_id, "blue");
    frame(&app)?;
    app.set_primary_visible(false);
    dynamic.set("primary-visible", Value::Bool(false))?;
    let (cut, _, hit) = frame(&app)?;
    assert_eq!(hit.object_id, "amber");

    let mut fresh = AutoCameraDemo::new();
    fresh.set_primary_visible(false);
    fresh.set_temporal(true);
    let mut cold = PreviewScene::new(Box::new(fresh));
    let mut cold_gpu = Renderer::with_device(device)?;
    assert_eq!(
        cut,
        cold.render(&mut cold_gpu)?,
        "switching cameras discards temporal history"
    );
    Ok(())
}

#[test]
fn camera_controllers_share_input_and_geometry_in_both_backends() -> TestResult {
    use camera_controls_ui::CameraControlsDemo;
    use std::time::{Duration, Instant};
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::{KeyEvent, Length, PointerButton, PointerEvent, WheelEvent};

    const SOURCE: &str = "examples/puzzle3d/camera_controls.xr";
    let source = std::fs::read_to_string(SOURCE)?;
    let prepared = xrack_compiler::prepare_preview(&source, SOURCE, Default::default())?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        SOURCE,
        None,
    )?;
    let dynamic = program.create("CameraControlsDemo")?;
    let app = CameraControlsDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut app = weak.upgrade().ok_or("missing camera demo")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let now = Instant::now();
    let frame = |ms| now + Duration::from_millis(ms);
    aot.advance_at(&mut gpu, frame(0));
    interpreted.advance_at(&mut preview_gpu, frame(0));
    assert!(aot.draw_prepared(&mut gpu)? == interpreted.draw_prepared(&mut preview_gpu)?);
    let mesh_uploads = gpu.scene_draw_stats().mesh_vertex_bytes_uploaded;
    assert!(mesh_uploads > 0);

    let point = |x| Point { x, y: 104.0 };
    let mouse = |button| PointerContact {
        id: 0,
        primary: true,
        event: PointerEvent {
            button,
            ..Default::default()
        },
    };
    let touch = |id, primary| PointerContact {
        id,
        primary,
        event: PointerEvent {
            is_touch: true,
            ..Default::default()
        },
    };
    let tap = |scene: &mut PreviewScene, x| {
        let left = mouse(PointerButton::Primary);
        scene.press_contact(left, point(x), false);
        scene.finish_contact(left, point(x), true, false);
    };
    for (scene, renderer) in [(&mut aot, &mut gpu), (&mut interpreted, &mut preview_gpu)] {
        tap(scene, 141.0);
        scene.advance_at(renderer, frame(16));
    }
    assert_eq!(app.get_taps(), 1);
    assert_eq!(app.get_selected(), "center");
    assert_eq!(dynamic.get("selected")?, Value::String("center".into()));

    for (scene, renderer) in [(&mut aot, &mut gpu), (&mut interpreted, &mut preview_gpu)] {
        for (button, x) in [
            (PointerButton::Primary, 175.0),
            (PointerButton::Middle, 165.0),
        ] {
            let drag = mouse(button);
            assert!(scene.press_contact(drag, point(141.0), false));
            scene.move_contact(drag, point(x));
            scene.finish_contact(drag, point(x), false, false);
            scene.advance_at(renderer, frame(32));
        }
        scene.wheel_event(
            point(141.0),
            WheelEvent {
                delta_y: Length(-120.0),
                ..Default::default()
            },
        );
        scene.advance_at(renderer, frame(48));
        let first = touch(21, true);
        let second = touch(22, false);
        scene.press_contact(first, point(105.0), false);
        scene.press_contact(second, point(180.0), false);
        scene.move_contact(first, point(84.0));
        scene.move_contact(second, point(205.0));
        scene.finish_contact(second, point(205.0), false, false);
        scene.finish_contact(first, point(84.0), false, false);
        scene.advance_at(renderer, frame(64));
    }
    assert_eq!(app.get_taps(), 1, "drag and pinch must not commit a click");
    assert_eq!(app.get_orbit_yaw(), -8.5);
    assert!(app.get_orbit_pivot().x.abs() > 0.1);
    assert!(app.get_orbit_distance() < 4.0);
    assert_eq!(
        dynamic.get("orbit-eye")?,
        Value::Point3D(app.get_orbit_eye())
    );
    assert_eq!(
        dynamic.get("orbit-distance")?,
        Value::Float(app.get_orbit_distance())
    );
    assert!(aot.draw_prepared(&mut gpu)? == interpreted.draw_prepared(&mut preview_gpu)?);
    assert_eq!(
        gpu.scene_draw_stats().mesh_vertex_bytes_uploaded,
        mesh_uploads
    );

    let w = KeyEvent {
        key: "w".into(),
        text: "w".into(),
        ..Default::default()
    };
    let arrow = KeyEvent {
        key: "ArrowUp".into(),
        ..Default::default()
    };
    for (scene, renderer) in [(&mut aot, &mut gpu), (&mut interpreted, &mut preview_gpu)] {
        tap(scene, 435.0);
        scene.advance_at(renderer, frame(80));
        assert!(scene.keyboard(renderer, &w, true));
        assert!(scene.keyboard(renderer, &arrow, true));
        scene.advance_at(renderer, frame(96));
        scene.advance_at(renderer, frame(136));
        assert!(scene.keyboard(renderer, &w, false));
    }
    let moving = app.get_fly_eye();
    assert!(moving.z < 5.0 && app.get_fly_moving());
    assert_eq!(dynamic.get("fly-eye")?, Value::Point3D(moving));

    for (scene, renderer) in [(&mut aot, &mut gpu), (&mut interpreted, &mut preview_gpu)] {
        scene.advance_at(renderer, frame(176));
        assert!(scene.keyboard(renderer, &arrow, false));
    }
    let stopped = app.get_fly_eye();
    assert!(stopped.z < moving.z && !app.get_fly_moving());
    for (scene, renderer) in [(&mut aot, &mut gpu), (&mut interpreted, &mut preview_gpu)] {
        scene.advance_at(renderer, frame(192));
    }
    assert_eq!(app.get_fly_eye(), stopped);

    // A lost key release during window deactivation must not leave motion armed.
    for (scene, renderer) in [(&mut aot, &mut gpu), (&mut interpreted, &mut preview_gpu)] {
        assert!(scene.keyboard(renderer, &w, true));
        scene.advance_at(renderer, frame(208));
        scene.set_window_active(false);
        scene.advance_at(renderer, frame(224));
        scene.set_window_active(true);
        scene.advance_at(renderer, frame(240));
        scene.advance_at(renderer, frame(280));
    }
    assert_eq!(app.get_fly_eye(), stopped);
    assert_eq!(dynamic.get("fly-eye")?, Value::Point3D(stopped));
    assert!(!app.get_fly_moving());

    app.set_navigation_enabled(false);
    dynamic.set("navigation-enabled", Value::Bool(false))?;
    for (scene, renderer) in [(&mut aot, &mut gpu), (&mut interpreted, &mut preview_gpu)] {
        scene.advance_at(renderer, frame(296));
        let drag = mouse(PointerButton::Primary);
        scene.press_contact(drag, point(141.0), false);
        scene.move_contact(drag, point(175.0));
        scene.finish_contact(drag, point(175.0), false, false);
        scene.advance_at(renderer, frame(312));
    }
    assert_eq!(app.get_orbit_yaw(), -8.5);
    assert!(aot.draw_prepared(&mut gpu)? == interpreted.draw_prepared(&mut preview_gpu)?);
    assert_eq!(
        gpu.scene_draw_stats().mesh_vertex_bytes_uploaded,
        mesh_uploads
    );
    Ok(())
}

#[test]
fn viewport_scissor_preserves_projection_clear_and_cached_meshes() -> TestResult {
    use inline_view_ui::InlineViewDemo;
    use xrack_runtime::Length;

    const NAME: &str = "examples/puzzle3d/inline_view.xr";
    let prepared =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let dynamic =
        xrack_interpreter::Program::from_module(&prepared.module)?.create("InlineViewDemo")?;
    let app = InlineViewDemo::new();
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
    let mut app = weak.upgrade().ok_or("missing inline viewport demo")?;
    app.set_prepass(true);
    dynamic.set("prepass", true.into())?;

    let mut frame = |scale, enabled, width| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing inline viewport demo")?;
        app.set_scissored(enabled);
        app.set_scissor_width(Length(width));
        dynamic.set("scissored", enabled.into())?;
        dynamic.set("scissor-width", Value::Length(Length(width)))?;
        let before = gpu.scene_draw_stats();
        let png = aot.render_scaled(&mut gpu, scale)?.to_vec();
        assert_eq!(png, interpreted.render_scaled(&mut preview_gpu, scale)?);
        let after = gpu.scene_draw_stats();
        Ok((
            xrack_assets::decode_png(&png)?,
            [
                after.color_draws - before.color_draws,
                after.material_depth_prepass_draws - before.material_depth_prepass_draws,
                after.viewport_inline_renders - before.viewport_inline_renders,
                after.viewport_cache_hits - before.viewport_cache_hits,
                gpu.scene_mesh_uploads(),
                gpu.scene_instance_uploads(),
            ],
        ))
    };

    for (inline, msaa, supersampled, cached, scale) in [
        (true, false, false, false, 2.0),
        (false, true, false, false, 1.0),
        (false, false, true, true, 1.0),
    ] {
        app.set_inline(inline);
        app.set_msaa(msaa);
        app.set_supersampled(supersampled);
        app.set_cached(cached);
        for (name, value) in [
            ("inline", inline),
            ("msaa", msaa),
            ("supersampled", supersampled),
            ("cached", cached),
        ] {
            dynamic.set(name, value.into())?;
        }
        let (full, before) = frame(scale, false, 136.0)?;
        let (partial, after) = frame(scale, true, 136.0)?;
        let (empty, skipped) = frame(scale, true, 0.0)?;
        assert_eq!(before[4..], after[4..]);
        assert_eq!(after[4..], skipped[4..]);
        assert_eq!(skipped[..2], [0, 0]);
        assert_eq!(after[2], u64::from(inline));
        assert_eq!(skipped[2], u64::from(inline));
        assert!(after[0] > 0 && after[1] > 0);
        let index = |x: u32, y: u32| {
            let scale = scale as u32;
            (full.size[0] * y * scale + x * scale) as usize
        };
        let empty_pixels = empty.rgba.as_chunks::<4>().0;
        let full_pixels = full.rgba.as_chunks::<4>().0;
        let clipped = partial.rgba.as_chunks::<4>().0;
        let base = empty_pixels[index(145, 104)];
        let mut kept = 0;
        let mut removed = 0;
        for y in 28..180 {
            for x in 57..348 {
                let pixel = index(x, y);
                assert_eq!(empty_pixels[pixel], base);
                if (93..225).contains(&x) && (52..168).contains(&y) {
                    assert_eq!(
                        clipped[pixel], full_pixels[pixel],
                        "clipped inside at {x},{y}"
                    );
                    kept += usize::from(full_pixels[pixel] != base);
                } else if !(89..229).contains(&x) || !(48..172).contains(&y) {
                    assert_eq!(clipped[pixel], base, "clipped outside at {x},{y}");
                    removed += usize::from(full_pixels[pixel] != base);
                }
            }
        }
        assert!(
            kept > 400 && removed > 400,
            "{kept} kept, {removed} removed"
        );
        if cached {
            let (_, warm) = frame(scale, true, 0.0)?;
            assert_eq!(warm[..4], [0, 0, 0, 1]);
        }
    }
    Ok(())
}

#[test]
fn world_distance_lod_switches_orthographic_geometry_and_fades_in_captures() -> TestResult {
    use lod_fade_ui::DistanceLodDemo;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::scene3d::SceneLodFade;

    const NAME: &str = "examples/puzzle3d/lod_fade.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let dynamic =
        xrack_interpreter::Program::from_module(&preview.module)?.create("DistanceLodDemo")?;
    let app = DistanceLodDemo::new();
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
    let mut app = weak.upgrade().ok_or("missing distance LOD demo")?;
    let mut render =
        |distance: f64, bias: f64, fade: bool, capture: bool, hit: bool| -> TestResult<_> {
            app.set_distance(distance);
            app.set_bias(bias);
            app.set_fade(fade);
            app.set_capture(capture);
            for (name, value) in [
                ("distance", distance.into()),
                ("bias", bias.into()),
                ("fade", fade.into()),
                ("capture", capture.into()),
            ] {
                dynamic.set(name, value)?;
            }
            let before = gpu.scene_draw_stats().scene_capture_passes;
            let png = aot.render(&mut gpu)?.to_vec();
            assert_eq!(
                png,
                interpreted.render(&mut other)?,
                "distance {distance}, bias {bias}, fade {fade}, capture {capture}"
            );
            assert_eq!(app.get_viewport_hit(), hit);
            assert_eq!(dynamic.get("viewport-hit")?, Value::Bool(hit));
            assert!(app.get_world_hit());
            assert_eq!(dynamic.get("world-hit")?, Value::Bool(true));
            if capture {
                assert!(gpu.scene_draw_stats().scene_capture_passes > before);
            }
            let mut pixels = xrack_assets::decode_png(&png)?.rgba;
            pixels.truncate(320 * 240 * 4);
            Ok(pixels)
        };
    let covered = |pixels: &[u8], x0: usize| {
        let pixels = pixels.as_chunks::<4>().0;
        (113..121)
            .flat_map(|y| &pixels[y * 320 + x0..y * 320 + x0 + 8])
            .filter(|pixel| pixel[0] > 140 && pixel[1] > 110)
            .count()
    };
    let near = render(5.0, 1.0, false, false, true)?;
    let middle = render(7.5, 1.0, false, false, false)?;
    let far = render(10.0, 1.0, false, false, false)?;
    assert_eq!([covered(&near, 226), covered(&near, 201)], [64, 64]);
    assert_eq!([covered(&middle, 226), covered(&middle, 201)], [0, 64]);
    assert_eq!(
        [covered(&far, 226), covered(&far, 201), covered(&far, 156)],
        [0, 0, 64]
    );
    assert_eq!(render(5.0, 2.0, false, false, false)?, far);
    assert_eq!(render(10.0, 0.0, true, false, true)?, near);

    for capture in [false, true] {
        let near_transition = render(6.0, 1.0, true, capture, false)?;
        assert!((26..=38).contains(&covered(&near_transition, 226)));
        let far_transition = render(9.0, 1.0, true, capture, false)?;
        assert!((26..=38).contains(&covered(&far_transition, 201)));
        assert_eq!(covered(&far_transition, 156), 64);
    }
    render(6.0, 1.0, false, false, false)?;
    for renderer in [&gpu, &other] {
        assert_eq!(renderer.scene_mesh_uploads(), 3);
        assert!(renderer.scene_shadow_passes() > 0);
    }

    // Turning or changing the projection at the same camera position leaves
    // the distance selection hot, even when generating a fade.
    for scene in [&aot, &interpreted] {
        let (view, _) = inspect(scene)?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model")
        else {
            return Err("missing distance LOD model".into());
        };
        let eye = model.camera("eye", [320.0, 240.0]).ok_or("missing eye")?;
        let turned = model
            .camera("turned", [640.0, 240.0])
            .ok_or("missing turned eye")?;
        assert_eq!(eye.eye_position(), turned.eye_position());
        assert!(!eye.same_frustum(&turned));
        let fade = SceneLodFade {
            pixels: 400.0,
            distance: 2.5,
        };
        let sample = xrack_runtime::update_profile::measure(|| {
            let first = model.render_geometry(&eye, fade);
            let second = model.render_geometry(
                &turned,
                SceneLodFade {
                    pixels: 0.0,
                    ..fade
                },
            );
            assert!(first.lod_fade);
            assert!(std::sync::Arc::ptr_eq(&first, &second));
        })
        .ok_or("missing LOD profile")?;
        assert_eq!(sample.scene_lod_groups_evaluated, 1);
        assert_eq!(sample.scene_lod_view_cache_hits, 1);
        // A secondary ray selection must neither duplicate fade levels nor
        // change the original camera's raster selection.
        let raster = model.render_geometry(&eye, SceneLodFade::default());
        let close = model.ray_geometry(&eye, 0.25);
        let distant = model.ray_geometry(&eye, 2.0);
        assert!(!close.lod_fade && !distant.lod_fade);
        assert!(close.objects() != distant.objects());
        let again = model.render_geometry(&eye, SceneLodFade::default());
        assert!(raster.objects() == again.objects());
    }
    Ok(())
}

#[test]
fn scene_effect_matrices_follow_view_and_capture_cameras_in_both_backends() -> TestResult {
    use effect_camera_ui::EffectCameraDemo;

    const SOURCE: &str = "examples/puzzle3d/effect_camera.xr";
    let text = std::fs::read_to_string(SOURCE)?;
    let preview = xrack_compiler::prepare_preview(&text, SOURCE, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let dynamic = program.create("EffectCameraDemo")?;
    let app = EffectCameraDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreter = PreviewScene::new(Box::new(dynamic.clone()));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut app = weak.upgrade().ok_or("missing camera effect example")?;
    let mut render = || -> TestResult<Vec<u8>> {
        let png = aot.render(&mut renderer)?.to_vec();
        assert_eq!(png.as_slice(), interpreter.render(&mut renderer)?);
        Ok(xrack_assets::decode_png(&png)?.rgba)
    };
    let color = |pixels: &[u8], x: usize, y: usize| {
        let start = (y * 420 + x) * 4;
        [pixels[start], pixels[start + 1], pixels[start + 2]]
    };
    let green = |[r, g, b]: [u8; 3]| g > 160 && r < 20 && b < 20;
    let cyan = |[r, g, b]: [u8; 3]| g > 160 && r < 20 && b > 160;
    let first = render()?;
    assert!(green(color(&first, 60, 2)), "main camera matrix roundtrip");
    assert!(
        green(color(&first, 360, 2)),
        "named camera matrix roundtrip"
    );
    assert!(cyan(color(&first, 143, 100)), "projected main origin");
    assert!(cyan(color(&first, 348, 100)), "projected capture origin");

    app.set_eye_x(0.35);
    dynamic.set("eye-x", Value::Float(0.35))?;
    let shifted = render()?;
    assert!(green(color(&shifted, 60, 2)));
    assert!(cyan(color(&shifted, 180, 100)));
    assert!(!cyan(color(&shifted, 143, 100)));
    assert!(cyan(color(&shifted, 348, 100)));

    app.set_perspective(true);
    dynamic.set("perspective", Value::Bool(true))?;
    app.set_reversed_depth(true);
    dynamic.set("reversed-depth", Value::Bool(true))?;
    let perspective = render()?;
    assert!(
        green(color(&perspective, 60, 2)),
        "reverse depth perspective inverse"
    );
    assert!(
        green(color(&perspective, 360, 2)),
        "capture keeps its own lens"
    );
    assert!(cyan(color(&perspective, 348, 100)));
    Ok(())
}

#[test]
fn orthographic_width_updates_horizontal_span_in_both_backends() -> TestResult {
    use scene3d_model_ui::OrthoExtentProbe;

    const NAME: &str = "tests/scene3d/scene3d_model.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("../scene3d_model.xr"),
        NAME,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("OrthoExtentProbe")?;
    let mut app = OrthoExtentProbe::new();
    for (span, screen_x, valid) in [(8.0, 150.0, true), (5.0, 180.0, true), (0.0, 0.0, false)] {
        app.set_span(span);
        dynamic.set("span", span.into())?;
        let projection = app.get_projected();
        assert_eq!(projection.valid, valid);
        assert_eq!(dynamic.get("projected")?, projection.into());
        if valid {
            assert!((projection.point.x.0 - screen_x).abs() < 1e-4);
            assert_eq!(projection.point.y.0, 40.0);
        }
    }
    Ok(())
}

#[test]
fn camera_distance_filters_authored_instances_without_rebuilding_gpu_geometry() -> TestResult {
    use instance_table_ui::InstanceTableDemo;
    use xrack_runtime::{Point3D, Vector3D, scene3d::ray_hit_model};

    const NAME: &str = "examples/puzzle3d/instance_table.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("InstanceTableDemo")?;
    let mut generated = InstanceTableDemo::new();
    generated.set_distance_lod(true);
    dynamic.set("distance-lod", Value::Bool(true))?;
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
    let mut frame = |distance, culling, row, stats| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing instance table")?;
        app.set_eye_distance(distance);
        app.set_culling(culling);
        dynamic.set("eye-distance", Value::Float(distance))?;
        dynamic.set("culling", Value::Bool(culling))?;

        let before = gpu.scene_draw_stats();
        let image = aot.render(&mut gpu)?.to_vec();
        let after = gpu.scene_draw_stats();
        assert_eq!(image, interpreted.render(&mut preview_gpu)?);
        assert_eq!(
            [
                after.color_instances - before.color_instances,
                after.distance_filtered_instances - before.distance_filtered_instances,
                after.culled_instances - before.culled_instances,
            ],
            stats,
        );
        let hits = [app.get_left_hit(), app.get_right_hit()];
        for (name, hit) in ["left-hit", "right-hit"].into_iter().zip(&hits) {
            assert_eq!(dynamic.get(name)?, Value::Hit3D(hit.clone()));
        }
        assert_eq!(
            hits.map(|hit| hit.row_index),
            if row == 4 { [4, -1] } else { [-1, 5] }
        );
        let selected = match dynamic.get("selected-rows")? {
            Value::IntList(rows) => rows,
            Value::IntModel(model) => model.snapshot(),
            _ => return Err("missing distance-filtered selection".into()),
        };
        assert_eq!(selected, [row]);
        assert_eq!(app.get_selected_rows(), selected);

        let (node, _) = inspect(&aot)?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = node.properties.get("model")
        else {
            return Err("missing instance table model".into());
        };
        let ray = ray_hit_model(
            model,
            Point3D::new(-1.3, 0.0, 8.0),
            Vector3D::new(0.0, 0.0, -1.0),
            16.0,
            None,
        );
        assert_eq!((&*ray.object_id, ray.row_index), ("left", 4));
        Ok((
            image,
            [gpu.scene_mesh_uploads(), gpu.scene_instance_uploads()],
        ))
    };
    let (near, uploads) = frame(8.0, true, 4, [1, 1, 1])?;
    let (far, far_uploads) = frame(12.0, true, 5, [1, 1, 1])?;
    assert_ne!(far, near);
    assert_eq!(uploads, far_uploads);
    let (far_without_frustum, far_uploads) = frame(12.0, false, 5, [2, 1, 0])?;
    assert_eq!(far, far_without_frustum);
    assert_eq!(uploads, far_uploads);
    assert_eq!(frame(8.0, true, 4, [1, 1, 1])?, (near, uploads));
    Ok(())
}

#[test]
fn subtree_lod_filters_particle_work_by_camera_and_preserves_timeline() -> TestResult {
    use subtree_lod_particles_ui::SubtreeLodParticlesDemo;

    const NAME: &str = "examples/puzzle3d/subtree_lod_particles.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("SubtreeLodParticlesDemo")?;
    let generated = SubtreeLodParticlesDemo::new();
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
    gpu.set_viewport_statistics_enabled(true);
    preview_gpu.set_viewport_statistics_enabled(true);

    #[derive(Clone, Copy, Debug)]
    struct State {
        z: f64,
        time: f64,
        fade: f64,
        probe: bool,
    }
    let report = |gpu: &Renderer| -> TestResult<_> {
        let stats = gpu
            .viewport_statistics()
            .ok_or("missing viewport particle stats")?;
        let read = |id: &str| -> TestResult<[u32; 4]> {
            let work = stats
                .views
                .iter()
                .find(|view| view.id.as_deref() == Some(id))
                .and_then(|view| view.particles.as_ref())
                .ok_or("missing particle work for view")?;
            let count = |name| {
                work.emitters
                    .iter()
                    .find(|emitter| emitter.id.as_ref() == name)
                    .map(|emitter| emitter.candidates)
                    .unwrap_or(0)
            };
            Ok([
                work.candidates,
                count("near-source"),
                count("near-follower"),
                count("far-sprite"),
            ])
        };
        Ok([read("moving-view")?, read("fixed-view")?])
    };
    let compute_passes =
        |renderer: &Renderer| -> TestResult<Vec<Vec<xrack_runtime::ViewportPassCommandStats>>> {
            let stats = renderer
                .viewport_statistics()
                .ok_or("missing viewport command details")?;
            Ok(stats
                .views
                .iter()
                .map(|view| {
                    let groups = view
                        .command_passes
                        .iter()
                        .filter(|pass| pass.kind == xrack_runtime::ViewportPassKind::Compute)
                        .cloned()
                        .collect::<Vec<_>>();
                    assert_eq!(
                        groups
                            .iter()
                            .map(|pass| pass.commands.compute_dispatches)
                            .sum::<u64>(),
                        view.commands.compute_dispatches
                    );
                    groups
                })
                .collect())
        };
    let mut render = |state: State| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing particle LOD demo")?;
        app.set_camera_z(state.z);
        app.set_time(state.time);
        app.set_fade(state.fade);
        app.set_probe(state.probe);
        for (name, value) in [
            ("camera-z", Value::Float(state.z)),
            ("time", Value::Float(state.time)),
            ("fade", Value::Float(state.fade)),
            ("probe", Value::Bool(state.probe)),
        ] {
            dynamic.set(name, value)?;
        }
        let png = aot.render_animated(&mut gpu)?.to_vec();
        assert_eq!(
            png.as_slice(),
            interpreted.render_animated(&mut preview_gpu)?,
            "{state:?}"
        );
        let measured = report(&gpu)?;
        assert_eq!(measured, report(&preview_gpu)?);
        let commands = compute_passes(&gpu)?;
        assert_eq!(commands, compute_passes(&preview_gpu)?);
        if state.time == 1.0 && state.z == 4.0 {
            assert!(
                commands
                    .iter()
                    .flatten()
                    .any(|pass| pass.commands.compute_dispatches > 0)
            );
        }
        let counters = [&gpu, &preview_gpu].map(|gpu| {
            let stats = gpu.scene_draw_stats();
            [
                stats.particle_affector_uploads,
                stats.particle_trail_dispatches,
                stats.particle_reflection_instances,
                stats.reflection_capture_faces,
                stats.particle_mesh_uploads,
            ]
        });
        Ok((xrack_assets::decode_png(&png)?, measured, counters))
    };
    let initial = State {
        z: 4.0,
        time: 1.0,
        fade: 0.0,
        probe: false,
    };
    let (split, work, initial_stats) = render(initial)?;
    assert_eq!(split.size, [420, 230]);
    assert_eq!(work, [[16, 1, 1, 0], [2, 0, 0, 1]]);
    assert!(initial_stats.iter().all(|stats| stats[1] > 0));
    assert!(initial_stats.iter().all(|stats| stats[4] > 0));
    let green_center = |raster: &xrack_assets::Raster, origin: usize| {
        let mut total = 0;
        let mut count = 0;
        for y in 0..68 {
            for x in 0..210 {
                let offset = (y * 420 + origin + x) * 4;
                let pixel = &raster.rgba[offset..offset + 4];
                if pixel[1] > pixel[0].saturating_add(40) && pixel[1] > pixel[2].saturating_add(40)
                {
                    total += x;
                    count += 1;
                }
            }
        }
        assert!(count > 10);
        total as f32 / count as f32
    };
    assert!(green_center(&split, 0) > 133.0);
    assert!(green_center(&split, 210) < 77.0);

    let (far, work, far_stats) = render(State { z: 12.0, ..initial })?;
    assert_eq!(work, [[2, 0, 0, 1]; 2]);
    assert!(green_center(&far, 0) < 77.0);
    for (old, new) in initial_stats.iter().zip(&far_stats) {
        assert_eq!(
            old[..2],
            new[..2],
            "far view reused the active GPU fields and skipped the trail"
        );
        assert_eq!(
            old[4], new[4],
            "moving a camera reuses the named surface table"
        );
    }
    let (_, work, _) = render(State {
        z: 8.0,
        fade: 4.0,
        ..initial
    })?;
    assert_eq!(work[0], [2, 0, 0, 1]);
    render(State {
        time: 0.3,
        ..initial
    })?;
    let (rewound, work, before_reflection) = render(initial)?;
    assert_eq!(rewound.rgba[..420 * 160 * 4], split.rgba[..420 * 160 * 4]);
    assert_eq!(work, [[16, 1, 1, 0], [2, 0, 0, 1]]);

    let (_, work, reflected) = render(State {
        probe: true,
        ..initial
    })?;
    assert_eq!(
        work[0],
        [16, 1, 1, 0],
        "main camera still sees the near branch"
    );
    assert_eq!(work[1], [5, 0, 0, 1]);
    for (before, after) in before_reflection.iter().zip(&reflected) {
        assert_eq!(
            after[2] - before[2],
            3,
            "the probe samples the far model emitter"
        );
        assert_eq!(
            after[3] - before[3],
            6,
            "one source sample serves all cube faces"
        );
    }
    Ok(())
}

#[test]
fn subtree_lod_reference_cameras_share_capture_picking_and_scoped_cache_in_both_backends()
-> TestResult {
    use std::sync::Arc;
    use subtree_lod_camera_ui::SubtreeLodCameraDemo;

    const NAME: &str = "examples/puzzle3d/subtree_lod_camera.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("SubtreeLodCameraDemo")?;
    let generated = SubtreeLodCameraDemo::new();
    let weak = generated.as_weak();
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut interpreter = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut preview_gpu) = (renderer()?, renderer()?);

    #[derive(Clone, Copy, Debug)]
    struct State {
        z: f64,
        display: f64,
        bias: f64,
        width: f64,
        target: &'static str,
        visible: bool,
        local: bool,
    }
    let base = State {
        z: 4.0,
        display: 5.0,
        bias: 1.0,
        width: 0.0,
        target: "selector",
        visible: true,
        local: false,
    };
    let mut render = |state: State| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing LOD camera example")?;
        app.set_selection_z(state.z);
        app.set_display_z(state.display);
        app.set_selection_bias(state.bias);
        app.set_switch_fade(state.width);
        app.set_reference_camera(state.target.into());
        app.set_selector_visible(state.visible);
        app.set_local_selector(state.local);
        for (name, value) in [
            ("selection-z", Value::Float(state.z)),
            ("display-z", Value::Float(state.display)),
            ("selection-bias", Value::Float(state.bias)),
            ("switch-fade", Value::Float(state.width)),
            ("reference-camera", Value::String(state.target.into())),
            ("selector-visible", Value::Bool(state.visible)),
            ("local-selector", Value::Bool(state.local)),
        ] {
            dynamic.set(name, value)?;
        }
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(
            png.as_slice() == interpreter.render(&mut preview_gpu)?,
            "{state:?}"
        );
        let picked = [
            app.get_picked_main(),
            app.get_picked_fixed(),
            app.get_picked_world(),
        ];
        for (name, id) in ["picked-main", "picked-fixed", "picked-world"]
            .into_iter()
            .zip(&picked)
        {
            assert_eq!(dynamic.get(name)?, Value::String(id.clone()));
        }
        let (view, _) = inspect(&aot)?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model")
        else {
            return Err("missing composed LOD camera model".into());
        };
        if state.target == "selector" && state.visible && state.width == 0.0 {
            let display = model
                .camera("display-eye", [180.0, 144.0])
                .ok_or("missing display camera")?;
            let named = model
                .camera("capture-eye", [360.0, 288.0])
                .ok_or("missing capture camera")?;
            let cube = SceneCamera::reflection_face([0.0, 0.0, 4.0], 0, 1)
                .ok_or("missing cubemap camera")?;
            let geometry = model.render_geometry(
                &display,
                xrack_runtime::scene3d::SceneLodFade {
                    pixels: 0.0,
                    distance: 4.0,
                },
            );
            let sample = xrack_runtime::update_profile::measure(|| {
                assert!(Arc::ptr_eq(&geometry, &model.render_geometry(&named, 0.0)));
                assert!(Arc::ptr_eq(&geometry, &model.render_geometry(&cube, 0.0)));
                assert!(Arc::ptr_eq(&geometry, &model.geometry(&display)));
            })
            .ok_or("missing LOD selection profile")?;
            assert_eq!(sample.scene_lod_groups_evaluated, 0);
            assert_eq!(sample.scene_lod_view_cache_hits, 3);
        }
        Ok((
            xrack_assets::decode_png(&png)?,
            picked,
            [gpu.scene_draw_stats(), preview_gpu.scene_draw_stats()],
        ))
    };
    let colors = |image: &xrack_assets::Raster, view: usize| -> [usize; 2] {
        let mut counts = [0, 0];
        for y in 64..80 {
            for x in 82..98 {
                let offset = (y * image.size[0] as usize + view * 180 + x) * 4;
                let [r, _, b, _] = image.rgba[offset..offset + 4] else {
                    continue;
                };
                counts[0] += usize::from(r > 190 && b < 135);
                counts[1] += usize::from(b > 190 && r < 135);
            }
        }
        counts
    };
    let (initial, picked, cold) = render(base)?;
    assert_eq!(picked, ["near", "far", "near"]);
    assert_eq!(
        [
            colors(&initial, 0),
            colors(&initial, 1),
            colors(&initial, 2)
        ],
        [[256, 0], [0, 256], [256, 0]]
    );
    let (_, _, warm) = render(base)?;
    for (cold, warm) in cold.iter().zip(warm) {
        assert_eq!(cold.color_draws, warm.color_draws);
        assert!(warm.viewport_cache_hits > cold.viewport_cache_hits);
    }
    let (moved, picked, moved_stats) = render(State {
        display: 12.0,
        ..base
    })?;
    assert_eq!(picked, ["near", "far", "near"]);
    assert_eq!(colors(&moved, 0), [256, 0]);
    assert_eq!(colors(&moved, 2), [256, 0]);
    for (cold, moved) in cold.iter().zip(moved_stats) {
        assert_eq!(
            cold.mesh_vertex_bytes_uploaded,
            moved.mesh_vertex_bytes_uploaded
        );
    }
    let (far, picked, _) = render(State { z: 12.0, ..base })?;
    assert_eq!(picked, ["far", "far", "near"]);
    assert_eq!(colors(&far, 2), [0, 256]);
    let (zero_bias, picked, _) = render(State {
        z: 12.0,
        bias: 0.0,
        ..base
    })?;
    assert_eq!(picked, ["near", "far", "near"]);
    assert_eq!(colors(&zero_bias, 2), [256, 0]);
    let (_, picked, _) = render(State {
        z: 12.0,
        local: true,
        ..base
    })?;
    assert_eq!(picked, ["near", "near", "near"]);

    let (cut, picked, _) = render(State { z: 8.0, ..base })?;
    assert_eq!(picked[0], "far");
    assert_eq!(colors(&cut, 0), [0, 256]);
    let (fade, picked, _) = render(State {
        z: 8.0,
        width: 4.0,
        ..base
    })?;
    assert_eq!(picked[0], "far");
    for view in [0, 2] {
        assert!(colors(&fade, view).into_iter().all(|count| count > 80));
    }
    let (inherited, _, _) = render(State {
        z: 8.0,
        width: -1.0,
        ..base
    })?;
    assert!(colors(&inherited, 0).into_iter().all(|count| count > 80));
    assert_eq!(colors(&inherited, 2), [0, 256]);
    let (missing, picked, _) = render(State {
        target: "missing",
        ..base
    })?;
    assert_eq!(picked, ["near", "near", "near"]);
    assert_eq!(colors(&missing, 2), [0, 256]);
    let (_, hidden, _) = render(State {
        visible: false,
        display: 12.0,
        ..base
    })?;
    assert_eq!(hidden, ["far", "far", "near"]);
    let embedded = State {
        target: "embedded/Hero",
        display: 12.0,
        ..base
    };
    let (near, picked, _) = render(embedded)?;
    assert_eq!(picked, ["near", "far", "near"]);
    assert_eq!(colors(&near, 2), [256, 0]);
    let (far, picked, _) = render(State { z: 9.0, ..embedded })?;
    assert_eq!(picked, ["far", "far", "near"]);
    assert_eq!(colors(&far, 2), [0, 256]);
    Ok(())
}

#[test]
fn capture_world_positions_use_each_attachment_camera_and_reuse_projection_uploads() -> TestResult {
    use capture_positions_ui::CapturePositionsDemo;

    const NAME: &str = "examples/puzzle3d/capture_positions.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, inputs) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    for asset in [
        "capture_position_material.wgsl",
        "capture_position_strip.wgsl",
    ] {
        assert!(inputs.iter().any(|path| path.ends_with(asset)));
    }
    let dynamic = program.create("CapturePositionsDemo")?;
    let app = CapturePositionsDemo::new();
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
    let mut draw = || -> TestResult<([[u8; 3]; 4], [u64; 4])> {
        let png = aot.render(&mut gpu)?;
        assert!(png == interpreted.render(&mut preview_gpu)?);
        let raster = xrack_assets::decode_png(png)?;
        let pixels = [(172, 140), (368, 140), (135, 28), (405, 28)].map(|(x, y)| {
            let start = 4 * (y * 540 + x);
            std::array::from_fn(|channel| raster.rgba[start + channel])
        });
        let work = |renderer: &Renderer| {
            let stats = renderer.scene_draw_stats();
            [
                stats.scene_capture_passes,
                stats.scene_capture_bytes_allocated,
                stats.scene_capture_projection_uploads,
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
                .all(|(a, b)| a.abs_diff(b) <= 4),
            "{actual:?} vs {expected:?}"
        );
    };
    let (base, first) = draw()?;
    near(base[0], [150, 188, 153]);
    near(base[1], [218, 188, 184]);
    near(base[2], base[0]);
    near(base[3], base[1]);
    assert_eq!(&first[..2], &[2, 270 * 140 * 16]);
    assert_eq!(draw()?.1, first);

    let mut app = weak.upgrade().ok_or("missing capture positions demo")?;
    app.set_west_shift(0.6);
    dynamic.set("west-shift", Value::Float(0.6))?;
    let (camera, update) = draw()?;
    assert!(camera[0][0] > base[0][0] + 12);
    assert_eq!([camera[1], camera[3]], [base[1], base[3]]);
    near(camera[2], camera[0]);
    assert_eq!(
        update[1], first[1],
        "camera changes update an already allocated depth texture"
    );
    assert!(
        update[2] > first[2],
        "moving the camera uploads the new projection"
    );
    assert_eq!(update[3], first[3]);

    app.set_west_z(3.0);
    dynamic.set("west-z", Value::Float(3.0))?;
    let (geometry, newer) = draw()?;
    assert!(geometry[0][2] > camera[0][2] + 25);
    near(geometry[2], geometry[0]);
    assert_eq!(
        &newer[1..],
        &update[1..],
        "geometry updates reuse the camera uniforms"
    );

    app.set_asymmetric(true);
    dynamic.set("asymmetric", Value::Bool(true))?;
    let (perspective, _) = draw()?;
    assert_eq!([perspective[0], perspective[2]], [geometry[0], geometry[2]]);
    assert!(
        perspective[1][0] > geometry[1][0] + 7,
        "off-center lens: {perspective:?}"
    );
    assert!(perspective[1][2].abs_diff(geometry[1][2]) <= 2);
    near(perspective[3], perspective[1]);
    app.set_device_reversed(true);
    dynamic.set("device-reversed", Value::Bool(true))?;
    let (reversed, _) = draw()?;
    for (actual, expected) in reversed.into_iter().zip(perspective) {
        near(actual, expected);
    }
    Ok(())
}

#[test]
fn named_stencil_capture_masks_another_camera_and_reuses_the_output() -> TestResult {
    use capture_composite_ui::CaptureCompositeDemo;

    const NAME: &str = "examples/puzzle3d/capture_composite.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("CaptureCompositeDemo")?;
    dynamic.set("offscreen-composition", Value::Bool(true))?;
    dynamic.set("stencil-demo", Value::Bool(true))?;
    let mut app = CaptureCompositeDemo::new();
    app.set_offscreen_composition(true);
    app.set_stencil_demo(true);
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
    let mut draw = || -> TestResult<([[u8; 3]; 2], [u64; 6])> {
        let image = aot.render(&mut gpu)?;
        assert!(image == interpreted.render(&mut other_gpu)?);
        let image = xrack_assets::decode_png(image)?;
        let pixels = [220, 320].map(|x| {
            let start = 4 * (144 * 480 + x);
            std::array::from_fn(|channel| image.rgba[start + channel])
        });
        let counts = |renderer: &Renderer| {
            let stats = renderer.scene_draw_stats();
            [
                stats.scene_capture_passes,
                stats.scene_capture_bytes_allocated,
                stats.scene_capture_stencil_copies,
                stats.mesh_vertex_bytes_uploaded,
                stats.transparency_composites,
                stats.scene_capture_stencil_reuses,
            ]
        };
        let stats = counts(&gpu);
        assert_eq!(stats, counts(&other_gpu));
        Ok((pixels, stats))
    };
    let (masked, first) = draw()?;
    assert!(
        masked[0][0] > 150 && masked[1][2] > masked[1][0] + 90,
        "{masked:?}"
    );
    assert_eq!(first[..3], [4, 480 * 288 * 52, 0]);
    assert_eq!(first[5], 1);
    assert_eq!(
        draw()?.1,
        first,
        "completed captures need no stencil transfer"
    );
    let mut app = weak.upgrade().ok_or("missing capture composition demo")?;

    app.set_stencil_read_ref(2);
    dynamic.set("stencil-read-ref", Value::Int(2))?;
    let (outside, changed) = draw()?;
    assert!(
        outside[0][2] > outside[0][0] + 90 && outside[1][0] > 150,
        "{outside:?}"
    );
    let background = [outside[0], masked[1]];
    assert_eq!(
        changed,
        [
            first[0] + 1,
            first[1],
            first[2],
            first[3],
            first[4],
            first[5] + 1
        ]
    );

    app.set_stencil_read_ref(3);
    dynamic.set("stencil-read-ref", Value::Int(3))?;
    app.set_stencil_compare("not-equal".into());
    dynamic.set("stencil-compare", Value::String("not-equal".into()))?;
    let (inverted, before_fail) = draw()?;
    assert_eq!(inverted[0], background[0]);
    assert!(inverted[1][0] > 150, "{inverted:?}");

    app.set_stencil_depth_fail(true);
    dynamic.set("stencil-depth-fail", Value::Bool(true))?;
    let (depth_fail, after_fail) = draw()?;
    assert_eq!(
        depth_fail, inverted,
        "the mask can be written by the depth-fail operation"
    );
    assert_eq!(
        after_fail,
        [
            before_fail[0] + 2,
            before_fail[1],
            before_fail[2],
            before_fail[3],
            before_fail[4],
            before_fail[5] + 1,
        ]
    );

    app.set_weighted(true);
    dynamic.set("weighted", Value::Bool(true))?;
    let (weighted, weight_stats) = draw()?;
    assert_eq!(
        weighted[0], inverted[0],
        "weighted transparency retains the stencil attachment"
    );
    assert!(weighted[1][0] > 150, "{weighted:?}");
    assert!(weight_stats[4] > after_fail[4]);

    app.set_stencil_compare("equal".into());
    dynamic.set("stencil-compare", Value::String("equal".into()))?;
    app.set_stencil_mask_scale(0.5);
    dynamic.set("stencil-mask-scale", Value::Float(0.5))?;
    let (mismatched, mismatch_stats) = draw()?;
    assert_eq!(mismatched, background);
    assert_eq!(
        mismatch_stats[..3],
        [weight_stats[0] + 1, weight_stats[1], weight_stats[2]]
    );
    Ok(())
}

#[test]
fn native_gpu_visibility_short_runs_keep_camera_motion_and_partial_tails() -> TestResult {
    exercise_native_gpu_visibility(false, true)
}
