use crate::*;

#[test]
fn shadow_guides_use_cached_projections_and_frozen_cascade_selection() -> TestResult {
    use shadow_debug_ui::ShadowDebugDemo;
    const SOURCE: &str = "examples/puzzle3d/shadow_debug.xr";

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
    let dynamic = program.create("ShadowDebugDemo")?;
    let generated = ShadowDebugDemo::new();
    let weak = generated.as_weak();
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
    #[derive(Clone, Copy, Debug)]
    struct State {
        guides: i64,
        frozen: bool,
        side: bool,
        distant: bool,
        receives: bool,
        kind: &'static str,
    }
    let base = State {
        guides: 0,
        frozen: false,
        side: false,
        distant: false,
        receives: true,
        kind: "directional",
    };
    let mut draw = |state: State| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing shadow debug demo")?;
        app.set_guides(state.guides);
        app.set_frozen(state.frozen);
        app.set_side(state.side);
        app.set_distant(state.distant);
        app.set_receives(state.receives);
        app.set_lamp_kind(state.kind.into());
        for (name, value) in [
            ("guides", Value::Int(state.guides)),
            ("frozen", Value::Bool(state.frozen)),
            ("side", Value::Bool(state.side)),
            ("distant", Value::Bool(state.distant)),
            ("receives", Value::Bool(state.receives)),
            ("lamp-kind", Value::String(state.kind.into())),
        ] {
            dynamic.set(name, value)?;
        }
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(png == interpreted.render(&mut preview_gpu)?, "{state:?}");
        let work = |gpu: &Renderer| {
            let stats = gpu.scene_draw_stats();
            [
                gpu.scene_shadow_passes(),
                stats.shadow_debug_draws,
                stats.shadow_debug_lines,
                stats.shadow_debug_uploads,
            ]
        };
        assert_eq!(work(&gpu), work(&preview_gpu));
        let image = xrack_assets::decode_png(&png)?;
        assert_eq!(image.size, [448, 334]);
        Ok((
            image.rgba.as_chunks::<4>().0[..448 * 244].to_vec(),
            work(&gpu),
        ))
    };
    let (plain, first) = draw(base)?;
    let center = |frame: &[[u8; 4]]| frame[448 * 122 + 224][0];
    assert!(center(&plain) < 80);
    let mut previous = first;
    for guides in 1..=6 {
        let (image, next) = draw(State { guides, ..base })?;
        assert_ne!(image, plain, "shadow guide {guides}");
        assert_eq!(next[0], first[0], "guides reuse the shadow depth");
        assert_eq!(next[1], previous[1] + 1);
        assert!(next[2] > previous[2]);
        previous = next;
    }
    let frozen = State {
        frozen: true,
        guides: 6,
        ..base
    };
    let (_, before_orbit) = draw(frozen)?;
    let (_, after_orbit) = draw(State {
        side: true,
        ..frozen
    })?;
    assert_eq!(
        after_orbit[0], before_orbit[0],
        "orbiting does not refit a frozen camera"
    );
    assert_eq!(
        after_orbit[3], before_orbit[3],
        "frozen world-space vertices are reused"
    );
    assert!(after_orbit[2] > before_orbit[2]);

    let distant = State {
        distant: true,
        guides: 0,
        ..frozen
    };
    let (held, advanced) = draw(distant)?;
    assert_eq!(
        center(&held),
        center(&plain),
        "cascade selection also uses the frozen depth axis"
    );
    assert_eq!(advanced[0], first[0]);
    let (live, _) = draw(State {
        frozen: false,
        ..distant
    })?;
    assert!(
        center(&live) > center(&held) + 80,
        "a live camera puts the receiver outside shadow-distance"
    );

    let (receiver, with_receiver) = draw(State { guides: 4, ..base })?;
    assert_ne!(receiver, plain);
    let (_, without_receiver) = draw(State {
        guides: 4,
        receives: false,
        ..base
    })?;
    assert_eq!(
        without_receiver[0], with_receiver[0],
        "receiver flags do not change shadow depth"
    );
    assert_eq!(
        without_receiver[1..],
        with_receiver[1..],
        "receiver guides read the current flags"
    );

    for kind in ["point", "spot"] {
        let state = State {
            kind,
            side: true,
            ..base
        };
        let (bare, work) = draw(state)?;
        let (outlined, with_guides) = draw(State { guides: 2, ..state })?;
        assert_ne!(bare, outlined, "{kind} projection volumes");
        assert_eq!(with_guides[0], work[0]);
        assert!(with_guides[2] > work[2]);
    }
    Ok(())
}

#[test]
fn mixed_shadow_sizes_share_tiles_and_native_depth16_halves_storage() -> TestResult {
    use shadow_atlas_ui::ShadowAtlasDemo;
    const SOURCE: &str = "examples/puzzle3d/shadow_atlas.xr";
    const PAGE: u64 = 512 * 512;

    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let dynamic = program.create("ShadowAtlasDemo")?;
    let generated = ShadowAtlasDemo::new();
    let weak = generated.as_weak();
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
    let mut draw =
        |mixed, enlarge, depth16, point, enabled, precision: [&str; 2]| -> TestResult<_> {
            let mut app = weak.upgrade().ok_or("missing shadow atlas example")?;
            app.set_mixed(mixed);
            app.set_larger_green(enlarge);
            app.set_depth16(depth16);
            app.set_point(point);
            app.set_shadows(enabled);
            app.set_green_precision(precision[0].into());
            app.set_blue_precision(precision[1].into());
            dynamic.set("green-precision", Value::String(precision[0].into()))?;
            dynamic.set("blue-precision", Value::String(precision[1].into()))?;
            for (name, value) in [
                ("mixed", mixed),
                ("larger-green", enlarge),
                ("depth16", depth16),
                ("point", point),
                ("shadows", enabled),
            ] {
                dynamic.set(name, Value::Bool(value))?;
            }
            let png = aot.render(&mut gpu)?.to_vec();
            assert!(png == interpreted.render(&mut preview_gpu)?);
            let work = |gpu: &Renderer| {
                let stats = gpu.scene_draw_stats();
                [
                    stats.shadow_atlas_bytes,
                    gpu.scene_shadow_passes(),
                    stats.light_buffer_uploads,
                    gpu.scene_instance_uploads(),
                    stats.shadow_packed_passes,
                ]
            };
            assert_eq!(work(&gpu), work(&preview_gpu));
            let image = xrack_assets::decode_png(&png)?;
            assert_eq!(image.size, [408, 352]);
            Ok((
                image.rgba.as_chunks::<4>().0[..408 * 216].to_vec(),
                work(&gpu),
            ))
        };
    let inherited = ["inherit"; 2];
    let (uniform, initial) = draw(false, false, false, false, true, inherited)?;
    assert_eq!(initial[0], 3 * PAGE * 4);
    let (mixed, packed) = draw(true, false, false, false, true, inherited)?;
    assert_eq!(packed[0], 2 * PAGE * 4);
    assert_eq!(packed[2..], initial[2..]);
    assert!(
        uniform
            .iter()
            .zip(&mixed)
            .all(|(before, after)| before[0] == after[0])
    );
    assert!(
        uniform
            .iter()
            .zip(&mixed)
            .filter(|(a, b)| a[2].abs_diff(b[2]) > 10)
            .count()
            > 30
    );

    let (resized, retained) = draw(true, true, false, false, true, inherited)?;
    assert_eq!(
        retained,
        [packed[0], packed[1] + 1, packed[2], packed[3], 0]
    );
    assert!(
        mixed
            .iter()
            .zip(&resized)
            .all(|(a, b)| a[0] == b[0] && a[2] == b[2]),
        "updating the green tile preserves the other two lights"
    );
    assert!(
        mixed
            .iter()
            .zip(&resized)
            .filter(|(a, b)| a[1].abs_diff(b[1]) > 10)
            .count()
            > 30
    );

    let (compact, low) = draw(true, true, true, false, true, inherited)?;
    assert_eq!(
        low,
        [PAGE * 4, retained[1] + 3, retained[2], retained[3], 0]
    );
    let (lit, _) = draw(true, true, true, false, false, inherited)?;
    assert!(
        compact
            .iter()
            .zip(&lit)
            .filter(|(shadow, light)| light[0] > shadow[0].saturating_add(45))
            .count()
            > 200
    );
    let (point, cube) = draw(true, true, true, true, true, inherited)?;
    assert_eq!(cube[0], PAGE * 4, "point faces fit beside the green tile");
    let (lit, _) = draw(true, true, true, true, false, inherited)?;
    assert!(
        point
            .iter()
            .zip(&lit)
            .filter(|(shadow, light)| light[2] > shadow[2].saturating_add(45))
            .count()
            > 85
    );
    let (native16, _) = draw(true, false, true, false, true, inherited)?;
    let (both, mixed_precision) = draw(true, false, false, false, true, ["depth16"; 2])?;
    assert_eq!(mixed_precision[0], PAGE * 4 + 2 * 128 * 128 * 2);
    assert_eq!(mixed_precision[4], 2);
    // The packed path uses the same quantized depth and bilinear sample footprint.
    assert!(
        both.iter()
            .zip(&native16)
            .all(|(a, b)| a[1].abs_diff(b[1]) <= 3 && a[2].abs_diff(b[2]) <= 3)
    );
    let (_, warm) = draw(true, false, false, false, true, ["depth16"; 2])?;
    assert_eq!(warm, mixed_precision);

    let (blue_only, current) = draw(true, true, false, false, true, ["inherit", "depth16"])?;
    let (both_again, after) = draw(true, true, false, false, true, ["depth16"; 2])?;
    assert_eq!(after[1], current[1] + 1, "only the green map is rasterized");
    assert_eq!(
        after[4],
        current[4] + 1,
        "the blue words are copied into the growing buffer"
    );
    assert_eq!(after[2..4], current[2..4]);
    assert!(
        blue_only
            .iter()
            .zip(&both_again)
            .all(|(a, b)| a[0] == b[0] && a[2] == b[2])
    );
    let (point, _) = draw(true, false, false, true, true, ["depth16"; 2])?;
    let (lit, _) = draw(true, false, false, true, false, ["depth16"; 2])?;
    assert!(
        point
            .iter()
            .zip(&lit)
            .filter(|(shadow, light)| light[2] > shadow[2].saturating_add(45))
            .count()
            > 85
    );
    Ok(())
}

#[test]
fn per_light_shadow_projections_match_and_preserve_other_atlas_layers() -> TestResult {
    use shadow_projection_ui::ShadowProjectionDemo;

    const SOURCE: &str = "examples/puzzle3d/shadow_projection.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let dynamic = program.create("ShadowProjectionDemo")?;
    let generated = ShadowProjectionDemo::new();
    let weak = generated.as_weak();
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
    #[derive(Clone, Copy, Debug)]
    struct Settings {
        kind: &'static str,
        short: bool,
        manual: bool,
        locked: bool,
        orbit: f64,
        cascades: i64,
    }
    let base = Settings {
        kind: "directional",
        short: false,
        manual: false,
        locked: true,
        orbit: 0.0,
        cascades: 3,
    };
    let mut render = |state: Settings| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing shadow projection demo")?;
        app.set_lamp_kind(state.kind.into());
        app.set_short(state.short);
        app.set_manual(state.manual);
        app.set_locked(state.locked);
        app.set_orbit(state.orbit);
        app.set_cascades(state.cascades);
        for (name, value) in [
            ("lamp-kind", Value::String(state.kind.into())),
            ("short", Value::Bool(state.short)),
            ("manual", Value::Bool(state.manual)),
            ("locked", Value::Bool(state.locked)),
            ("orbit", Value::Float(state.orbit)),
            ("cascades", Value::Int(state.cascades)),
        ] {
            dynamic.set(name, value)?;
        }
        let png = aot.render(&mut gpu)?.to_vec();
        assert!(png == interpreted.render(&mut preview_gpu)?, "{state:?}");
        let stats = |gpu: &Renderer| {
            [
                gpu.scene_shadow_passes(),
                gpu.scene_draw_stats().light_buffer_uploads,
                gpu.scene_instance_uploads(),
                gpu.scene_mesh_uploads(),
            ]
        };
        assert_eq!(stats(&gpu), stats(&preview_gpu), "{state:?}");
        Ok((xrack_assets::decode_png(&png)?, stats(&gpu)))
    };

    let red = |frame: &xrack_assets::Raster, x| {
        assert_eq!(frame.size, [360, 368]);
        frame.rgba[4 * (136 * 360 + x)]
    };
    let near = |frame: &xrack_assets::Raster| red(frame, 124usize);
    let far = |frame: &xrack_assets::Raster| red(frame, 232usize);
    let (wide, before) = render(base)?;
    assert!(near(&wide) < 80 && far(&wide) < 80);
    let shortened = Settings {
        short: true,
        ..base
    };
    let (short, after) = render(shortened)?;
    assert!(near(&short) < 80 && far(&short) > 180);
    assert!(after[0] > before[0]);
    assert_eq!(
        after[1..],
        before[1..],
        "only the shadow projections changed"
    );
    let (single, after_single) = render(Settings {
        cascades: 1,
        ..shortened
    })?;
    assert!(near(&single) < 80 && far(&single) > 180);
    assert_eq!(
        after_single[0] - after[0],
        1,
        "the fill light keeps its physical layer"
    );

    let manual = Settings {
        manual: true,
        ..base
    };
    let (image, written) = render(manual)?;
    assert!(near(&image) < 80 && far(&image) < 100);
    assert!(written[0] > after_single[0]);
    assert_eq!(written[1..], after_single[1..]);
    let (_, snapped) = render(Settings {
        orbit: 0.0001,
        ..manual
    })?;
    assert_eq!(snapped, written, "sub-texel movement with locked texels");
    let unlocked = Settings {
        locked: false,
        ..manual
    };
    let (_, tight) = render(unlocked)?;
    let (_, shifted) = render(Settings {
        orbit: 0.0001,
        ..unlocked
    })?;
    assert!(shifted[0] > tight[0], "unlocked bounds follow the camera");
    assert_eq!(shifted[1..], tight[1..]);

    for (kind, faces) in [("point", 2), ("spot", 1)] {
        let punctual = Settings { kind, ..base };
        let (wide, cached) = render(punctual)?;
        let (limited, updated) = render(Settings {
            short: true,
            ..punctual
        })?;
        assert!(near(&wide) < 80 && near(&limited) > 220, "{kind}");
        assert_eq!(
            updated[0] - cached[0],
            faces,
            "{kind} renders only its remaining shadow faces and preserves the fill map",
        );
        assert_eq!(updated[1..], cached[1..], "{kind}");
    }
    Ok(())
}

#[test]
fn off_axis_clip_bounds_agree_in_raster_culling_picking_and_shadows() -> TestResult {
    use off_axis_camera_ui::OffAxisCameraDemo;
    use xrack_runtime::{Length, Point2D, scene3d::Point3D};

    const NAME: &str = "examples/puzzle3d/off_axis_camera.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("OffAxisCameraDemo")?;
    let app = OffAxisCameraDemo::new();
    let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-3, "{a} != {b}");
    let projection = app.get_projected();
    assert!(projection.inside);
    near(projection.point.x.0, 120.0);
    near(projection.point.y.0, 150.0);
    near(projection.depth, 8.0);
    let round_trip = app.get_unprojected();
    near(round_trip.x, 0.0);
    near(round_trip.y, 0.0);
    near(round_trip.z, 0.0);
    assert_eq!(
        dynamic.get("projected")?,
        Value::ProjectedPoint3D(projection)
    );
    assert_eq!(dynamic.get("unprojected")?, Value::Point3D(round_trip));
    assert_eq!(app.get_picked(), "center");

    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let cursor = Point2D::new(Length(330.0), Length(128.0));
    let mut frame = |shift: [f64; 2], half_width, culling, effects| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing frustum demo")?;
        app.set_horizontal(shift[0]);
        app.set_vertical(shift[1]);
        app.set_half_width(half_width);
        app.set_culling(culling);
        app.set_effects(effects);
        app.set_cursor(cursor);
        for (name, value) in [
            ("horizontal", Value::Float(shift[0])),
            ("vertical", Value::Float(shift[1])),
            ("half-width", Value::Float(half_width)),
            ("culling", Value::Bool(culling)),
            ("effects", Value::Bool(effects)),
            ("cursor", Value::Point2D(cursor)),
        ] {
            dynamic.set(name, value)?;
        }
        let before = renderer.scene_draw_stats();
        let previous_shadows = renderer.scene_shadow_passes();
        let png = aot.render(&mut renderer)?.to_vec();
        let after = renderer.scene_draw_stats();
        assert_eq!(renderer.scene_shadow_passes() > previous_shadows, effects);
        assert_eq!(
            after.occlusion_evaluations - before.occlusion_evaluations,
            u64::from(effects)
        );
        assert!(
            png.as_slice() == interpreted.render(&mut renderer)?,
            "shift {shift:?}, effects {effects}"
        );
        assert_eq!(dynamic.get("picked")?, Value::String(app.get_picked()));
        assert_eq!(
            dynamic.get("projected")?,
            Value::ProjectedPoint3D(app.get_projected())
        );
        let (view, _) = inspect(&aot)?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(scene)) = view.properties.get("model")
        else {
            return Err("missing frustum scene".into());
        };
        Ok((
            xrack_assets::decode_png(&png)?,
            scene.camera("lens", [360.0, 240.0]),
            after.color_instances - before.color_instances,
            renderer.scene_mesh_uploads(),
            renderer.scene_instance_uploads(),
            app.get_picked(),
        ))
    };

    let (centered, _, all, meshes, instances, hit) = frame([0.0; 2], 0.75, false, false)?;
    assert!(hit.is_empty());
    let (culled, _, kept, _, _, _) = frame([0.0; 2], 0.75, true, false)?;
    assert_eq!(culled.rgba, centered.rgba);
    assert_eq!((all, kept), (4, 2));

    let (shifted, lens, kept, same_meshes, same_instances, hit) =
        frame([0.25, 0.125], 0.75, true, false)?;
    assert_eq!(hit, "right");
    assert_eq!(kept, 3);
    assert_eq!((same_meshes, same_instances), (meshes, instances));
    let lens = lens.ok_or("missing shifted camera")?;
    assert_eq!(lens.eye_position(), [0.0, 0.0, 8.0]);
    assert!(lens.project(Point3D::new(7.0, 0.0, 0.0)).inside);
    assert!(!lens.project(Point3D::new(-7.0, 0.0, 0.0)).inside);
    let (corners, center, radius) = lens.frustum_slice(1.0, 4.0);
    for (index, [x, y, z]) in corners.into_iter().enumerate() {
        let p = lens.project(Point3D::new(f64::from(x), f64::from(y), f64::from(z)));
        near(p.point.x.0, if index & 1 == 0 { 0.0 } else { 360.0 });
        near(p.point.y.0, if index & 2 == 0 { 240.0 } else { 0.0 });
        near(p.depth, if index & 4 == 0 { 1.0 } else { 4.0 });
        let distance = (x - center[0]).hypot(y - center[1]).hypot(z - center[2]);
        assert!(distance <= radius + 1e-4);
    }
    let pixel = |raster: &xrack_assets::Raster, x: usize, y: usize| -> [u8; 3] {
        let index = 4 * (y * 360 + x);
        [
            raster.rgba[index],
            raster.rgba[index + 1],
            raster.rgba[index + 2],
        ]
    };
    // The same sky direction follows the geometry's (−60, +30) pixel shift.
    for (x, y) in [(210, 45), (290, 22), (317, 79)] {
        let a = pixel(&centered, x, y);
        let b = pixel(&shifted, x - 60, y + 30);
        assert!(
            a.into_iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 1),
            "{a:?} != {b:?}"
        );
    }
    let (with_effects, ..) = frame([0.25, 0.125], 0.75, true, true)?;
    assert_ne!(with_effects.rgba, shifted.rgba);

    let (invalid, no_lens, draws, _, _, hit) = frame([0.25, 0.125], 0.0, true, false)?;
    assert!(no_lens.is_none());
    assert!(hit.is_empty());
    assert_eq!(draws, 0);
    assert_eq!(pixel(&invalid, 180, 120), [0x17, 0x23, 0x33]);

    let mut app = weak.upgrade().ok_or("missing off-axis camera demo")?;
    app.set_parallel(true);
    dynamic.set("parallel", true.into())?;
    let (unfiltered, parallel, all, _, _, hit) = frame([0.25, 0.125], 0.75, false, false)?;
    assert_eq!(hit, "right");
    let parallel = parallel.ok_or("missing orthographic camera")?;
    assert!(parallel.is_orthographic());
    let (filtered, _, kept, _, _, _) = frame([0.25, 0.125], 0.75, true, false)?;
    assert_eq!(unfiltered.rgba, filtered.rgba);
    assert!(kept < all);
    for z in [0.0, 6.0] {
        let point = Point3D::new(0.0, 0.0, z);
        let projection = parallel.project(point);
        near(projection.point.x.0, 120.0);
        near(projection.point.y.0, 150.0);
        near(projection.depth, 8.0 - z);
        let original = parallel
            .unproject(projection.point, projection.depth)
            .ok_or("missing orthographic inverse")?;
        near(original.x, point.x);
        near(original.y, point.y);
        near(original.z, point.z);
    }
    let (corners, center, radius) = parallel.frustum_slice(1.0, 4.0);
    for (value, expected) in center.into_iter().zip([2.0, 1.0, 5.5]) {
        near(f64::from(value), expected);
    }
    for (index, [x, y, z]) in corners.into_iter().enumerate() {
        let point = parallel.project(Point3D::new(f64::from(x), f64::from(y), f64::from(z)));
        near(point.point.x.0, if index & 1 == 0 { 0.0 } else { 360.0 });
        near(point.point.y.0, if index & 2 == 0 { 240.0 } else { 0.0 });
        near(point.depth, if index & 4 == 0 { 1.0 } else { 4.0 });
        assert!((x - center[0]).hypot(y - center[1]).hypot(z - center[2]) <= radius + 1e-4);
    }
    let (with_effects, ..) = frame([0.25, 0.125], 0.75, true, true)?;
    assert_ne!(with_effects.rgba, filtered.rgba);
    app.set_half_height(0.25);
    dynamic.set("half-height", 0.25.into())?;
    let (zoomed, _, _, same_meshes, _, _) = frame([0.25, 0.125], 0.75, true, false)?;
    assert_eq!(same_meshes, meshes);
    assert_ne!(zoomed.rgba, filtered.rgba);
    let point = app.get_projected();
    near(point.point.x.0, 120.0);
    near(point.point.y.0, 180.0);
    let (invalid, no_lens, draws, _, _, hit) = frame([0.25, 0.125], 0.0, true, false)?;
    assert!(no_lens.is_none());
    assert!(hit.is_empty());
    assert_eq!(draws, 0);
    assert_eq!(pixel(&invalid, 180, 120), [0x17, 0x23, 0x33]);
    Ok(())
}

#[test]
fn local_fog_scatters_punctual_lights_and_reuses_resident_shadow_geometry() -> TestResult {
    use fog_lighting_ui::FogLightingDemo;
    use xrack_runtime::scene3d::Point3D;

    const NAME: &str = "examples/puzzle3d/fog_lighting.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("FogLightingDemo")?;
    let app = FogLightingDemo::new();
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
    let camera = SceneCamera::new(0.0, 0.0, 10.0, [600.0, 356.0]).ok_or("missing camera")?;
    let behind = camera.project(Point3D::new(1.25, 0.0, 0.0)).point;
    let side = camera.project(Point3D::new(1.25, 1.65, 0.0)).point;
    let left = camera.project(Point3D::new(-2.4, 0.0, 0.0)).point;
    let sample = |pixels: &[u8], point: xrack_runtime::Point2D| {
        let x = point.x.0 as usize;
        let y = point.y.0 as usize;
        let sum = (y - 3..y + 4)
            .flat_map(|row| (x - 3..x + 4).map(move |col| (row, col)))
            .map(|(row, col)| u32::from(pixels[4 * (600 * row + col)]))
            .sum::<u32>();
        sum as f32 / 49.0
    };
    let render = |aot: &mut PreviewScene,
                  interpreter: &mut PreviewScene,
                  gpu: &mut Renderer,
                  other_gpu: &mut Renderer|
     -> TestResult<Vec<u8>> {
        let png = aot.render(gpu)?.to_vec();
        assert!(png.as_slice() == interpreter.render(other_gpu)?);
        Ok(xrack_assets::decode_png(&png)?.rgba[..600 * 356 * 4].to_vec())
    };
    let mut app = weak.upgrade().ok_or("missing lit fog demo")?;
    app.set_scattering(false);
    app.set_shadow(false);
    dynamic.set("scattering", Value::Bool(false))?;
    dynamic.set("shadow", Value::Bool(false))?;
    let unlit = render(&mut aot, &mut interpreter, &mut gpu, &mut other_gpu)?;
    let mesh_uploads = gpu.scene_mesh_uploads();
    let instance_uploads = gpu.scene_instance_uploads();
    let draws = gpu.scene_draw_stats().color_draws;

    app.set_scattering(true);
    dynamic.set("scattering", Value::Bool(true))?;
    let beam = render(&mut aot, &mut interpreter, &mut gpu, &mut other_gpu)?;
    assert!(sample(&beam, behind) > sample(&unlit, behind) + 10.0);
    assert!(sample(&beam, left) > sample(&beam, behind));
    assert_eq!(gpu.scene_draw_stats().color_draws - draws, draws);

    app.set_shadow(true);
    dynamic.set("shadow", Value::Bool(true))?;
    let shadowed = render(&mut aot, &mut interpreter, &mut gpu, &mut other_gpu)?;
    let depth_passes = gpu.scene_shadow_passes();
    assert!(depth_passes > 0);
    assert!(sample(&shadowed, behind) + 10.0 < sample(&beam, behind));
    assert!((sample(&shadowed, left) - sample(&beam, left)).abs() < 2.0);
    assert!(sample(&shadowed, side) > sample(&unlit, side));
    assert_eq!(gpu.scene_instance_uploads(), instance_uploads);

    app.set_density(0.28);
    dynamic.set("density", Value::Float(0.28))?;
    let thinner = render(&mut aot, &mut interpreter, &mut gpu, &mut other_gpu)?;
    assert_ne!(sample(&thinner, behind), sample(&shadowed, behind));
    assert_eq!(gpu.scene_shadow_passes(), depth_passes);
    assert_eq!(gpu.scene_mesh_uploads(), mesh_uploads);

    app.set_lamp_y(1.05);
    dynamic.set("lamp-y", Value::Float(1.05))?;
    let moved = render(&mut aot, &mut interpreter, &mut gpu, &mut other_gpu)?;
    assert!(moved != thinner);
    assert!(gpu.scene_shadow_passes() > depth_passes);
    assert_eq!(gpu.scene_instance_uploads(), instance_uploads);

    app.set_shadow(false);
    app.set_light_kind("point".into());
    dynamic.set("shadow", Value::Bool(false))?;
    dynamic.set("light-kind", Value::String("point".into()))?;
    let point = render(&mut aot, &mut interpreter, &mut gpu, &mut other_gpu)?;
    assert!(sample(&point, behind) > sample(&thinner, behind) + 8.0);

    app.set_light_kind("directional".into());
    app.set_lamp_yaw(180.0);
    app.set_samples(1);
    dynamic.set("light-kind", Value::String("directional".into()))?;
    dynamic.set("lamp-yaw", Value::Float(180.0))?;
    dynamic.set("samples", Value::Int(1))?;
    let directional = render(&mut aot, &mut interpreter, &mut gpu, &mut other_gpu)?;
    app.set_samples(16);
    dynamic.set("samples", Value::Int(16))?;
    let many = render(&mut aot, &mut interpreter, &mut gpu, &mut other_gpu)?;
    assert!(
        many.iter()
            .zip(&directional)
            .all(|(&a, &b)| a.abs_diff(b) <= 1)
    );
    app.set_asymmetry(0.6);
    dynamic.set("asymmetry", Value::Float(0.6))?;
    let forward = render(&mut aot, &mut interpreter, &mut gpu, &mut other_gpu)?;
    assert!(sample(&forward, behind) > sample(&directional, behind) + 10.0);
    Ok(())
}

#[test]
fn world_space_fog_noise_moves_with_offset_and_reuses_the_shadow_atlas() -> TestResult {
    use fog_noise_ui::FogNoiseDemo;
    use xrack_runtime::scene3d::Point3D;

    const NAME: &str = "examples/puzzle3d/fog_noise.xr";
    const VIEW_BYTES: usize = 600 * 356 * 4;
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("FogNoiseDemo")?;
    let app = FogNoiseDemo::new();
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
    let render = |aot: &mut PreviewScene,
                  interpreter: &mut PreviewScene,
                  gpu: &mut Renderer,
                  other_gpu: &mut Renderer|
     -> TestResult<Vec<u8>> {
        let png = aot.render(gpu)?.to_vec();
        assert!(png.as_slice() == interpreter.render(other_gpu)?);
        Ok(xrack_assets::decode_png(&png)?.rgba[..VIEW_BYTES].to_vec())
    };
    let pixel = |pixels: &[u8], x: usize, y: usize| -> [u8; 4] {
        let offset = (y * 600 + x) * 4;
        std::array::from_fn(|axis| pixels[offset + axis])
    };
    let camera = SceneCamera::new(0.0, 0.0, 10.0, [600.0, 356.0]).ok_or("camera")?;
    let front = camera.project(Point3D::new(-1.95, -0.43, 3.0)).point;
    let front_pixel = |pixels: &[u8]| pixel(pixels, front.x.0 as usize, front.y.0 as usize);
    let mut app = weak.upgrade().ok_or("missing fog noise scene")?;

    app.set_noise(false);
    app.set_graded(false);
    app.set_lit(false);
    for property in ["noise", "graded", "lit"] {
        dynamic.set(property, Value::Bool(false))?;
    }
    let uniform = render(&mut aot, &mut interpreter, &mut gpu, &mut other_gpu)?;
    let instance_uploads = gpu.scene_instance_uploads();
    let mesh_uploads = gpu.scene_mesh_uploads();
    let draws = gpu.scene_draw_stats().color_draws;

    app.set_noise(true);
    dynamic.set("noise", Value::Bool(true))?;
    let noisy = render(&mut aot, &mut interpreter, &mut gpu, &mut other_gpu)?;
    assert_eq!(front_pixel(&uniform), front_pixel(&noisy));
    assert_eq!(pixel(&uniform, 0, 0), pixel(&noisy, 0, 0));
    let red = |pixels: &[u8]| {
        (112..174)
            .flat_map(|y| (230..370).map(move |x| pixel(pixels, x, y)[0]))
            .collect::<Vec<_>>()
    };
    let variation = |line: &[u8]| {
        line.iter().copied().max().unwrap_or(0) - line.iter().copied().min().unwrap_or(0)
    };
    assert!(variation(&red(&noisy)) > variation(&red(&uniform)) + 12);
    assert_eq!(gpu.scene_draw_stats().color_draws - draws, draws);
    assert_eq!(gpu.scene_instance_uploads(), instance_uploads);
    assert_eq!(gpu.scene_mesh_uploads(), mesh_uploads);

    app.set_drift(0.41);
    dynamic.set("drift", Value::Float(0.41))?;
    let shifted = render(&mut aot, &mut interpreter, &mut gpu, &mut other_gpu)?;
    assert!(shifted != noisy);
    app.set_drift(0.41 + 0.7 * 256.0);
    dynamic.set("drift", Value::Float(0.41 + 0.7 * 256.0))?;
    let wrapped = render(&mut aot, &mut interpreter, &mut gpu, &mut other_gpu)?;
    assert!(
        wrapped
            .iter()
            .zip(&shifted)
            .all(|(&a, &b)| a.abs_diff(b) <= 1)
    );
    app.set_drift(0.41);
    app.set_graded(true);
    app.set_overlap(true);
    dynamic.set("drift", Value::Float(0.41))?;
    dynamic.set("graded", Value::Bool(true))?;
    dynamic.set("overlap", Value::Bool(true))?;
    let layered = render(&mut aot, &mut interpreter, &mut gpu, &mut other_gpu)?;
    app.set_reversed(true);
    dynamic.set("reversed", Value::Bool(true))?;
    let reordered = render(&mut aot, &mut interpreter, &mut gpu, &mut other_gpu)?;
    assert!(
        layered
            .iter()
            .zip(&reordered)
            .all(|(&a, &b)| a.abs_diff(b) <= 1)
    );

    app.set_lit(true);
    dynamic.set("lit", Value::Bool(true))?;
    let lit = render(&mut aot, &mut interpreter, &mut gpu, &mut other_gpu)?;
    assert!(lit != layered);
    let shadow_passes = gpu.scene_shadow_passes();
    assert!(shadow_passes > 0);
    app.set_drift(0.82);
    dynamic.set("drift", Value::Float(0.82))?;
    let moved_light = render(&mut aot, &mut interpreter, &mut gpu, &mut other_gpu)?;
    assert!(moved_light != lit);
    assert_eq!(gpu.scene_shadow_passes(), shadow_passes);
    assert_eq!(gpu.scene_instance_uploads(), instance_uploads);
    let before = gpu.scene_draw_stats();
    assert_eq!(
        moved_light,
        render(&mut aot, &mut interpreter, &mut gpu, &mut other_gpu)?
    );
    assert_eq!(
        gpu.scene_draw_stats().viewport_cache_hits,
        before.viewport_cache_hits + 1
    );

    app.set_density_samples(8);
    dynamic.set("density-samples", Value::Int(8))?;
    let coarse = render(&mut aot, &mut interpreter, &mut gpu, &mut other_gpu)?;
    assert!(coarse != moved_light);
    app.set_density_samples(64);
    dynamic.set("density-samples", Value::Int(64))?;
    let dense = render(&mut aot, &mut interpreter, &mut gpu, &mut other_gpu)?;
    assert!(dense != coarse);
    assert_eq!(gpu.scene_shadow_passes(), shadow_passes);
    Ok(())
}

#[test]
fn per_light_shadow_sampling_reuses_depth_and_filters_across_point_faces() -> TestResult {
    use shadow_filters_ui::ShadowFiltersDemo;

    const SOURCE: &str = "examples/puzzle3d/shadow_filters.xr";
    const STRIDE: usize = 512 * 4;
    const VIEW_END: usize = STRIDE * 304;
    const CENTER: usize = 152 * STRIDE + 256 * 4;
    let module = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&module.module, SOURCE, None)?;
    let dynamic = program.create("ShadowFiltersDemo")?;
    let app = ShadowFiltersDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreter = PreviewScene::new(Box::new(dynamic.clone()));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut app = weak.upgrade().ok_or("missing shadow filters fixture")?;
    let mut draw = || -> TestResult<(Vec<u8>, u64)> {
        let image = aot.render(&mut renderer)?.to_vec();
        assert!(
            image == interpreter.render(&mut renderer)?,
            "backend shadow pixels"
        );
        let frame = xrack_assets::decode_png(&image)?;
        Ok((
            frame.rgba[..VIEW_END].to_vec(),
            renderer.scene_shadow_passes(),
        ))
    };

    for kind in ["directional", "spot", "point"] {
        app.set_light_kind(kind.into());
        dynamic.set("light-kind", Value::String(kind.into()))?;
        app.set_enabled(false);
        dynamic.set("enabled", Value::Bool(false))?;
        let (lit, _) = draw()?;
        app.set_enabled(true);
        dynamic.set("enabled", Value::Bool(true))?;
        app.set_filter_mode("hard".into());
        dynamic.set("filter-mode", Value::String("hard".into()))?;
        let (hard, passes) = draw()?;
        assert!(hard[CENTER].saturating_add(50) < lit[CENTER], "{kind}");

        app.set_strength(0.5);
        dynamic.set("strength", Value::Float(0.5))?;
        let (weaker, reused) = draw()?;
        assert!(
            hard[CENTER].saturating_add(25) < weaker[CENTER]
                && weaker[CENTER].saturating_add(15) < lit[CENTER],
            "{kind} center shadow strength"
        );
        assert_eq!(reused, passes);
        app.set_strength(0.0);
        dynamic.set("strength", Value::Float(0.0))?;
        let (cleared, reused) = draw()?;
        assert!(cleared == lit, "{kind} with zero shadow strength");
        assert_eq!(reused, passes);
        app.set_strength(1.0);
        dynamic.set("strength", Value::Float(1.0))?;

        if kind == "spot" {
            app.set_bias(0.05);
            dynamic.set("bias", Value::Float(0.05))?;
            let (biased, reused) = draw()?;
            assert!(biased != hard, "the spotlight uses its own receiver bias");
            assert_eq!(reused, passes);
            app.set_bias(0.001);
            dynamic.set("bias", Value::Float(0.001))?;
        }

        app.set_filter_mode("bilinear".into());
        dynamic.set("filter-mode", Value::String("bilinear".into()))?;
        let (bilinear, reused) = draw()?;
        assert_eq!(reused, passes);
        app.set_sampling_mode("blue-noise".into());
        dynamic.set("sampling-mode", Value::String("blue-noise".into()))?;
        let (bilinear_noisy, reused) = draw()?;
        assert!(bilinear_noisy == bilinear, "{kind}, bilinear");
        assert_eq!(reused, passes);
        app.set_sampling_mode("fixed".into());
        dynamic.set("sampling-mode", Value::String("fixed".into()))?;

        // Contact hardening is a receiver-only change. Exercise all three
        // projection types, including the cube seam and zero-radius fallback.
        app.set_filter_mode("pcss".into());
        dynamic.set("filter-mode", Value::String("pcss".into()))?;
        let (contact, reused) = draw()?;
        assert_eq!(reused, passes);
        assert!(
            contact != lit && contact != bilinear,
            "{kind} contact shadows"
        );
        app.set_radius(0.);
        dynamic.set("radius", Value::Float(0.))?;
        let (collapsed, reused) = draw()?;
        assert_eq!(passes, reused);
        assert!(collapsed == bilinear, "{kind} PCSS zero radius");
        app.set_radius(10.);
        dynamic.set("radius", Value::Float(10.))?;
        let mut previous = bilinear.clone();
        for mode in ["pcf4", "pcf8", "pcf16", "pcf32", "pcf64"] {
            app.set_filter_mode(mode.into());
            dynamic.set("filter-mode", Value::String(mode.into()))?;
            let (soft, reused) = draw()?;
            assert_eq!(reused, passes, "{kind}, {mode}");
            assert!(soft != previous, "{kind}, {mode} must use its own kernel");
            if mode == "pcf16" {
                assert!(contact != soft, "{kind} must use a variable radius");
            }
            let filtered = hard
                .iter()
                .step_by(4)
                .zip(soft.iter().step_by(4))
                .zip(lit.iter().step_by(4))
                .filter(|&((&dark, &soft), &bright)| {
                    dark.saturating_add(12) < soft && soft.saturating_add(12) < bright
                })
                .count();
            assert!(filtered > 1000, "{kind}, {mode}, {filtered} pixels");
            if kind == "point" && mode == "pcf16" {
                // The two rays lie on opposite sides of the +X/-Z cube seam.
                let [a, b] = [soft[CENTER - 4], soft[CENTER]];
                assert!(a.abs_diff(b) < 8 && a > 70 && b > 70, "{a}, {b}");
            }
            app.set_sampling_mode("blue-noise".into());
            dynamic.set("sampling-mode", Value::String("blue-noise".into()))?;
            let (rotated, reused) = draw()?;
            assert_eq!(reused, passes, "{kind}, {mode}, blue noise");
            assert!(rotated != soft, "{kind}, {mode} must rotate the PCF kernel");
            let (stable, reused) = draw()?;
            assert_eq!(reused, passes);
            assert!(stable == rotated, "{kind}, {mode}, stable rotation");
            app.set_sampling_mode("fixed".into());
            dynamic.set("sampling-mode", Value::String("fixed".into()))?;
            let (restored, reused) = draw()?;
            assert_eq!(reused, passes);
            assert!(restored == soft, "{kind}, {mode}, restored");
            previous = soft;
        }
        app.set_radius(0.0);
        dynamic.set("radius", Value::Float(0.0))?;
        let (zero_radius, reused) = draw()?;
        assert!(zero_radius == bilinear);
        assert_eq!(reused, passes);
        app.set_radius(10.0);
        dynamic.set("radius", Value::Float(10.0))?;

        let (texel_low, reused) = draw()?;
        assert_eq!(reused, passes);
        app.set_world_units(true);
        dynamic.set("world-units", Value::Bool(true))?;
        app.set_world_radius(0.0);
        dynamic.set("world-radius", Value::Float(0.0))?;
        let (world_zero, reused) = draw()?;
        assert_eq!(reused, passes);
        assert!(world_zero == bilinear, "{kind} with zero world radius");
        app.set_world_radius(0.5);
        dynamic.set("world-radius", Value::Float(0.5))?;
        let (world_low, reused) = draw()?;
        assert_eq!(reused, passes);
        assert!(world_low != world_zero, "{kind} uses the world radius");

        app.set_map_size(512);
        dynamic.set("map-size", Value::Int(512))?;
        let (world_high, resized) = draw()?;
        assert!(resized > passes);
        app.set_world_units(false);
        dynamic.set("world-units", Value::Bool(false))?;
        let (texel_high, reused) = draw()?;
        assert_eq!(reused, resized);

        let difference = |a: &[u8], b: &[u8]| -> u64 {
            a.iter()
                .step_by(4)
                .zip(b.iter().step_by(4))
                .map(|(&a, &b)| u64::from(a.abs_diff(b)))
                .sum()
        };
        let texel_change = difference(&texel_low, &texel_high);
        let world_change = difference(&world_low, &world_high);
        assert!(
            world_change * 4 < texel_change * 3,
            "{kind}: changing resolution affected world units by {world_change}, texel units by {texel_change}",
        );
        app.set_map_size(128);
        dynamic.set("map-size", Value::Int(128))?;
    }

    app.set_light_kind("directional".into());
    dynamic.set("light-kind", Value::String("directional".into()))?;
    // The receiver is a flat wall. Moving the caster farther from it
    // widens the band of intermediate intensities until the radius cap.
    let mut edges = Vec::new();
    for gap in [0.52, 0.85, 1.85] {
        app.set_gap(gap);
        dynamic.set("gap", Value::Float(gap))?;
        app.set_filter_mode("pcss".into());
        dynamic.set("filter-mode", Value::String("pcss".into()))?;
        let (contact, passes) = draw()?;
        let edge = |pixels: &[u8]| {
            pixels
                .chunks_exact(4)
                .filter(|p| p[0] > 44 && p[0] < 126)
                .count()
        };
        edges.push(edge(&contact));
        app.set_filter_mode("pcf16".into());
        dynamic.set("filter-mode", Value::String("pcf16".into()))?;
        let (fixed, reused) = draw()?;
        assert_eq!(passes, reused);
        if gap < 0.6 {
            assert!(edge(&contact) < edge(&fixed));
        }
    }
    assert!(
        edges.windows(2).all(|pair| pair[0] < pair[1]),
        "contact edges {edges:?}"
    );
    app.set_gap(0.85);
    dynamic.set("gap", Value::Float(0.85))?;
    app.set_filter_mode("pcss".into());
    dynamic.set("filter-mode", Value::String("pcss".into()))?;
    app.set_cascades(3);
    dynamic.set("cascades", Value::Int(3))?;
    app.set_fill_light(true);
    dynamic.set("fill-light", Value::Bool(true))?;
    app.set_world_units(true);
    dynamic.set("world-units", Value::Bool(true))?;
    let (both, passes) = draw()?;
    app.set_strength(0.0);
    dynamic.set("strength", Value::Float(0.0))?;
    let (key_unshadowed, reused) = draw()?;
    assert_eq!(reused, passes);
    let mut changed = 0;
    for (before, after) in both
        .as_chunks::<4>()
        .0
        .iter()
        .zip(key_unshadowed.as_chunks::<4>().0)
    {
        changed += usize::from(after[0] > before[0].saturating_add(8));
        assert_eq!(before[1], after[1], "the green fill light stays shadowed");
    }
    assert!(
        changed > 20,
        "the red key light changes in cascaded shadows"
    );
    Ok(())
}

#[test]
fn instance_shadow_envelopes_fit_once_and_preserve_offscreen_casters() -> TestResult {
    use instance_shadow_bounds_ui::InstanceShadowBoundsDemo;

    const NAME: &str = "examples/puzzle3d/instance_shadow_bounds.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let dynamic = xrack_interpreter::Program::from_module(&preview.module)?
        .create("InstanceShadowBoundsDemo")?;
    let generated = InstanceShadowBoundsDemo::new();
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
        pixels: Vec<u8>,
        fits: u64,
        passes: u64,
        x: f64,
    }

    let mut render =
        |light: &str, cascades, shadows, bounded, envelope, shift| -> TestResult<Frame> {
            let mut app = weak.upgrade().ok_or("missing shadow bounds demo")?;
            app.set_light_kind(light.into());
            app.set_cascades(cascades);
            app.set_shadows(shadows);
            app.set_bounded(bounded);
            app.set_envelope(envelope);
            app.set_shift(shift);
            for (name, value) in [
                ("light-kind", Value::String(light.into())),
                ("cascades", Value::Int(cascades)),
                ("shadows", Value::Bool(shadows)),
                ("bounded", Value::Bool(bounded)),
                ("envelope", Value::Float(envelope)),
                ("shift", Value::Float(shift)),
            ] {
                dynamic.set(name, value)?;
            }
            let before = gpu.scene_draw_stats();
            let previous_shadows = gpu.scene_shadow_passes();
            let png = aot.render(&mut gpu)?.to_vec();
            assert_eq!(png.as_slice(), interpreted.render(&mut preview_gpu)?);
            let after = gpu.scene_draw_stats();
            assert_eq!(
                after.color_instances - before.color_instances,
                1,
                "the wall is the only visible mesh"
            );
            assert_eq!(app.get_picked(), "wall");
            assert_eq!(dynamic.get("picked")?, Value::String(app.get_picked()));
            let first = app.get_first();
            assert!(first.valid && first.instance_index == 0);
            assert_eq!(dynamic.get("first")?, Value::Instance3D(first.clone()));
            let raster = xrack_assets::decode_png(&png)?;
            assert_eq!(raster.size, [400, 286]);
            Ok(Frame {
                pixels: raster.rgba[..400 * 240 * 4].to_vec(),
                fits: after.shadow_fit_bounds - before.shadow_fit_bounds,
                passes: gpu.scene_shadow_passes() - previous_shadows,
                x: first.origin.x,
            })
        };
    let dark_pixels = |lit: &Frame, shadow: &Frame| {
        lit.pixels
            .chunks_exact(4)
            .zip(shadow.pixels.chunks_exact(4))
            .filter(|(lit, dark)| lit[0].saturating_sub(dark[0]) >= 8)
            .count()
    };
    for (light, cascades) in [
        ("directional", 1),
        ("directional", 3),
        ("point", 1),
        ("spot", 1),
    ] {
        let lit = render(light, cascades, false, false, 5.0, 0.0)?;
        assert_eq!((lit.fits, lit.passes), (0, 0));
        let automatic = render(light, cascades, true, false, 5.0, 0.0)?;
        let bounded = render(light, cascades, true, true, 5.0, 0.0)?;
        assert_eq!(
            (automatic.fits, bounded.fits),
            (129, 2),
            "{light} {cascades}"
        );
        assert!(automatic.passes > 0 && bounded.passes > 0);
        assert!(
            dark_pixels(&lit, &automatic) > 40,
            "automatic {light} {cascades}"
        );
        assert!(
            dark_pixels(&lit, &bounded) > 40,
            "bounded {light} {cascades}"
        );

        let warm = render(light, cascades, true, true, 5.0, 0.0)?;
        assert_eq!((warm.fits, warm.passes), (0, 0));
        assert_eq!(warm.pixels, bounded.pixels);
        let invalid = render(light, cascades, true, true, 2.0, 0.0)?;
        assert_eq!(invalid.pixels, automatic.pixels);
        let widened = render(light, cascades, true, true, 6.0, 0.0)?;
        assert_eq!(
            widened.fits, 2,
            "changing the envelope invalidates the shadow fit"
        );
        assert!(widened.passes > 0);
    }
    let origin = render("directional", 1, true, true, 5.0, 0.0)?;
    let shifted = render("directional", 1, true, true, 5.0, 0.4)?;
    assert!((shifted.x - origin.x - 0.4).abs() < 1e-5);
    assert_eq!(shifted.fits, 2);
    assert_ne!(shifted.pixels, origin.pixels);
    Ok(())
}

#[test]
fn programmable_vertex_displacement_moves_color_shadows_and_motion_into_view() -> TestResult {
    use vertex_program_ui::VertexProgramDemo;

    const NAME: &str = "examples/puzzle3d/vertex_program.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, inputs) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    assert!(
        inputs
            .iter()
            .any(|path| path.ends_with("effects/vertex_program.wgsl"))
    );
    let dynamic = program.create("VertexProgramDemo")?;
    let app = VertexProgramDemo::new();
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
    let mut draw = || -> TestResult<(xrack_assets::Raster, [u64; 5])> {
        let png = aot.render_animated(&mut gpu)?;
        assert!(png == interpreted.render_animated(&mut preview_gpu)?);
        let work = |gpu: &Renderer| {
            let stats = gpu.scene_draw_stats();
            [
                stats.custom_material_pipeline_builds,
                stats.mesh_vertex_bytes_uploaded,
                gpu.scene_shadow_passes(),
                stats.motion_vector_draws,
                stats.temporal_reprojections,
            ]
        };
        assert_eq!(work(&gpu), work(&preview_gpu));
        Ok((xrack_assets::decode_png(png)?, work(&gpu)))
    };
    let pixel = |image: &xrack_assets::Raster, x: usize, y: usize| -> [u8; 3] {
        let start = 4 * (y * image.size[0] as usize + x);
        std::array::from_fn(|channel| image.rgba[start + channel])
    };
    let red = |rgb: [u8; 3]| rgb[0] > rgb[1].saturating_add(100);
    let mut app = weak.upgrade().ok_or("missing vertex program demo")?;
    let (initial, before) = draw()?;
    assert!(red(pixel(&initial, 188, 160)));
    assert!(!red(pixel(&initial, 380, 160)));
    assert!(before[2] > 0 && before[3] > 0, "{before:?}");

    app.set_travel(-2.4);
    dynamic.set("travel", Value::Float(-2.4))?;
    let (moved, after) = draw()?;
    assert!(!red(pixel(&moved, 188, 160)));
    assert!(red(pixel(&moved, 380, 160)));
    let shadow_pixels = (40..280)
        .flat_map(|y| (50..470).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let previous = pixel(&initial, x, y);
            let current = pixel(&moved, x, y);
            !red(previous) && !red(current) && previous[2].abs_diff(current[2]) > 20
        })
        .count();
    assert!(shadow_pixels > 200, "{shadow_pixels} changed shadow pixels");
    assert_eq!(
        &before[..2],
        &after[..2],
        "reuse pipelines and vertex buffers"
    );
    assert!(after[2] > before[2] && after[3] > before[3] && after[4] > before[4]);

    app.set_travel(-60.0);
    dynamic.set("travel", Value::Float(-60.0))?;
    let (clamped, _) = draw()?;
    // The displacement bound is six local units. The clamped mesh centers
    // at x = -2.1, still inside the viewport.
    assert!(red(pixel(&clamped, 92, 160)));
    Ok(())
}

#[test]
fn programmable_material_lighting_preserves_attenuation_shadows_and_pipeline_reuse() -> TestResult {
    use material_lighting_ui::MaterialLightingDemo;

    const NAME: &str = "examples/puzzle3d/material_lighting.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, inputs) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    assert!(
        inputs
            .iter()
            .any(|path| path.ends_with("effects/material_lighting.wgsl")),
        "{inputs:?}",
    );
    let dynamic = program.create("MaterialLightingDemo")?;
    let app = MaterialLightingDemo::new();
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
    let mut draw = || -> TestResult<([[u8; 3]; 2], [u64; 3])> {
        let png = aot.render(&mut gpu)?;
        assert!(png == interpreter.render(&mut preview_gpu)?);
        let work = |gpu: &Renderer| {
            let stats = gpu.scene_draw_stats();
            [
                stats.custom_material_pipeline_builds,
                stats.mesh_vertex_bytes_uploaded,
                gpu.scene_shadow_passes(),
            ]
        };
        assert_eq!(work(&gpu), work(&preview_gpu));
        let raster = xrack_assets::decode_png(png)?;
        let pixels = [169, 351].map(|x| {
            let start = (135 * 520 + x) * 4;
            std::array::from_fn(|channel| raster.rgba[start + channel])
        });
        Ok((pixels, work(&gpu)))
    };
    let mut app = weak.upgrade().ok_or("missing lighting demo")?;
    let mut set_kind = |kind| -> TestResult {
        app.set_light_kind(kind);
        dynamic.set("light-kind", Value::Int(kind))?;
        Ok(())
    };

    let (directional, initial) = draw()?;
    assert!(
        directional[0][0] > directional[0][1].saturating_add(90),
        "{directional:?}"
    );
    assert_eq!(initial[0], 1);
    set_kind(1)?;
    let (point, reuse) = draw()?;
    assert!(point[0][1] > point[0][2].saturating_add(80), "{point:?}");
    assert_eq!(reuse, initial);
    set_kind(2)?;
    let (spot, reuse) = draw()?;
    assert!(spot[0][2] > spot[0][1].saturating_add(80), "{spot:?}");
    assert_eq!(reuse, initial);
    set_kind(3)?;
    let (ambient, reuse) = draw()?;
    assert!(
        ambient[0][1] > ambient[0][2].saturating_add(50),
        "{ambient:?}"
    );
    assert_eq!(reuse, initial);

    set_kind(1)?;
    app.set_point_range(1.0);
    dynamic.set("point-range", Value::Float(1.0))?;
    let (outside, reuse) = draw()?;
    assert!(
        outside[0][1].saturating_add(120) < point[0][1],
        "{outside:?}"
    );
    assert_eq!(reuse, initial);
    app.set_light_kind(0);
    dynamic.set("light-kind", Value::Int(0))?;
    app.set_specular_gain(1.0);
    dynamic.set("specular-gain", Value::Float(1.0))?;
    let (highlight, reuse) = draw()?;
    assert!(
        highlight[0][2] > directional[0][2].saturating_add(90),
        "{highlight:?}"
    );
    assert_eq!(highlight[1], directional[1]);
    assert_eq!(reuse, initial);

    app.set_shadows(true);
    dynamic.set("shadows", Value::Bool(true))?;
    let (shadowed, shadow_work) = draw()?;
    assert!(
        shadowed[0][0].saturating_add(140) < highlight[0][0],
        "{shadowed:?}"
    );
    assert_eq!(shadowed[1], directional[1]);
    assert!(shadow_work[2] > 0);

    app.set_shadows(false);
    app.set_specular_gain(0.0);
    app.set_amount(0.0);
    dynamic.set("shadows", Value::Bool(false))?;
    dynamic.set("specular-gain", Value::Float(0.0))?;
    dynamic.set("amount", Value::Float(0.0))?;
    let (identity, _) = draw()?;
    app.set_programmable(false);
    dynamic.set("programmable", Value::Bool(false))?;
    let (stock, _) = draw()?;
    assert_eq!(identity, stock);
    Ok(())
}
