use crate::*;

#[test]
fn particle_budget_limits_submission_and_reports_only_new_viewport_work() -> TestResult {
    use particle_affectors_ui::ParticleBudgetDemo;
    use xrack_runtime::RenderStats3D;

    fn exercise(
        scene: &mut PreviewScene,
        renderer: &mut Renderer,
        mut set: impl FnMut([i64; 3], i64, f64) -> TestResult,
        read: impl Fn() -> TestResult<(RenderStats3D, i64, i64)>,
    ) -> TestResult<Vec<Vec<u8>>> {
        let mut images = Vec::new();
        for (index, (limits, time, counts, retained)) in [
            ([12, 4096, 4096], 0.7, [8, 4], false),
            ([5, 4096, 4096], 0.7, [5, 0], false),
            ([5, 4096, 4096], 0.7, [0, 0], true),
            ([-1, 4096, 4096], 0.7, [0, 0], false),
            ([-1, 4096, 4096], 1.1, [0, 0], true),
            ([i64::MAX, i64::MAX, 4096], 0.7, [8, 8], false),
            ([i64::MAX, i64::MAX, 4096], 3.0, [0, 0], false),
            ([12, 4, 4096], 0.7, [4, 8], false),
            ([12, 0, 2], 0.7, [0, 2], false),
            ([12, -1, 0], 0.7, [0, 0], false),
            ([12, 0, -1], 1.1, [0, 0], true),
            ([12, 4096, 4096], 0.7, [8, 4], false),
        ]
        .into_iter()
        .enumerate()
        {
            let ticket = 10 + index as i64;
            let budget = limits[0].clamp(0, 8192);
            let [sprites, models] = counts;
            let candidates = sprites + models;
            set(limits, ticket, time)?;
            let before = renderer.scene_draw_stats().particle_model_instances;
            let image = xrack_assets::decode_png(scene.render(renderer)?)?;
            let (stats, candidates_in_xr, submitted_in_xr) = read()?;
            assert!(stats.valid);
            assert_eq!(stats.revision, ticket);
            assert_eq!(
                stats.work == "retained",
                retained,
                "step {index}: {stats:?}"
            );
            assert_eq!(
                [
                    stats.particle_budget,
                    stats.particle_candidates,
                    stats.particle_submitted
                ],
                [budget, candidates, candidates],
            );
            assert_eq!([candidates_in_xr, submitted_in_xr], [candidates; 2]);
            assert_eq!(stats.sprites, sprites);
            assert_eq!(
                renderer.scene_draw_stats().particle_model_instances - before,
                models as u64,
            );
            if candidates == 0 {
                assert_eq!(stats.particle_prepare_micros, 0);
            }
            let report = renderer.viewport_statistics().ok_or("missing 3D stats")?;
            let work = report
                .views
                .iter()
                .find(|view| view.id.as_deref() == Some("view"))
                .and_then(|view| view.particles.as_ref())
                .ok_or("missing particle work")?;
            assert_eq!(
                [work.budget, work.candidates, work.submitted].map(i64::from),
                [budget, candidates, candidates],
            );
            for (index, emitter) in work.emitters.iter().enumerate() {
                assert_eq!(emitter.id.as_ref(), ["sparks", "boxes"][index]);
                assert_eq!(i64::from(emitter.limit), limits[index + 1].clamp(0, 4096));
                assert_eq!(i64::from(emitter.candidates), counts[index]);
            }
            assert_eq!(work.emitters.len(), 2);
            let viewport_bytes = image.size[0] as usize * 222 * 4;
            images.push(image.rgba[..viewport_bytes].to_vec());
        }
        assert_ne!(
            images[0], images[1],
            "the model particles fit only the larger budget"
        );
        assert_eq!(images[1], images[2], "sampling reused pixels");
        assert_eq!(
            images[3], images[4],
            "disabled particles reused pixels while time changed"
        );
        assert_eq!(images[9], images[10], "disabled emitters reused the output");
        assert_eq!(
            images[0], images[11],
            "rewinding restored the same particles"
        );
        Ok(images)
    }

    const NAME: &str = "examples/puzzle3d/particle_affectors.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ParticleBudgetDemo")?;
    let app = ParticleBudgetDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(xrack_renderer_wgpu::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    // Keep the same adapter while giving each backend a cold viewport cache.
    let mut aot_renderer = Renderer::with_device(device.clone())?;
    let mut interpreter_renderer = Renderer::with_device(device)?;
    aot_renderer.set_viewport_statistics_enabled(true);
    interpreter_renderer.set_viewport_statistics_enabled(true);
    let aot_images = exercise(
        &mut aot,
        &mut aot_renderer,
        |[limit, sparks, models], ticket, time| {
            let mut app = weak.upgrade().ok_or("missing ParticleBudgetDemo")?;
            app.set_limit(limit);
            app.set_spark_limit(sparks);
            app.set_model_limit(models);
            app.set_ticket(ticket);
            app.set_time(time);
            Ok(())
        },
        || {
            let app = weak.upgrade().ok_or("missing ParticleBudgetDemo")?;
            Ok((
                app.get_sample(),
                app.get_candidate_count(),
                app.get_submitted_count(),
            ))
        },
    )?;
    let interpreted_images = exercise(
        &mut interpreted,
        &mut interpreter_renderer,
        |[limit, sparks, models], ticket, time| {
            dynamic.set("limit", limit.into())?;
            dynamic.set("spark-limit", sparks.into())?;
            dynamic.set("model-limit", models.into())?;
            dynamic.set("ticket", ticket.into())?;
            dynamic.set("time", time.into())?;
            Ok(())
        },
        || match (
            dynamic.get("sample")?,
            dynamic.get("candidate-count")?,
            dynamic.get("submitted-count")?,
        ) {
            (Value::RenderStats3D(stats), Value::Int(candidates), Value::Int(submitted)) => {
                Ok((stats, candidates, submitted))
            }
            _ => Err("invalid interpreted particle statistics".into()),
        },
    )?;
    assert_eq!(aot_images, interpreted_images);
    Ok(())
}

#[test]
fn sprite_pivots_and_world_ribbons_match_in_both_backends() -> TestResult {
    use sprite_particles_ui::ParticlePivotDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const NAME: &str = "examples/puzzle3d/sprite_particles.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ParticlePivotDemo")?;
    let app = ParticlePivotDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreter = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut app = weak.upgrade().ok_or("missing particle pivot demo")?;
    struct Frame {
        scene: Vec<u8>,
        cyan: usize,
        amber: usize,
        centroid: [f64; 2],
        draws: u64,
        instances: u64,
        paths: u64,
    }
    let mut render = |app: &ParticlePivotDemo| -> TestResult<Frame> {
        for (name, value) in [
            ("offset-x", Value::Float(app.get_offset_x())),
            ("offset-y", Value::Float(app.get_offset_y())),
            ("roll", Value::Float(app.get_roll())),
            ("tilt", Value::Float(app.get_tilt())),
            ("camera-angle", Value::Float(app.get_camera_angle())),
            ("time", Value::Float(app.get_time())),
            ("spin", Value::Float(app.get_spin())),
            ("billboard", Value::Bool(app.get_billboard())),
            ("ribbons", Value::Bool(app.get_ribbons())),
            ("resample", Value::Bool(app.get_resample())),
            ("comparison", Value::Bool(app.get_comparison())),
            ("textured", Value::Bool(app.get_textured())),
            ("alignment", Value::String(app.get_alignment())),
            ("transparency", Value::String(app.get_transparency())),
        ] {
            dynamic.set(name, value)?;
        }
        let before = gpu.scene_draw_stats();
        let png = aot.render(&mut gpu)?.to_vec();
        assert_eq!(png, interpreter.render(&mut other)?);
        let after = gpu.scene_draw_stats();
        assert_eq!(after, other.scene_draw_stats());
        let mut image = xrack_assets::decode_png(&png)?;
        assert_eq!(image.size, [624, 416]);
        image.rgba.truncate(624 * 300 * 4);
        let mut centroid = [0.0, 0.0];
        let mut cyan = 0;
        let mut amber = 0;
        for (index, [r, g, b, _]) in image.rgba.as_chunks::<4>().0.iter().copied().enumerate() {
            if r < 85 && g > 100 && b > 150 {
                cyan += 1;
                centroid[0] += (index % 624) as f64;
                centroid[1] += (index / 624) as f64;
            }
            amber += usize::from(r > 146 && r.saturating_sub(b) > 55);
        }
        Ok(Frame {
            scene: image.rgba,
            cyan,
            amber,
            centroid: centroid.map(|coordinate| coordinate / cyan.max(1) as f64),
            draws: after.particle_draws - before.particle_draws,
            instances: after.particle_instances - before.particle_instances,
            paths: after.particle_trail_dispatches - before.particle_trail_dispatches,
        })
    };

    for billboard in [true, false] {
        app.set_billboard(billboard);
        app.set_roll(0.0);
        app.set_offset_y(0.0);
        app.set_offset_x(0.0);
        let centered = render(&app)?;
        assert!(centered.cyan > 2_000);
        app.set_offset_x(0.5);
        let right = render(&app)?;
        assert_eq!(
            (right.cyan, right.draws, right.paths),
            (centered.cyan, 1, 0)
        );
        assert!((right.centroid[0] - centered.centroid[0] - 45.0).abs() < 0.1);
        app.set_roll(90.0);
        let above = render(&app)?;
        assert!((above.centroid[1] - centered.centroid[1] + 45.0).abs() < 0.1);
        assert!((above.centroid[0] - centered.centroid[0]).abs() < 0.1);
        app.set_roll(0.0);
        app.set_offset_x(0.0);
        app.set_offset_y(-0.5);
        let below = render(&app)?;
        assert!((below.centroid[1] - centered.centroid[1] - 45.0).abs() < 0.1);
    }

    app.set_ribbons(true);
    app.set_billboard(false);
    let world = render(&app)?;
    assert!((world.cyan > 3_000) && world.paths == 0);
    app.set_camera_angle(90.0);
    assert_eq!(render(&app)?.cyan, 0);
    app.set_billboard(true);
    assert_eq!(render(&app)?.cyan, world.cyan);

    app.set_camera_angle(0.0);
    app.set_billboard(false);
    app.set_alignment("start-velocity".into());
    for resample in [false, true] {
        app.set_resample(resample);
        app.set_roll(0.0);
        let face = render(&app)?;
        assert!(face.cyan > 2_000);
        assert_eq!(face.paths, u64::from(resample));
        app.set_roll(90.0);
        assert_eq!(render(&app)?.cyan, 0);
    }
    app.set_spin(90.0);
    let twisted = render(&app)?;
    assert!(twisted.cyan > 500);
    app.set_time(1.1);
    assert_ne!(render(&app)?.scene, twisted.scene);
    app.set_time(0.8);
    assert_eq!(render(&app)?.scene, twisted.scene);

    app.set_alignment("none".into());
    app.set_roll(0.0);
    app.set_spin(0.0);
    app.set_camera_angle(90.0);
    app.set_comparison(true);
    let mixed = render(&app)?;
    assert_eq!(
        (mixed.cyan, mixed.draws, mixed.instances, mixed.paths),
        (0, 1, 2, 1)
    );
    assert!(mixed.amber > 1_000);

    app.set_comparison(false);
    app.set_camera_angle(0.0);
    app.set_textured(true);
    for mode in ["sorted", "weighted", "linked-list"] {
        app.set_transparency(mode.into());
        let face = render(&app)?;
        assert_eq!((face.draws, face.paths), (1, 1));
        assert!(
            face.scene
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|pixel| pixel[0] > 120)
                .count()
                > 150,
            "{mode}"
        );
    }
    Ok(())
}

#[test]
fn soft_particles_share_scene_depth_and_preserve_occlusion_in_both_backends() -> TestResult {
    use sprite_particles_ui::SoftParticlesDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const NAME: &str = "examples/puzzle3d/sprite_particles.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("SoftParticlesDemo")?;
    let app = SoftParticlesDemo::new();
    let weak = app.as_weak();
    let mut generated = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut app = weak.upgrade().ok_or("missing soft particles demo")?;
    #[derive(Debug)]
    struct Frame {
        overlap: [u8; 3],
        outside: [u8; 3],
        snapshots: u64,
        draws: u64,
        inline: u64,
        composites: u64,
    }
    let mut frame = |app: &mut SoftParticlesDemo, gap: f64, fade: f64| -> TestResult<Frame> {
        app.set_gap(gap);
        app.set_fade_distance(fade);
        for (name, value) in [
            ("gap", Value::Float(gap)),
            ("fade-distance", Value::Float(fade)),
            ("contact-radius", Value::Float(app.get_contact_radius())),
            ("restitution", Value::Float(app.get_restitution())),
            ("density", Value::Float(app.get_density())),
            ("motion-z", Value::Float(app.get_motion_z())),
            ("surface", Value::Bool(app.get_surface())),
            ("ribbons", Value::Bool(app.get_ribbons())),
            ("msaa", Value::Bool(app.get_msaa())),
            ("reversed", Value::Bool(app.get_reversed())),
            ("inline", Value::Bool(app.get_inline())),
            ("textured", Value::Bool(app.get_textured())),
            ("comparison", Value::Bool(app.get_comparison())),
            ("projection-kind", Value::String(app.get_projection_kind())),
            ("transparency", Value::String(app.get_transparency())),
            ("blend", Value::String(app.get_blend())),
        ] {
            dynamic.set(name, value)?;
        }
        let before = gpu.scene_draw_stats();
        let png = generated.render(&mut gpu)?.to_vec();
        assert_eq!(png, interpreted.render(&mut other)?);
        let after = gpu.scene_draw_stats();
        assert_eq!(after, other.scene_draw_stats());
        let image = xrack_assets::decode_png(&png)?;
        assert_eq!(image.size, [624, 412]);
        let pixel = |x: usize, y: usize| -> [u8; 3] {
            let i = (y * 624 + x) * 4;
            [image.rgba[i], image.rgba[i + 1], image.rgba[i + 2]]
        };
        // The atlas has a transparent center, so pick a colored mark on each shape.
        let overlap = match (app.get_textured(), app.get_ribbons()) {
            (true, true) => pixel(312, 142),
            (true, false) => pixel(306, 158),
            _ => pixel(312, 158),
        };
        Ok(Frame {
            overlap,
            outside: pixel(343, 158),
            snapshots: after.particle_depth_captures - before.particle_depth_captures,
            draws: after.particle_draws - before.particle_draws,
            inline: after.viewport_inline_renders - before.viewport_inline_renders,
            composites: after.viewport_texture_composites - before.viewport_texture_composites,
        })
    };
    let difference = |a: [u8; 3], b: [u8; 3]| -> u32 {
        a.into_iter()
            .zip(b)
            .map(|(x, y)| u32::from(x.abs_diff(y)))
            .sum()
    };
    #[derive(Clone, Copy, Debug)]
    struct Mode {
        transparency: &'static str,
        projection: &'static str,
        blend: &'static str,
        reversed: bool,
        msaa: bool,
        request_inline: bool,
        textured: bool,
        ribbons: bool,
    }
    let sorted = Mode {
        transparency: "sorted",
        projection: "orthographic",
        blend: "source-over",
        reversed: false,
        msaa: false,
        request_inline: false,
        textured: false,
        ribbons: false,
    };
    let weighted = Mode {
        transparency: "weighted",
        msaa: true,
        ..sorted
    };
    for mode in [
        sorted,
        Mode {
            projection: "perspective",
            reversed: true,
            msaa: true,
            ..sorted
        },
        Mode {
            projection: "custom",
            reversed: true,
            ..sorted
        },
        weighted,
        Mode {
            transparency: "linked-list",
            reversed: true,
            ..weighted
        },
        Mode {
            blend: "additive",
            ..weighted
        },
        Mode {
            request_inline: true,
            ..sorted
        },
        Mode {
            textured: true,
            ..sorted
        },
        Mode {
            ribbons: true,
            ..sorted
        },
        Mode {
            textured: true,
            ribbons: true,
            ..sorted
        },
    ] {
        let mixed = mode.blend == "additive";
        app.set_transparency(mode.transparency.into());
        app.set_projection_kind(mode.projection.into());
        app.set_reversed(mode.reversed);
        app.set_msaa(mode.msaa);
        app.set_inline(mode.request_inline);
        app.set_textured(mode.textured);
        app.set_ribbons(mode.ribbons);
        app.set_blend(mode.blend.into());
        app.set_comparison(mixed);
        let hard = frame(&mut app, 0.18, 0.0)?;
        let soft = frame(&mut app, 0.18, 0.8)?;
        let hidden = frame(&mut app, -0.1, 0.8)?;
        assert_eq!(hidden.overlap, frame(&mut app, -0.1, 0.0)?.overlap);
        let hard_distance = difference(hard.overlap, hidden.overlap);
        let soft_distance = difference(soft.overlap, hidden.overlap);
        assert!(
            hard_distance > 40 && 2 * soft_distance < hard_distance,
            "{mode:?}: {hard:?}, {soft:?}, {hidden:?}"
        );
        assert_eq!(soft.outside, hard.outside);
        assert_eq!(
            (hard.snapshots, soft.snapshots, soft.draws),
            (0, 1, 1 + u64::from(mixed))
        );
        if mode.request_inline {
            assert_eq!((soft.inline, soft.composites), (0, 1));
        }
    }
    app.set_textured(false);
    app.set_ribbons(false);
    let hidden = frame(&mut app, -0.1, 0.8)?.overlap;
    let faded = difference(frame(&mut app, 0.18, 0.8)?.overlap, hidden);
    let halfway = difference(frame(&mut app, 0.4, 0.8)?.overlap, hidden);
    let full = frame(&mut app, 0.9, 0.8)?.overlap;
    assert_eq!(full, frame(&mut app, 0.9, 0.0)?.overlap);
    assert!(faded < halfway && halfway < difference(full, hidden));

    app.set_comparison(true);
    let combined = frame(&mut app, 0.18, 0.8)?;
    assert_eq!((combined.snapshots, combined.draws), (1, 1));
    app.set_surface(false);
    let empty = frame(&mut app, 0.18, 0.8)?;
    assert_eq!((empty.snapshots, empty.draws), (0, 1));
    assert_eq!(empty.overlap, frame(&mut app, 0.18, 0.0)?.overlap);
    app.set_comparison(false);
    app.set_surface(true);
    app.set_motion_z(-2.);
    // A particle born 0.9 m in front of the panel would cross it by
    // 0.3 m at 0.6 s. Resting and rebounding trajectories differ by
    // 0.42 m. A particle born behind the wall must remain occluded.
    for (ribbons, reversed, msaa) in [
        (false, false, false),
        (false, true, true),
        (true, false, true),
    ] {
        app.set_ribbons(ribbons);
        app.set_reversed(reversed);
        app.set_msaa(msaa);
        app.set_contact_radius(0.);
        let through = frame(&mut app, 0.9, 0.)?;
        assert_eq!(through.snapshots, 0);
        app.set_contact_radius(0.12);
        app.set_restitution(0.);
        let rest = frame(&mut app, 0.9, 0.65)?;
        app.set_restitution(1.);
        let bounce = frame(&mut app, 0.9, 0.65)?;
        let solid = frame(&mut app, 0.9, 0.)?;
        assert_eq!(
            (rest.snapshots, bounce.snapshots, solid.snapshots),
            (1, 1, 1)
        );
        assert!(
            difference(bounce.overlap, through.overlap)
                > difference(rest.overlap, through.overlap) + 20,
            "ribbon={ribbons} reversed={reversed}: {through:?} {rest:?} {bounce:?}"
        );
        if !ribbons {
            assert_eq!(frame(&mut app, -0.1, 0.)?.overlap, through.overlap);
            assert_eq!(bounce.outside, through.outside);
        }
    }
    app.set_contact_radius(0.);
    app.set_motion_z(0.);
    app.set_ribbons(false);
    app.set_density(0.2);
    let haze = frame(&mut app, 0.5, 0.)?;
    app.set_density(2.);
    let cloud = frame(&mut app, 0.5, 0.)?;
    assert!(cloud.overlap[0] > haze.overlap[0] + 20);
    assert_eq!(frame(&mut app, 0.5, 0.)?.outside, cloud.outside);
    assert_eq!((cloud.draws, cloud.snapshots), (1, 0));
    Ok(())
}

#[test]
fn trail_mapping_tracks_world_distance_and_clips_gpu_paths_in_both_backends() -> TestResult {
    use particle_trails_ui::TrailMappingDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const NAME: &str = "examples/puzzle3d/particle_trails.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("TrailMappingDemo")?;
    let app = TrailMappingDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreter = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut app = weak.upgrade().ok_or("missing trail mapping demo")?;

    struct Frame {
        scene: Vec<u8>,
        dispatches: u64,
        allocations: u64,
        draws: u64,
        sorts: u64,
    }
    let mut render = |app: &mut TrailMappingDemo| -> TestResult<Frame> {
        for (name, value) in [
            ("time", Value::Float(app.get_time())),
            ("history", Value::Float(app.get_history())),
            ("speed", Value::Float(app.get_speed())),
            ("repeats", Value::Float(app.get_repeats())),
            ("path-limit", Value::Float(app.get_path_limit())),
            ("variation", Value::Float(app.get_variation())),
            ("spacing", Value::Float(app.get_spacing())),
            ("segment-scale", Value::Float(app.get_segment_scale())),
            ("segment-fade", Value::Float(app.get_segment_fade())),
            ("seed", Value::Int(app.get_seed())),
            ("segments", Value::Int(app.get_segments())),
            ("population", Value::Int(app.get_population())),
            ("atlas-frame", Value::Int(app.get_atlas_frame())),
            ("curved", Value::Bool(app.get_curved())),
            ("affected", Value::Bool(app.get_affected())),
            ("textured", Value::Bool(app.get_textured())),
            ("mapping", Value::String(app.get_mapping())),
            ("transparency", Value::String(app.get_transparency())),
        ] {
            dynamic.set(name, value)?;
        }
        let before = gpu.scene_draw_stats();
        let png = aot.render(&mut gpu)?.to_vec();
        assert_eq!(png, interpreter.render(&mut other)?);
        let after = gpu.scene_draw_stats();
        assert_eq!(after, other.scene_draw_stats());
        let mut image = xrack_assets::decode_png(&png)?;
        assert_eq!(image.size, [600, 410]);
        image.rgba.truncate(600 * 300 * 4);
        Ok(Frame {
            scene: image.rgba,
            dispatches: after.particle_trail_dispatches - before.particle_trail_dispatches,
            allocations: after.particle_trail_allocations - before.particle_trail_allocations,
            draws: after.particle_draws - before.particle_draws,
            sorts: after.particle_sort_dispatches - before.particle_sort_dispatches,
        })
    };
    let delta = |a: &[u8], b: &[u8]| -> u16 {
        a[..3]
            .iter()
            .zip(&b[..3])
            .map(|(x, y)| u16::from(x.abs_diff(*y)))
            .sum()
    };
    let overlap = |a: &Frame, b: &Frame| {
        (136..163)
            .flat_map(|y| (240..315).map(move |x| (y * 600 + x) * 4))
            .filter(|&i| delta(&a.scene[i..i + 4], &b.scene[i..i + 4]) > 12)
            .count()
    };
    let extent = |frame: &Frame| -> TestResult<(usize, usize)> {
        let mut row = frame.scene[150 * 600 * 4..151 * 600 * 4]
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .filter(|(_, pixel)| pixel[0] > 100);
        let (left, _) = row.next().ok_or("empty ribbon")?;
        let right = row.last().map_or(left, |(right, _)| right);
        Ok((left, right))
    };

    app.set_mapping("stretch".into());
    app.set_repeats(1.0);
    let stretched = render(&mut app)?;
    assert_eq!(
        (stretched.dispatches, stretched.allocations, stretched.draws),
        (0, 0, 1)
    );
    app.set_mapping("fill".into());
    let fill = render(&mut app)?;
    assert_eq!((fill.dispatches, fill.allocations, fill.draws), (1, 1, 1));

    app.set_curved(true);
    let curved_fill = render(&mut app)?;
    app.set_mapping("stretch".into());
    let curved_stretch = render(&mut app)?;
    assert_eq!(curved_stretch.dispatches, 0);
    assert_ne!(curved_fill.scene, curved_stretch.scene);
    app.set_curved(false);

    app.set_repeats(2.0);
    app.set_mapping("absolute".into());
    app.set_time(1.0);
    let absolute_early = render(&mut app)?;
    app.set_time(1.4);
    let absolute_late = render(&mut app)?;
    assert_eq!(
        (absolute_late.dispatches, absolute_late.allocations),
        (1, 0)
    );
    assert!(overlap(&absolute_early, &absolute_late) < 30);
    app.set_mapping("relative".into());
    let relative_late = render(&mut app)?;
    app.set_time(1.0);
    let relative_early = render(&mut app)?;
    assert!(overlap(&relative_early, &relative_late) > 250);

    app.set_time(1.2);
    app.set_affected(true);
    let bent = render(&mut app)?;
    app.set_transparency("weighted".into());
    assert_eq!(render(&mut app)?.dispatches, 1);
    app.set_transparency("linked-list".into());
    app.set_curved(true);
    let linked = render(&mut app)?;
    assert_eq!((linked.dispatches, linked.draws), (1, 1));
    assert_ne!(linked.scene, bent.scene);
    app.set_atlas_frame(2);
    assert_ne!(render(&mut app)?.scene, linked.scene);

    app.set_affected(false);
    app.set_curved(false);
    app.set_textured(false);
    app.set_transparency("sorted".into());
    let full = render(&mut app)?;
    let (full_left, full_right) = extent(&full)?;
    assert_eq!(full.dispatches, 0);
    app.set_path_limit(1.5);
    let short = render(&mut app)?;
    let (short_left, short_right) = extent(&short)?;
    assert_eq!(
        (short.dispatches, short.allocations, short.draws),
        (1, 0, 1)
    );
    assert_eq!(short_right, full_right);
    assert!(full_left + 90 < short_left && (74..=76).contains(&(short_right - short_left + 1)));
    app.set_path_limit(0.0);
    assert!(extent(&render(&mut app)?).is_err());
    app.set_path_limit(1.5);

    app.set_variation(0.55);
    let seeded = extent(&render(&mut app)?)?;
    app.set_seed(89);
    assert_ne!(extent(&render(&mut app)?)?, seeded);
    app.set_seed(31);
    assert_eq!(extent(&render(&mut app)?)?, seeded);
    app.set_population(2);
    let sorted = render(&mut app)?;
    assert_eq!((sorted.dispatches, sorted.sorts, sorted.draws), (1, 1, 1));

    app.set_population(1);
    app.set_mapping("absolute".into());
    app.set_textured(true);
    app.set_atlas_frame(0);
    app.set_time(2.1);
    let frozen = render(&mut app)?;
    app.set_time(1.0);
    render(&mut app)?;
    app.set_time(2.1);
    assert_eq!(frozen.scene, render(&mut app)?.scene);

    app.set_time(1.2);
    app.set_textured(false);
    app.set_path_limit(-1.0);
    app.set_spacing(0.25);
    app.set_segments(4);
    let distance_width = |frame: &Frame| -> TestResult<usize> {
        let (left, right) = extent(frame)?;
        Ok(right - left + 1)
    };
    for speed in [3.6, 6.0] {
        app.set_speed(speed);
        let spaced = render(&mut app)?;
        assert_eq!(
            (spaced.dispatches, spaced.allocations, spaced.draws),
            (1, 0, 1)
        );
        assert!((49..=51).contains(&distance_width(&spaced)?));
    }
    app.set_speed(0.7);
    let partial = render(&mut app)?;
    assert!((34..=36).contains(&distance_width(&partial)?));
    app.set_speed(0.0);
    assert!(extent(&render(&mut app)?).is_err());

    app.set_speed(3.6);
    let wide = render(&mut app)?;
    let cross_section = |frame: &Frame| -> usize {
        (110..190)
            .filter(|&row| frame.scene[(row * 600 + 350) * 4] > 100)
            .count()
    };
    app.set_segment_scale(0.5);
    let narrow = render(&mut app)?;
    assert!(cross_section(&wide) > 30 && 2 * cross_section(&narrow) < cross_section(&wide));
    app.set_segment_scale(1.0);
    app.set_segment_fade(0.6);
    let fading = render(&mut app)?;
    let intensity = |frame: &Frame, x: usize| frame.scene[(150 * 600 + x) * 4];
    assert!(intensity(&fading, 374) > 220 && intensity(&fading, 350) < 150);
    app.set_spacing(0.0);
    let timed_fade = render(&mut app)?;
    assert_eq!(timed_fade.dispatches, 0);
    assert!(intensity(&timed_fade, 212) < 150);

    app.set_spacing(0.25);
    app.set_curved(true);
    app.set_affected(true);
    app.set_segment_fade(0.0);
    let resampled = render(&mut app)?;
    assert_eq!((resampled.dispatches, resampled.draws), (1, 1));
    assert!(
        resampled
            .scene
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| pixel[0] > 100)
            .count()
            > 200
    );
    app.set_time(0.9);
    render(&mut app)?;
    app.set_time(1.2);
    assert_eq!(resampled.scene, render(&mut app)?.scene);
    Ok(())
}

#[test]
fn reversed_particle_life_preserves_birth_events_and_replays_curves_in_both_backends() -> TestResult
{
    use sprite_particles_ui::ParticleReversedLifeDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const NAME: &str = "examples/puzzle3d/sprite_particles.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ParticleReversedLifeDemo")?;
    let app = ParticleReversedLifeDemo::new();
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
    let mut app = weak.upgrade().ok_or("missing reversed life demo")?;

    #[derive(Clone, Copy)]
    struct State {
        time: f64,
        reversed: bool,
        field: bool,
        mode: i64,
        sparks: bool,
        event: &'static str,
        lifetime_spread: f64,
    }
    let base = State {
        time: 0.5,
        reversed: true,
        field: true,
        mode: 0,
        sparks: false,
        event: "death",
        lifetime_spread: 0.0,
    };
    let mut render = |state: State| -> TestResult<_> {
        app.set_time(state.time);
        app.set_reversed(state.reversed);
        app.set_field(state.field);
        app.set_mode(state.mode);
        app.set_sparks(state.sparks);
        app.set_spark_event(state.event.into());
        app.set_lifetime_spread(state.lifetime_spread);
        for (key, value) in [
            ("time", Value::Float(state.time)),
            ("reversed", Value::Bool(state.reversed)),
            ("field", Value::Bool(state.field)),
            ("mode", Value::Int(state.mode)),
            ("sparks", Value::Bool(state.sparks)),
            ("spark-event", Value::String(state.event.into())),
            ("lifetime-spread", Value::Float(state.lifetime_spread)),
        ] {
            dynamic.set(key, value)?;
        }
        let before = gpu.scene_draw_stats();
        let png = generated.render(&mut gpu)?.to_vec();
        assert!(
            png == interpreted.render(&mut other)?,
            "AOT and interpreter images differ"
        );
        let mut raster = xrack_assets::decode_png(&png)?;
        raster.rgba.truncate(640 * 320 * 4);
        let after = gpu.scene_draw_stats();
        Ok((
            raster.rgba,
            after.particle_trail_dispatches - before.particle_trail_dispatches,
        ))
    };
    let footprint = |pixels: &[u8], predicate: fn(&[u8; 4]) -> bool| {
        let mut bounds = [640_usize, 0];
        for (index, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
            if predicate(pixel) {
                let x = index % 640;
                bounds = [bounds[0].min(x), bounds[1].max(x)];
            }
        }
        (bounds[0] <= bounds[1]).then_some(bounds)
    };
    let visible = |pixel: &[u8; 4]| pixel[..3].iter().any(|&channel| channel > 91);
    let cyan = |pixel: &[u8; 4]| pixel[0] < 140 && pixel[1] > 180 && pixel[2] > 180;

    let early = render(base)?.0;
    let mirrored = render(State {
        time: 1.25,
        reversed: false,
        ..base
    })?
    .0;
    assert!(
        early == mirrored,
        "sprite position, atlas frame and opacity match at mirrored ages"
    );
    let no_field = render(State {
        field: false,
        ..base
    })?
    .0;
    assert!(
        early != no_field,
        "the late-age affector is active early during reversed life"
    );
    let varied = State {
        lifetime_spread: 0.35,
        ..base
    };
    let varied_frame = render(varied)?.0;
    assert!(
        varied_frame != early,
        "the reversed curve uses each sampled lifetime"
    );
    render(State {
        time: 0.9375,
        ..varied
    })?;
    assert!(
        render(varied)?.0 == varied_frame,
        "seeking restores the sampled lifetime"
    );

    for time in [0.1875, 0.5, 1.375] {
        let reversed = render(State {
            time,
            mode: 3,
            ..base
        })?
        .0;
        let forward = render(State {
            time: 1.75 - time,
            reversed: false,
            mode: 3,
            ..base
        })?
        .0;
        assert!(footprint(&reversed, visible).is_some());
        assert!(
            reversed == forward,
            "model color and both opacity phases, time={time}"
        );
    }

    assert!(
        footprint(
            &render(State {
                time: 0.0625,
                ..base
            })?
            .0,
            visible
        )
        .is_none()
    );
    assert!(
        footprint(
            &render(State {
                time: 1.6875,
                ..base
            })?
            .0,
            visible
        )
        .is_none()
    );
    for mode in [1, 2] {
        let (first, compute) = render(State { mode, ..base })?;
        assert_eq!(compute, u64::from(mode == 2));
        let late = render(State {
            time: 1.0625,
            mode,
            ..base
        })?
        .0;
        let first = footprint(&first, visible).ok_or("missing early ribbon")?;
        let late = footprint(&late, visible).ok_or("missing later ribbon")?;
        assert!(
            first[0] > late[0] + 80,
            "the ribbon follows the reversed head"
        );
        let dying = render(State {
            time: 1.6875,
            mode,
            ..base
        })?
        .0;
        assert!(
            footprint(&dying, visible).is_some(),
            "ribbon persists during end fade"
        );
        let expired = render(State {
            time: 1.9375,
            mode,
            ..base
        })?
        .0;
        assert!(footprint(&expired, visible).is_none());
    }

    let death = render(State {
        time: 1.6875,
        sparks: true,
        ..base
    })?
    .0;
    let origin = footprint(&death, cyan).ok_or("missing reversed death burst")?;
    assert!(
        origin[0].abs_diff(180) < 9 && origin[1].abs_diff(180) < 9,
        "{origin:?}"
    );
    let birth = render(State {
        sparks: true,
        event: "birth",
        ..base
    })?
    .0;
    let end = footprint(&birth, cyan).ok_or("missing reversed birth burst")?;
    assert!(end[1] > 525, "{end:?}");
    Ok(())
}

#[test]
fn particle_materials_mix_in_linear_color_and_age_without_reuploads() -> TestResult {
    use particle_materials_ui::ParticleMaterialsDemo;

    const NAME: &str = "examples/puzzle3d/particle_materials.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let interpreted = program.create("ParticleMaterialsDemo")?;
    let app = ParticleMaterialsDemo::new();
    let weak = app.as_weak();
    let mut generated = PreviewScene::new(Box::new(app));
    let mut dynamic = PreviewScene::new(Box::new(interpreted.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut interpreter_gpu) = (renderer()?, renderer()?);

    #[derive(Clone, Copy)]
    struct State {
        time: f64,
        blend: &'static str,
        table: bool,
        sprite: bool,
        companion: bool,
        cover: bool,
        weighted: bool,
        msaa: bool,
        hdr: bool,
    }
    let base = State {
        time: 0.41,
        blend: "source-over",
        table: false,
        sprite: false,
        companion: false,
        cover: false,
        weighted: true,
        msaa: false,
        hdr: false,
    };
    let mut render = |state: State| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing particle materials demo")?;
        app.set_time(state.time);
        app.set_blend_mode(state.blend.into());
        app.set_use_table(state.table);
        app.set_use_sprite(state.sprite);
        app.set_companion(state.companion);
        app.set_cover(state.cover);
        app.set_weighted(state.weighted);
        app.set_msaa(state.msaa);
        app.set_hdr(state.hdr);
        for (name, value) in [
            ("time", Value::Float(state.time)),
            ("blend-mode", Value::String(state.blend.into())),
            ("use-table", Value::Bool(state.table)),
            ("use-sprite", Value::Bool(state.sprite)),
            ("companion", Value::Bool(state.companion)),
            ("cover", Value::Bool(state.cover)),
            ("weighted", Value::Bool(state.weighted)),
            ("msaa", Value::Bool(state.msaa)),
            ("hdr", Value::Bool(state.hdr)),
        ] {
            interpreted.set(name, value)?;
        }
        let before = gpu.scene_draw_stats();
        let png = generated.render(&mut gpu)?.to_vec();
        assert!(png.as_slice() == dynamic.render(&mut interpreter_gpu)?);
        let after = gpu.scene_draw_stats();
        assert_eq!(
            after.particle_texture_uploads,
            interpreter_gpu.scene_draw_stats().particle_texture_uploads
        );
        Ok((
            xrack_assets::decode_png(&png)?,
            after.particle_draws - before.particle_draws,
            after.particle_texture_uploads - before.particle_texture_uploads,
            after.transparency_composites - before.transparency_composites,
        ))
    };
    let viewport_pixel = |image: &xrack_assets::Raster| scene_pixel(image, [68, 76]);
    let linear = |number: u8| {
        let number = f64::from(number) / 255.0;
        ((number + 0.055) / 1.055).powf(2.4)
    };
    let srgb = |number: f64| ((1.055 * number.powf(1.0 / 2.4) - 0.055) * 255.0).round() as u8;
    let expected = |blend| -> [u8; 3] {
        std::array::from_fn(|i| {
            let source = linear([192, 96, 48][i]) * 128.0 / 255.0;
            let dst = linear([96, 112, 128][i]);
            let combined = match blend {
                "additive" => source + dst,
                "screen" => source + dst * (1.0 - source),
                "multiply" => dst * (1.0 - 128.0 / 255.0 + source),
                _ => source + dst * (1.0 - 128.0 / 255.0),
            };
            srgb(combined)
        })
    };
    for mode in ["source-over", "additive", "screen", "multiply"] {
        let (image, draws, uploads, resolves) = render(State {
            blend: mode,
            ..base
        })?;
        let pixel = viewport_pixel(&image);
        for (actual, expected) in pixel[..3].iter().zip(expected(mode)) {
            assert!(actual.abs_diff(expected) <= 3, "{mode} produces {pixel:?}");
        }
        assert_eq!(
            (draws, uploads, resolves),
            (1, 0, u64::from(mode == "source-over"))
        );
    }
    let (mixed, draws, _, resolves) = render(State {
        blend: "screen",
        companion: true,
        msaa: true,
        ..base
    })?;
    let [r, g, b, _] = viewport_pixel(&mixed);
    assert_eq!(
        (draws, resolves),
        (2, 1),
        "screen and weighted particles share opaque depth"
    );
    assert!(
        [r, g, b]
            .iter()
            .zip(expected("screen"))
            .all(|(a, b)| a.abs_diff(b) <= 3)
    );
    let hdr = render(State {
        blend: "screen",
        companion: true,
        msaa: true,
        hdr: true,
        ..base
    })?
    .0;
    assert_ne!(hdr.rgba, mixed.rgba);

    let ramp = State {
        time: 0.0,
        table: true,
        weighted: false,
        ..base
    };
    let (young, _, uploads, _) = render(ramp)?;
    let opening = viewport_pixel(&young);
    assert_eq!(uploads, 1);
    assert!(opening[0] > opening[1] + 35);
    let (grown, _, uploads, _) = render(State { time: 2.0, ..ramp })?;
    assert_eq!(uploads, 0, "changing age retains the color table");
    assert_ne!(opening, viewport_pixel(&grown));
    let faded = viewport_pixel(&render(State { time: 3.99, ..ramp })?.0);
    let background = [96, 112, 128];
    let contrast = |pixel: [u8; 4]| -> u16 {
        pixel[..3]
            .iter()
            .zip(background)
            .map(|(channel, backdrop)| u16::from(channel.abs_diff(backdrop)))
            .sum()
    };
    assert!(contrast(faded) < contrast(opening) / 2);
    assert_eq!(render(ramp)?.0.rgba, young.rgba);

    let ring = render(State {
        sprite: true,
        table: true,
        blend: "multiply",
        ..base
    })?
    .0;
    assert_eq!(&viewport_pixel(&ring)[..3], &background);
    let covered = State {
        cover: true,
        blend: "additive",
        ..base
    };
    assert_eq!(
        viewport_pixel(&render(covered)?.0),
        viewport_pixel(
            &render(State {
                blend: "multiply",
                ..covered
            })?
            .0
        ),
        "an opaque object hides special-blend particles"
    );
    Ok(())
}

#[test]
fn particle_fades_and_rgba_variation_match_both_backends() -> TestResult {
    use particle_affectors_ui::ParticleAppearanceDemo;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::Color;

    const NAME: &str = "examples/puzzle3d/particle_affectors.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ParticleAppearanceDemo")?;
    let app = ParticleAppearanceDemo::new();
    let weak = app.as_weak();
    let mut generated = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut app = weak.upgrade().ok_or("missing particle appearance demo")?;
    let mut frame = |app: &mut ParticleAppearanceDemo, time: f64| -> TestResult<_> {
        app.set_time(time);
        for (name, value) in [
            ("time", Value::Float(time)),
            ("fade-start", Value::Float(app.get_fade_start())),
            ("fade-end", Value::Float(app.get_fade_end())),
            ("appear", Value::String(app.get_appear())),
            ("disappear", Value::String(app.get_disappear())),
            ("tint", Value::Color(app.get_tint())),
            ("rgb-spread", Value::Float(app.get_rgb_spread())),
            ("alpha-spread", Value::Float(app.get_alpha_spread())),
            ("unified", Value::Bool(app.get_unified())),
            ("ribbons", Value::Bool(app.get_ribbons())),
            ("models", Value::Bool(app.get_models())),
            ("count", Value::Int(app.get_count())),
            ("seed", Value::Int(app.get_seed())),
        ] {
            dynamic.set(name, value)?;
        }
        let before = gpu.scene_draw_stats();
        let png = generated.render(&mut gpu)?.to_vec();
        assert_eq!(png, interpreted.render(&mut other)?);
        assert_eq!(gpu.scene_draw_stats(), other.scene_draw_stats());
        let mut image = xrack_assets::decode_png(&png)?;
        assert_eq!(image.size, [624, 408]);
        image.rgba.truncate(624 * 300 * 4);
        Ok((image.rgba, before, gpu.scene_draw_stats()))
    };
    let area = |image: &[u8]| {
        image
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[0] > 72 && px[2] > 54 && u16::from(px[0]) > 2 * u16::from(px[1]))
            .count()
    };
    let unequal_yellow = |image: &[u8]| {
        image
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[0].max(px[1]) > 90 && px[2] < 94 && px[0].abs_diff(px[1]) > 18)
            .count()
    };
    let pixel = (150 * 624 + 312) * 4;

    app.set_count(1);
    app.set_rgb_spread(0.0);
    app.set_tint(Color(0xff44d9ff));
    app.set_fade_start(1.0);
    app.set_fade_end(1.0);
    app.set_disappear("none".into());
    let scale = frame(&mut app, 0.25)?.0;
    app.set_appear("opacity".into());
    let opacity = frame(&mut app, 0.25)?.0;
    app.set_appear("none".into());
    let steady = frame(&mut app, 0.25)?.0;
    assert!(
        area(&scale) > 0 && area(&scale) * 4 < area(&opacity) && area(&opacity) < area(&steady)
    );
    assert_eq!(scale[pixel], steady[pixel]);
    assert!(opacity[pixel].saturating_add(40) < steady[pixel]);

    app.set_disappear("scale".into());
    assert_eq!(scale, frame(&mut app, 1.75)?.0);
    app.set_disappear("opacity".into());
    assert_eq!(opacity, frame(&mut app, 1.75)?.0);
    app.set_fade_end(1.6);
    app.set_appear("scale".into());
    let mixed = frame(&mut app, 0.8)?.0;
    assert!(mixed[pixel] < steady[pixel] && area(&mixed) < area(&steady));

    app.set_ribbons(true);
    app.set_disappear("none".into());
    let (ribbon_scale, old, new) = frame(&mut app, 0.65)?;
    assert!(new.particle_trail_segments > old.particle_trail_segments);
    app.set_appear("opacity".into());
    let (ribbon_opacity, old, new) = frame(&mut app, 0.65)?;
    assert!(new.particle_trail_segments > old.particle_trail_segments);
    assert!(area(&ribbon_scale) > 0 && area(&ribbon_scale) < area(&ribbon_opacity));

    app.set_ribbons(false);
    app.set_count(60);
    app.set_tint(Color(0xe8e800ff));
    app.set_rgb_spread(0.64);
    app.set_appear("none".into());
    let unified = frame(&mut app, 0.72)?.0;
    assert_eq!(unequal_yellow(&unified), 0);
    app.set_unified(false);
    let independent = frame(&mut app, 0.72)?.0;
    assert!(unequal_yellow(&independent) > 100);
    frame(&mut app, 0.91)?;
    assert_eq!(independent, frame(&mut app, 0.72)?.0);
    app.set_seed(98);
    assert_ne!(independent, frame(&mut app, 0.72)?.0);

    app.set_rgb_spread(0.0);
    app.set_tint(Color(0xff44d900));
    assert_eq!(area(&frame(&mut app, 0.72)?.0), 0);
    app.set_alpha_spread(1.0);
    assert!(area(&frame(&mut app, 0.72)?.0) > 500);

    app.set_alpha_spread(0.0);
    app.set_models(true);
    app.set_count(1);
    app.set_rgb_spread(0.0);
    app.set_tint(Color(0xff44d9ff));
    app.set_appear("scale".into());
    let (_, old, scaled) = frame(&mut app, 0.25)?;
    assert!(scaled.particle_shadow_draws > old.particle_shadow_draws);
    assert_eq!(scaled.transparency_composites, old.transparency_composites);
    app.set_appear("opacity".into());
    let (_, old, blended) = frame(&mut app, 0.25)?;
    assert!(blended.transparency_composites > old.transparency_composites);
    app.set_appear("none".into());
    app.set_alpha_spread(0.8);
    let (_, old, varied_alpha) = frame(&mut app, 0.25)?;
    assert!(varied_alpha.transparency_composites > old.transparency_composites);
    Ok(())
}

#[test]
fn particle_waves_and_size_use_the_same_timeline_in_both_backends() -> TestResult {
    use particle_affectors_ui::ParticleWavesDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const NAME: &str = "examples/puzzle3d/particle_affectors.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ParticleWavesDemo")?;
    let app = ParticleWavesDemo::new();
    let weak = app.as_weak();
    let mut generated = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut app = weak.upgrade().ok_or("missing particle waves demo")?;
    let mut frame = |app: &mut ParticleWavesDemo, time: f64| -> TestResult<_> {
        app.set_time(time);
        for (name, value) in [
            ("time", Value::Float(time)),
            ("wander", Value::Bool(app.get_wander())),
            ("pulse", Value::Bool(app.get_pulse())),
            ("attached", Value::Bool(app.get_attached())),
            ("trail", Value::Bool(app.get_trail())),
            ("model-particles", Value::Bool(app.get_model_particles())),
            ("jitter", Value::Float(app.get_jitter())),
            ("population", Value::Int(app.get_population())),
            ("seed", Value::Int(app.get_seed())),
            ("fade-out", Value::Float(app.get_fade_out())),
            ("scale-mode", Value::String(app.get_scale_mode())),
            ("scale-easing", Value::String(app.get_scale_easing())),
        ] {
            dynamic.set(name, value)?;
        }
        let png = generated.render(&mut gpu)?.to_vec();
        assert_eq!(png, interpreted.render(&mut other)?);
        assert_eq!(gpu.scene_draw_stats(), other.scene_draw_stats());
        Ok((xrack_assets::decode_png(&png)?, gpu.scene_draw_stats()))
    };
    let measure = |image: &xrack_assets::Raster| -> TestResult<(usize, usize, usize, usize)> {
        let mut left = 624;
        let mut right = 0;
        let mut top = 300;
        let mut bottom = 0;
        let mut area = 0;
        for (index, pixel) in image.rgba[..624 * 300 * 4]
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
        {
            if pixel[0] > 170 && pixel[2] > 125 && pixel[1] < 145 {
                let x = index % 624;
                let y = index / 624;
                left = left.min(x);
                right = right.max(x);
                top = top.min(y);
                bottom = bottom.max(y);
                area += 1;
            }
        }
        if left > right || top > bottom {
            return Err("no colored particles".into());
        }
        Ok((
            (left + right) / 2,
            (top + bottom) / 2,
            right - left + 1,
            area,
        ))
    };

    app.set_pulse(false);
    app.set_jitter(0.0);
    app.set_population(1);
    let early = measure(&frame(&mut app, 0.0)?.0)?;
    let (wave, stats) = frame(&mut app, 0.5)?;
    let offset = measure(&wave)?;
    assert!(early.0.abs_diff(311) <= 1 && early.1.abs_diff(149) <= 1);
    assert!(offset.0.abs_diff(371) <= 1 && offset.1.abs_diff(149) <= 1);
    let (faded_scene, faded_stats) = frame(&mut app, 1.75)?;
    let faded_x = measure(&faded_scene)?.0;
    assert!((295..=300).contains(&faded_x));
    assert_eq!(
        stats.particle_affector_uploads,
        faded_stats.particle_affector_uploads
    );
    assert_eq!(wave.rgba, frame(&mut app, 0.5)?.0.rgba);
    app.set_fade_out(0.0);
    assert!(measure(&frame(&mut app, 1.75)?.0)?.0 < faded_x - 20);

    app.set_attached(true);
    let local = measure(&frame(&mut app, 0.5)?.0)?;
    assert!(local.0.abs_diff(311) <= 1 && local.1.abs_diff(29) <= 1);
    app.set_attached(false);
    app.set_jitter(0.75);
    app.set_population(48);
    let seed_a = frame(&mut app, 0.5)?.0;
    assert!(measure(&seed_a)?.2 > offset.2 * 3);
    app.set_seed(137);
    let seed_b = frame(&mut app, 0.5)?.0;
    assert_ne!(seed_a.rgba, seed_b.rgba);
    frame(&mut app, 0.64)?;
    assert_eq!(seed_b.rgba, frame(&mut app, 0.5)?.0.rgba);

    app.set_wander(false);
    app.set_pulse(true);
    app.set_population(1);
    let mut areas = Vec::new();
    for mode in [
        "step",
        "smooth-step",
        "linear",
        "triangle",
        "sine",
        "abs-sine",
    ] {
        app.set_scale_mode(mode.into());
        areas.push(measure(&frame(&mut app, 0.25)?.0)?.3);
    }
    assert!(
        areas[..5].windows(2).all(|pair| pair[0] < pair[1]),
        "{areas:?}"
    );
    assert_eq!(areas[4], areas[5]);
    app.set_scale_mode("linear".into());
    let linear = measure(&frame(&mut app, 0.5)?.0)?.2;
    app.set_scale_easing("ease-in".into());
    assert!(measure(&frame(&mut app, 0.5)?.0)?.2 < linear);
    app.set_scale_mode("step".into());
    let (sprite, _) = frame(&mut app, 0.65)?;
    assert!(measure(&sprite)?.2 > linear);
    app.set_trail(true);
    app.set_wander(true);
    let (trail, ribbon) = frame(&mut app, 0.65)?;
    assert_ne!(trail.rgba, sprite.rgba);
    assert!(ribbon.particle_trail_segments > 0);
    app.set_trail(false);
    app.set_model_particles(true);
    let (_, model) = frame(&mut app, 0.65)?;
    assert!(model.particle_model_instances > 0 && model.particle_shadow_draws > 0);
    let (view, _) = inspect(&generated)?;
    let (
        Some(xrack_runtime::PropertyRef::SceneParticleEmitters(emitters)),
        Some(xrack_runtime::PropertyRef::SceneParticleAffectors(affectors)),
    ) = (
        view.properties.get("particle-emitters"),
        view.properties.get("particle-affectors"),
    )
    else {
        return Err("missing prepared wave inputs".into());
    };
    let emitter = emitters.first().ok_or("missing model emitter")?;
    let sample = emitter
        .samples(0.65, 16)
        .next()
        .ok_or("missing live sample")?;
    let [min, max] = emitter
        .shadow_bounds(&sample, None, affectors.iter())
        .ok_or("missing model shadow bounds")?;
    assert!(min[0] < -2.8 && max[0] > 2.8, "{min:?} through {max:?}");
    Ok(())
}

#[test]
fn point_cloud_particles_preserve_order_and_share_tables_in_both_backends() -> TestResult {
    use particle_mesh_emitters_ui::ParticlePointCloudDemo;

    const NAME: &str = "examples/puzzle3d/particle_mesh_emitters.xr";
    const WIDTH: usize = 640;
    const HEIGHT: usize = 340;
    let text = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&text, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let interpreted = program.create("ParticlePointCloudDemo")?;
    let app = ParticlePointCloudDemo::new();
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
    #[derive(Clone, Copy, Debug)]
    struct State {
        time: f64,
        population: i64,
        seed: i64,
        attract: bool,
        shuffle: bool,
        mixed: bool,
        radial: bool,
        stream: bool,
        stretch: f64,
    }
    let base = State {
        time: 0.81,
        population: 32,
        seed: 71,
        attract: false,
        shuffle: false,
        mixed: false,
        radial: false,
        stream: false,
        stretch: 1.0,
    };
    let mut render = |state: State| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing point cloud demo")?;
        app.set_time(state.time);
        app.set_population(state.population);
        app.set_seed(state.seed);
        app.set_attract(state.attract);
        app.set_shuffle(state.shuffle);
        app.set_mixed(state.mixed);
        app.set_radial(state.radial);
        app.set_stream(state.stream);
        app.set_stretch(state.stretch);
        for (name, value) in [
            ("time", Value::Float(state.time)),
            ("population", Value::Int(state.population)),
            ("seed", Value::Int(state.seed)),
            ("attract", Value::Bool(state.attract)),
            ("shuffle", Value::Bool(state.shuffle)),
            ("mixed", Value::Bool(state.mixed)),
            ("radial", Value::Bool(state.radial)),
            ("stream", Value::Bool(state.stream)),
            ("stretch", Value::Float(state.stretch)),
        ] {
            interpreted.set(name, value)?;
        }
        let before = gpu.scene_draw_stats().particle_mesh_uploads;
        let png = generated.render(&mut gpu)?.to_vec();
        assert!(
            png.as_slice() == dynamic.render(&mut other_gpu)?,
            "{state:?}"
        );
        let image = xrack_assets::decode_png(&png)?;
        let mut orange = Vec::new();
        let mut blue = 0;
        for (index, p) in image.rgba[..WIDTH * HEIGHT * 4]
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
        {
            if p[0] > 100 && p[0] > p[2].saturating_add(27) {
                orange.push([index % WIDTH, index / WIDTH]);
            }
            if p[2] > 120 && p[2] > p[0].saturating_add(28) {
                blue += 1;
            }
        }
        Ok((
            orange,
            blue,
            gpu.scene_draw_stats().particle_mesh_uploads - before,
        ))
    };
    let right = |points: &[[usize; 2]]| points.iter().filter(|[x, _]| *x > 350).count();
    let (ordered, _, uploads) = render(base)?;
    assert_eq!(uploads, 1);
    assert!(ordered.len() > 90);
    assert_eq!(
        right(&ordered),
        0,
        "the first file positions are on the left"
    );
    assert_eq!(render(State { time: 1.2, ..base })?.2, 0);

    let shuffle = State {
        shuffle: true,
        ..base
    };
    let (shuffled, _, uploads) = render(shuffle)?;
    assert_eq!(uploads, 1);
    assert!(right(&shuffled) > 50);
    assert_ne!(
        render(State {
            seed: 93,
            ..shuffle
        })?
        .0,
        shuffled
    );
    assert_eq!(render(shuffle)?.0, shuffled);

    let full = State {
        population: 259,
        ..base
    };
    let (all, _, uploads) = render(full)?;
    assert_eq!(uploads, 0);
    assert!(right(&all) > 300);
    assert!(
        all.iter()
            .any(|[x, y]| (306..334).contains(x) && (67..87).contains(y))
    );
    assert!(
        !all.iter()
            .any(|[x, y]| (300..340).contains(x) && (160..178).contains(y))
    );
    assert_ne!(
        render(State {
            stretch: 1.4,
            ..full
        })?
        .0,
        all
    );
    let wrapped = render(State {
        population: 260,
        ..full
    })?
    .0;
    assert!(
        !wrapped
            .iter()
            .any(|[x, y]| (300..340).contains(x) && (160..178).contains(y)),
        "the order wraps at the logical point count, before GPU padding",
    );
    let radial = render(State {
        radial: true,
        ..full
    })?
    .0;
    let first_x = |points: &[[usize; 2]]| points.iter().map(|[x, _]| *x).min().unwrap_or(WIDTH);
    assert!(first_x(&radial) + 15 < first_x(&all));

    let attraction = State {
        attract: true,
        ..full
    };
    let (targets, _, uploads) = render(attraction)?;
    assert_eq!(uploads, 0, "the attractor reuses the packed point buffer");
    assert!(right(&targets) > 300);
    let (mixed, blue, _) = render(State {
        mixed: true,
        ..attraction
    })?;
    assert_eq!(
        mixed, targets,
        "the point table keeps its offset within a mixed bank"
    );
    assert!(blue > 100, "the other affector samples a triangle surface");

    let first = render(State {
        population: 1,
        ..base
    })?
    .0;
    assert!(!first.is_empty());
    let streamed = render(State {
        stream: true,
        time: 0.012,
        ..base
    })?
    .0;
    assert_eq!(
        streamed, first,
        "a stream and a burst both start at the first coordinate"
    );
    Ok(())
}

#[test]
fn sprite_and_ribbon_lights_match_both_backends_and_reuse_uniforms() -> TestResult {
    use particle_lighting_ui::SpriteLightDemo;
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::Color;

    const NAME: &str = "examples/puzzle3d/particle_lighting.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("SpriteLightDemo")?;
    let app = SpriteLightDemo::new();
    let weak = app.as_weak();
    let mut generated = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut app = weak.upgrade().ok_or("missing sprite lighting demo")?;

    struct Frame {
        rgb: [u8; 3],
        scene: Vec<u8>,
        light_uploads: u64,
        draws: u64,
        instances: u64,
    }
    let mut render = |app: &mut SpriteLightDemo| -> TestResult<Frame> {
        for (name, value) in [
            ("time", Value::Float(app.get_time())),
            ("illuminated", Value::Bool(app.get_illuminated())),
            ("phase", Value::Float(app.get_phase())),
            ("light-enabled", Value::Bool(app.get_light_enabled())),
            ("ribbons", Value::Bool(app.get_ribbons())),
            ("textured", Value::Bool(app.get_textured())),
            ("comparison", Value::Bool(app.get_comparison())),
            ("mounted", Value::Bool(app.get_mounted())),
            ("rig-x", Value::Float(app.get_rig_x())),
            ("lamp-x", Value::Float(app.get_lamp_x())),
            ("lamp-z", Value::Float(app.get_lamp_z())),
            ("reach", Value::Float(app.get_reach())),
            ("light-layers", Value::Int(app.get_light_layers())),
            ("light-kind", Value::String(app.get_light_kind())),
            ("transparency", Value::String(app.get_transparency())),
            ("tint", Value::Color(app.get_tint())),
        ] {
            dynamic.set(name, value)?;
        }
        let before = gpu.scene_draw_stats();
        let png = generated.render(&mut gpu)?.to_vec();
        assert_eq!(png, interpreted.render(&mut other)?);
        let after = gpu.scene_draw_stats();
        assert_eq!(after, other.scene_draw_stats());
        let mut image = xrack_assets::decode_png(&png)?;
        assert_eq!(image.size, [600, 410]);
        image.rgba.truncate(600 * 300 * 4);
        let center = (150 * 600 + 300) * 4;
        Ok(Frame {
            rgb: image.rgba[center..center + 3].try_into()?,
            scene: image.rgba,
            light_uploads: after.particle_lighting_uploads - before.particle_lighting_uploads,
            draws: after.particle_draws - before.particle_draws,
            instances: after.particle_instances - before.particle_instances,
        })
    };

    app.set_illuminated(false);
    let emissive = render(&mut app)?;
    assert_eq!(emissive.rgb, [255; 3]);
    assert_eq!(emissive.light_uploads, 0);
    app.set_illuminated(true);
    let directional = render(&mut app)?;
    assert_eq!((directional.light_uploads, directional.draws), (1, 1));
    assert!(directional.rgb[2] > directional.rgb[0] + 70);
    app.set_phase(0.55);
    let forward = render(&mut app)?;
    app.set_phase(-0.55);
    let backward = render(&mut app)?;
    assert_ne!(forward.rgb, backward.rgb);
    assert_eq!(backward.light_uploads, 0, "the phase lives on the emitter");
    app.set_phase(0.);
    assert_eq!(render(&mut app)?.rgb, directional.rgb);
    app.set_light_enabled(false);
    let ambient = render(&mut app)?.rgb;
    assert_eq!(ambient, [ambient[0]; 3]);
    app.set_light_enabled(true);
    app.set_light_layers(2);
    assert_eq!(render(&mut app)?.rgb, ambient);
    app.set_light_layers(1);

    app.set_light_kind("point".into());
    let near = render(&mut app)?.rgb;
    app.set_lamp_z(2.2);
    let far = render(&mut app)?.rgb;
    assert!(
        near[2] > far[2] + 45 && far[2] > ambient[2] + 20,
        "{near:?}, {far:?}, {ambient:?}"
    );
    app.set_reach(1.0);
    assert_eq!(render(&mut app)?.rgb, ambient);
    app.set_lamp_z(1.1);
    app.set_reach(3.0);
    app.set_light_kind("spot".into());
    let cone = render(&mut app)?.rgb;
    assert_eq!(cone, near);
    app.set_lamp_x(1.6);
    assert_eq!(render(&mut app)?.rgb, ambient);
    app.set_lamp_x(0.0);
    app.set_mounted(true);
    assert_eq!(render(&mut app)?.rgb, cone);
    app.set_rig_x(1.6);
    assert_eq!(render(&mut app)?.rgb, ambient);

    app.set_mounted(false);
    app.set_light_kind("directional".into());
    app.set_comparison(true);
    app.set_tint(Color(0xfdbc38ff));
    let shared = render(&mut app)?;
    assert_eq!(
        (shared.light_uploads, shared.draws, shared.instances),
        (1, 1, 2)
    );
    app.set_time(1.1);
    let animated = render(&mut app)?;
    assert_eq!((animated.light_uploads, animated.draws), (0, 1));
    assert_eq!(animated.scene, shared.scene);

    app.set_comparison(false);
    app.set_textured(true);
    app.set_ribbons(true);
    for transparency in ["sorted", "weighted", "linked-list"] {
        app.set_transparency(transparency.into());
        app.set_illuminated(false);
        let unlit = render(&mut app)?;
        app.set_illuminated(true);
        let tinted = render(&mut app)?;
        let changed = tinted
            .scene
            .as_chunks::<4>()
            .0
            .iter()
            .zip(unlit.scene.as_chunks::<4>().0)
            .filter(|(a, b)| a[2].abs_diff(b[2]) > 20)
            .count();
        assert!(
            changed > 60 && tinted.draws == 1,
            "{transparency}: {changed}"
        );
    }
    Ok(())
}
