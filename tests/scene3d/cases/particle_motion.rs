use crate::*;

#[test]
fn particle_emission_geometry_and_directions_replay_in_both_backends() -> TestResult {
    use particle_emitters_ui::ParticleEmittersDemo;

    const NAME: &str = "examples/puzzle3d/particle_emitters.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let interpreted = program.create("ParticleEmittersDemo")?;
    let app = ParticleEmittersDemo::new();
    let weak = app.as_weak();
    let mut generated = PreviewScene::new(Box::new(app));
    let mut dynamic = PreviewScene::new(Box::new(interpreted.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut dynamic_gpu) = (renderer()?, renderer()?);

    #[derive(Clone, Copy)]
    struct State {
        shape: &'static str,
        direction: &'static str,
        filled: bool,
        angle: f64,
        turn: f64,
        time: f64,
        target_normalized: bool,
        target_magnitude: f64,
        target_variation: f64,
        target_placement: i64,
    }
    let base = State {
        shape: "box",
        direction: "cone",
        filled: true,
        angle: 28.0,
        turn: 0.0,
        time: 0.62,
        target_normalized: true,
        target_magnitude: 3.2,
        target_variation: 0.0,
        target_placement: 0,
    };
    let mut render = |state: State| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing spatial particle demo")?;
        app.set_shape(state.shape.into());
        app.set_direction(state.direction.into());
        app.set_filled(state.filled);
        app.set_angle(state.angle);
        app.set_turn(state.turn);
        app.set_time(state.time);
        app.set_target_normalized(state.target_normalized);
        app.set_target_magnitude(state.target_magnitude);
        app.set_target_variation(state.target_variation);
        app.set_target_placement(state.target_placement);
        for (name, value) in [
            ("shape", Value::String(state.shape.into())),
            ("direction", Value::String(state.direction.into())),
            ("filled", Value::Bool(state.filled)),
            ("angle", Value::Float(state.angle)),
            ("turn", Value::Float(state.turn)),
            ("time", Value::Float(state.time)),
            ("target-normalized", Value::Bool(state.target_normalized)),
            ("target-magnitude", Value::Float(state.target_magnitude)),
            ("target-variation", Value::Float(state.target_variation)),
            ("target-placement", Value::Int(state.target_placement)),
        ] {
            interpreted.set(name, value)?;
        }
        let before = gpu.scene_draw_stats();
        let png = generated.render(&mut gpu)?.to_vec();
        assert!(png.as_slice() == dynamic.render(&mut dynamic_gpu)?);
        let after = gpu.scene_draw_stats();
        Ok((
            xrack_assets::decode_png(&png)?,
            after.particle_draws - before.particle_draws,
            after.particle_instances - before.particle_instances,
        ))
    };
    let blue = |pixel: &[u8; 4]| pixel[2] > 185 && pixel[1] > 120 && pixel[0] < 110;
    let orange = |pixel: &[u8; 4]| pixel[0] > 185 && pixel[1] > 70 && pixel[2] < 112;
    let footprint = |image: &xrack_assets::Raster, color: fn(&[u8; 4]) -> bool| {
        let [width, _] = image.size.map(|value| value as usize);
        let mut bounds = [width, 360, 0, 0];
        for (index, pixel) in image.rgba[..width * 360 * 4]
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
        {
            if color(pixel) {
                let [x, y] = [index % width, index / width];
                bounds = [
                    bounds[0].min(x),
                    bounds[1].min(y),
                    bounds[2].max(x),
                    bounds[3].max(y),
                ];
            }
        }
        assert!(bounds[0] <= bounds[2] && bounds[1] <= bounds[3]);
        bounds
    };
    let corner = |image: &xrack_assets::Raster| {
        let width = image.size[0] as usize;
        (133..141)
            .flat_map(|y| (115..129).map(move |x| x + y * width))
            .filter(|&index| blue(&image.rgba.as_chunks::<4>().0[index]))
            .count()
    };
    let (boxed, draws, instances) = render(base)?;
    assert_eq!(
        (draws, instances),
        (1, 1042),
        "ordinary and spatial emitters stay batched"
    );
    assert_eq!(render(base)?.1, 0);
    let boxed_bounds = footprint(&boxed, blue);
    assert!(boxed_bounds[2] - boxed_bounds[0] >= 142 && corner(&boxed) > 5);

    let rotated = render(State { turn: 90.0, ..base })?.0;
    let turned = footprint(&rotated, blue);
    assert!(turned[2] - turned[0] < 112 && turned[3] - turned[1] > 143);
    let volume = render(State {
        shape: "sphere",
        ..base
    })?
    .0;
    assert_eq!(corner(&volume), 0);
    let shell = render(State {
        shape: "sphere",
        filled: false,
        ..base
    })?
    .0;
    assert_ne!(volume.rgba, shell.rgba);
    assert_eq!(corner(&shell), 0);
    let cylinder = render(State {
        shape: "cylinder",
        filled: false,
        ..base
    })?
    .0;
    assert_ne!(cylinder.rgba, shell.rgba);
    assert_eq!(
        render(base)?.0.rgba,
        boxed.rgba,
        "rewinding restores the same samples"
    );

    let narrow = render(State { angle: 0.0, ..base })?.0;
    let wide = render(State {
        angle: 55.0,
        ..base
    })?
    .0;
    let narrow = footprint(&narrow, orange);
    let wide = footprint(&wide, orange);
    assert!(wide[2] - wide[0] > 2 * (narrow[2] - narrow[0]));
    let target = State {
        direction: "target",
        ..base
    };
    let start = footprint(
        &render(State {
            time: 0.0,
            ..target
        })?
        .0,
        orange,
    );
    let near = footprint(
        &render(State {
            time: 0.8,
            ..target
        })?
        .0,
        orange,
    );
    assert!(start[2] - start[0] > 50 && near[2] - near[0] < 24);
    let center = |image: &xrack_assets::Raster| {
        let [min_x, min_y, max_x, max_y] = footprint(image, orange);
        [(min_x + max_x) / 2, (min_y + max_y) / 2]
    };
    let normalized = State {
        target_magnitude: 1.0,
        time: 0.25,
        ..target
    };
    let scaled = State {
        target_normalized: false,
        ..normalized
    };
    let unit_speed = center(&render(normalized)?.0);
    let (scaled_image, draws, instances) = render(scaled)?;
    assert_eq!((draws, instances), (1, 1042));
    let scaled_center = center(&scaled_image);
    assert!(
        scaled_center[1] + 20 < unit_speed[1],
        "distance increases speed"
    );
    let away = center(
        &render(State {
            target_magnitude: -1.0,
            ..scaled
        })?
        .0,
    );
    assert!(
        away[1] > scaled_center[1] + 70,
        "negative magnitude moves away"
    );

    // The world target stays fixed through translations from three birth paths.
    for (placement, expected) in [(1, [395, 232]), (2, [395, 232]), (3, [451, 264])] {
        let placed = center(
            &render(State {
                target_placement: placement,
                ..scaled
            })?
            .0,
        );
        assert!(
            placed[0].abs_diff(expected[0]) < 6 && placed[1].abs_diff(expected[1]) < 6,
            "placement {placement}: {placed:?}, expected {expected:?}"
        );
    }
    let varied = State {
        target_variation: 1.5,
        ..scaled
    };
    let first = render(varied)?.0;
    assert_ne!(first.rgba, scaled_image.rgba);
    render(State {
        time: 0.38,
        ..varied
    })?;
    assert_eq!(
        render(varied)?.0.rgba,
        first.rgba,
        "target variation replays"
    );

    let fixed_speed = render(State {
        direction: "normalized-vector",
        ..base
    })?
    .0;
    let varied_speed = render(State {
        direction: "vector",
        ..base
    })?
    .0;
    assert_ne!(fixed_speed.rgba, varied_speed.rgba);

    let points = render(State {
        shape: "point",
        ..base
    })?
    .0;
    let small = footprint(&points, blue);
    assert!(small[2] - small[0] < 7 && small[3] - small[1] < 7);
    // The normal point emitters before and after the spatial rows keep their
    // positions when the optional motion buffer is enabled for the batch.
    let sprites = boxed.rgba.as_chunks::<4>().0;
    for (x, y) in [(314, 222), (467, 111)] {
        let [r, g, b, _] = sprites[x + y * boxed.size[0] as usize];
        assert!(r > 135 && g > 150 && b > 175);
    }
    Ok(())
}

#[test]
fn particle_affectors_follow_age_layers_and_row_order_in_both_backends() -> TestResult {
    use particle_affectors_ui::ParticleAffectorsDemo;

    const NAME: &str = "examples/puzzle3d/particle_affectors.xr";
    let text = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&text, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let interpreted = program.create("ParticleAffectorsDemo")?;
    let app = ParticleAffectorsDemo::new();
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
        kind: &'static str,
        enabled: bool,
        hide: bool,
        secondary: bool,
        reverse: bool,
        layers: i64,
        visible: i64,
        variation: f64,
    }
    let base = State {
        time: 0.58,
        kind: "attractor",
        enabled: true,
        hide: false,
        secondary: false,
        reverse: false,
        layers: 1,
        visible: 3,
        variation: 0.0,
    };
    let mut render = |state: State| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing particle affectors demo")?;
        app.set_time(state.time);
        app.set_field_kind(state.kind.into());
        app.set_enabled_fields(state.enabled);
        app.set_hide(state.hide);
        app.set_secondary(state.secondary);
        app.set_reverse_order(state.reverse);
        app.set_layers(state.layers);
        app.set_visible_layers(state.visible);
        app.set_variation(state.variation);
        for (name, value) in [
            ("time", Value::Float(state.time)),
            ("field-kind", Value::String(state.kind.into())),
            ("enabled-fields", Value::Bool(state.enabled)),
            ("hide", Value::Bool(state.hide)),
            ("secondary", Value::Bool(state.secondary)),
            ("reverse-order", Value::Bool(state.reverse)),
            ("layers", Value::Int(state.layers)),
            ("visible-layers", Value::Int(state.visible)),
            ("variation", Value::Float(state.variation)),
        ] {
            interpreted.set(name, value)?;
        }
        let before = gpu.scene_draw_stats();
        let png = generated.render(&mut gpu)?.to_vec();
        assert!(png.as_slice() == dynamic.render(&mut other_gpu)?);
        let after = gpu.scene_draw_stats();
        assert_eq!(
            after.particle_affector_uploads,
            other_gpu.scene_draw_stats().particle_affector_uploads
        );
        Ok((
            xrack_assets::decode_png(&png)?,
            after.particle_draws - before.particle_draws,
            after.particle_instances - before.particle_instances,
            after.particle_affector_uploads - before.particle_affector_uploads,
        ))
    };
    let blue = |pixel: &[u8; 4]| pixel[2] > 185 && pixel[1] > 120 && pixel[0] < 120;
    let orange = |pixel: &[u8; 4]| pixel[0] > 185 && pixel[1] > 70 && pixel[2] < 112;
    let measure = |image: &xrack_assets::Raster, color: fn(&[u8; 4]) -> bool| {
        let width = image.size[0] as usize;
        let mut sum = [0, 0, 0];
        for (i, p) in image.rgba[..width * 352 * 4]
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
        {
            if color(p) {
                sum[0] += 1;
                sum[1] += i % width;
                sum[2] += i / width;
            }
        }
        [sum[0], sum[1] / sum[0].max(1), sum[2] / sum[0].max(1)]
    };

    let early = State { time: 0.1, ..base };
    let (early_image, _, _, uploads) = render(early)?;
    assert_eq!(
        uploads, 0,
        "fields which have not started use the plain particle pipeline"
    );
    let early_disabled = render(State {
        enabled: false,
        ..early
    })?
    .0;
    assert_eq!(
        early_image.rgba[..670 * 352 * 4],
        early_disabled.rgba[..670 * 352 * 4]
    );
    let unaffected = render(State {
        enabled: false,
        ..base
    })?
    .0;
    let (attracted, draws, instances, uploads) = render(base)?;
    assert_eq!((draws, instances, uploads), (1, 960, 1));
    assert!(measure(&attracted, blue)[1] > measure(&unaffected, blue)[1] + 30);
    assert_eq!(measure(&attracted, orange), measure(&unaffected, orange));
    assert_eq!(
        render(State { time: 0.72, ..base })?.3,
        0,
        "time alone retains field uniforms"
    );
    assert_eq!(
        render(base)?.0.rgba,
        attracted.rgba,
        "rewinding restores the same position"
    );
    let (other_layers, _, _, uploads) = render(State { layers: 4, ..base })?;
    assert_eq!(uploads, 0);
    assert_eq!(
        other_layers.rgba[..670 * 352 * 4],
        unaffected.rgba[..670 * 352 * 4]
    );
    let (visible, _, instances, uploads) = render(State { visible: 2, ..base })?;
    assert_eq!((instances, uploads), (480, 0));
    assert_eq!(measure(&visible, blue)[0], 0);

    let arrived = State { time: 1.15, ..base };
    let arrived_image = render(arrived)?.0;
    let center = measure(&arrived_image, blue);
    assert!(center[0] > 0 && center[1].abs_diff(373) < 4 && center[2].abs_diff(135) < 4);
    let hidden = render(State {
        hide: true,
        ..arrived
    })?
    .0;
    assert_eq!(measure(&hidden, blue)[0], 0);
    let ordered = State {
        secondary: true,
        ..arrived
    };
    let then_gravity = render(ordered)?.0;
    let then_attractor = render(State {
        reverse: true,
        ..ordered
    })?
    .0;
    assert!(measure(&then_gravity, blue)[2] > measure(&then_attractor, blue)[2] + 70);
    assert_eq!(measure(&then_attractor, blue), center);

    let later = State { time: 0.9, ..base };
    let original = render(State {
        enabled: false,
        ..later
    })?
    .0;
    let repelled = render(State {
        kind: "repeller",
        ..later
    })?
    .0;
    let gravity = render(State {
        kind: "gravity",
        ..later
    })?
    .0;
    let rotated = render(State {
        kind: "point-rotator",
        ..base
    })?
    .0;
    assert!(measure(&repelled, blue)[1] + 15 < measure(&original, blue)[1]);
    assert!(measure(&gravity, blue)[2] > measure(&original, blue)[2] + 20);
    assert!(measure(&rotated, blue)[2] > measure(&unaffected, blue)[2] + 40);
    let variation = State {
        variation: 0.35,
        ..arrived
    };
    let randomized = render(variation)?.0;
    assert!(measure(&randomized, blue)[0] > center[0] * 10);
    render(base)?;
    assert_eq!(render(variation)?.0.rgba, randomized.rgba);
    Ok(())
}

#[test]
fn shaped_particle_attractors_reuse_mesh_targets_in_both_backends() -> TestResult {
    use particle_affectors_ui::ParticleShapeAttractorDemo;

    const NAME: &str = "examples/puzzle3d/particle_affectors.xr";
    let source = std::fs::read_to_string(NAME)?;
    let compiled = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&compiled.module, NAME, None)?;
    let interpreted = program.create("ParticleShapeAttractorDemo")?;
    let app = ParticleShapeAttractorDemo::new();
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
        shape: &'static str,
        second: &'static str,
        rotation: f64,
        filled: bool,
        samples: i64,
        model: bool,
        ribbons: bool,
        following: bool,
    }
    let base = State {
        time: 0.92,
        shape: "sphere",
        second: "cylinder",
        rotation: 0.0,
        filled: false,
        samples: 0,
        model: false,
        ribbons: false,
        following: false,
    };
    let mut render = |state: State| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing shape attractor demo")?;
        app.set_time(state.time);
        app.set_shape(state.shape.into());
        app.set_second_shape(state.second.into());
        app.set_rotation(state.rotation);
        app.set_samples(state.samples);
        app.set_filled(state.filled);
        app.set_model(state.model);
        app.set_ribbons(state.ribbons);
        app.set_following(state.following);
        for (name, value) in [
            ("time", Value::Float(state.time)),
            ("shape", Value::String(state.shape.into())),
            ("second-shape", Value::String(state.second.into())),
            ("rotation", Value::Float(state.rotation)),
            ("filled", Value::Bool(state.filled)),
            ("samples", Value::Int(state.samples)),
            ("model", Value::Bool(state.model)),
            ("ribbons", Value::Bool(state.ribbons)),
            ("following", Value::Bool(state.following)),
        ] {
            interpreted.set(name, value)?;
        }
        let before = gpu.scene_draw_stats();
        let png = generated.render(&mut gpu)?.to_vec();
        assert!(
            png == dynamic.render(&mut other_gpu)?,
            "backend frames differ"
        );
        let after = gpu.scene_draw_stats();
        Ok((
            xrack_assets::decode_png(&png)?,
            after.particle_mesh_uploads - before.particle_mesh_uploads,
            after.particle_instances - before.particle_instances,
            after.particle_model_instances - before.particle_model_instances,
            after.particle_trail_dispatches - before.particle_trail_dispatches,
        ))
    };
    let region = |image: &xrack_assets::Raster, color: fn([u8; 4]) -> bool| {
        let mut bounds = [[600, 300], [0, 0]];
        let mut count = 0;
        for (index, &pixel) in image.rgba.as_chunks::<4>().0[..600 * 300]
            .iter()
            .enumerate()
        {
            if color(pixel) {
                for (axis, value) in [index % 600, index / 600].into_iter().enumerate() {
                    bounds[0][axis] = bounds[0][axis].min(value);
                    bounds[1][axis] = bounds[1][axis].max(value);
                }
                count += 1;
            }
        }
        (bounds, count)
    };
    let amber = |[r, g, b, _]: [u8; 4]| r > 178 && g > 93 && b < 98;
    let blue = |[r, g, b, _]: [u8; 4]| r < 122 && g > 144 && b > 172;
    let scene = |image: &xrack_assets::Raster| image.rgba[..600 * 300 * 4].to_vec();

    let (sphere, uploads, instances, _, _) = render(base)?;
    assert_eq!((uploads, instances), (0, 512));
    let ([[left, top], [right, bottom]], count) = region(&sphere, amber);
    assert!(
        left > 120 && right < 238 && right - left > 90 && top > 65 && bottom < 161 && count > 300
    );
    assert_eq!(
        render(base)?.2,
        0,
        "an unchanged retained frame does no particle work"
    );
    let point = render(State {
        shape: "point",
        ..base
    })?
    .0;
    assert!(region(&point, amber).1 < 30);
    let single = render(State { samples: 1, ..base })?.0;
    assert!(region(&single, amber).1 < 30);
    let filled = render(State {
        filled: true,
        ..base
    })?
    .0;
    assert_ne!(scene(&sphere), scene(&filled));
    let box_volume = render(State {
        shape: "box",
        filled: true,
        ..base
    })?
    .0;
    assert_ne!(scene(&filled), scene(&box_volume));

    let mesh = State {
        shape: "mesh",
        second: "mesh",
        ..base
    };
    let (surfaces, uploads, instances, _, _) = render(mesh)?;
    assert_eq!((uploads, instances), (2, 512));
    let ([[left, _], [right, _]], left_count) = region(&surfaces, amber);
    let ([[first, upper], [last, lower]], right_count) = region(&surfaces, blue);
    assert!(right - left > 90 && right < 275 && left_count > 300);
    assert!(last - first > 65 && lower - upper < 31 && right_count > 200);
    let moving = render(State { time: 0.4, ..mesh })?;
    assert_eq!(moving.1, 0);
    assert_ne!(scene(&surfaces), scene(&moving.0));
    let rotated = render(State {
        rotation: 52.0,
        ..mesh
    })?;
    assert_eq!(rotated.1, 0);
    assert_ne!(scene(&surfaces), scene(&rotated.0));
    assert_eq!(
        render(State {
            model: true,
            ..mesh
        })?
        .3,
        256
    );
    assert!(
        render(State {
            time: 0.71,
            ribbons: true,
            ..mesh
        })?
        .4 > 0
    );
    assert!(
        render(State {
            following: true,
            ..mesh
        })?
        .2 > 512
    );
    assert_eq!(scene(&surfaces), scene(&render(mesh)?.0));
    Ok(())
}

#[test]
fn following_particles_sample_the_source_at_birth_and_keep_their_own_lifetime() -> TestResult {
    use particle_trails_ui::ParticleFollowDemo;

    const NAME: &str = "examples/puzzle3d/particle_trails.xr";
    let source = std::fs::read_to_string(NAME)?;
    let compiled = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&compiled.module, NAME, None)?;
    let interpreted = program.create("ParticleFollowDemo")?;
    let app = ParticleFollowDemo::new();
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
        visible: bool,
        source_limit: i64,
        follower_limit: i64,
        rotated: bool,
        model: bool,
        ribbons: bool,
        tracked: bool,
        source: &'static str,
        event: &'static str,
    }
    let base = State {
        time: 0.88,
        visible: false,
        source_limit: 4096,
        follower_limit: 4096,
        rotated: false,
        model: false,
        ribbons: false,
        tracked: false,
        source: "spark",
        event: "death",
    };
    let mut render = |state: State| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing follower demo")?;
        app.set_time(state.time);
        app.set_show_source(state.visible);
        app.set_source_limit(state.source_limit);
        app.set_follower_limit(state.follower_limit);
        app.set_rotate_path(state.rotated);
        app.set_model_sparks(state.model);
        app.set_ribbons(state.ribbons);
        app.set_tracked(state.tracked);
        app.set_source_name(state.source.into());
        app.set_burst_event(state.event.into());
        for (name, value) in [
            ("time", Value::Float(state.time)),
            ("show-source", Value::Bool(state.visible)),
            ("source-limit", Value::Int(state.source_limit)),
            ("follower-limit", Value::Int(state.follower_limit)),
            ("rotate-path", Value::Bool(state.rotated)),
            ("model-sparks", Value::Bool(state.model)),
            ("ribbons", Value::Bool(state.ribbons)),
            ("tracked", Value::Bool(state.tracked)),
            ("source-name", Value::String(state.source.into())),
            ("burst-event", Value::String(state.event.into())),
        ] {
            interpreted.set(name, value)?;
        }
        let before = gpu.scene_draw_stats();
        let png = generated.render(&mut gpu)?.to_vec();
        assert_eq!(png, dynamic.render(&mut other_gpu)?);
        let after = gpu.scene_draw_stats();
        Ok((
            xrack_assets::decode_png(&png)?,
            after.particle_instances - before.particle_instances,
            after.particle_model_instances - before.particle_model_instances,
            after.particle_trail_dispatches - before.particle_trail_dispatches,
        ))
    };
    let positions = |raster: &xrack_assets::Raster, color: fn(&[u8; 4]) -> bool| {
        let mut bounds = [600_usize, 0];
        for (index, pixel) in raster.rgba.as_chunks::<4>().0[..600 * 300]
            .iter()
            .enumerate()
        {
            if color(pixel) {
                let x = index % 600;
                bounds[0] = bounds[0].min(x);
                bounds[1] = bounds[1].max(x);
            }
        }
        (bounds[0] <= bounds[1]).then_some(bounds)
    };
    let yellow = |pixel: &[u8; 4]| pixel[0] > 185 && pixel[1] > 125 && pixel[2] < 115;
    let cyan = |pixel: &[u8; 4]| pixel[0] < 135 && pixel[1] > 150 && pixel[2] > 170;
    let (image, count, _, _) = render(base)?;
    assert_eq!(count, 7);
    let [left, right] = positions(&image, yellow).ok_or("no children on the source trajectory")?;
    assert!(
        left < 183 && right > 318 && right - left > 130,
        "{left}..{right}"
    );
    assert!(positions(&image, cyan).is_none());
    assert_eq!(
        render(base)?.1,
        0,
        "the retained view skips unchanged frames"
    );
    assert_eq!(
        render(State {
            visible: true,
            ..base
        })?
        .1,
        8
    );
    assert_ne!(
        render(State {
            rotated: true,
            ..base
        })?
        .0
        .rgba,
        image.rgba
    );
    assert_ne!(
        render(State {
            tracked: true,
            ..base
        })?
        .0
        .rgba,
        image.rgba
    );
    assert_eq!(
        render(State {
            ribbons: true,
            ..base
        })?
        .3,
        1
    );
    assert!(
        positions(
            &render(State {
                source: "missing",
                ..base
            })?
            .0,
            yellow
        )
        .is_none()
    );

    let after_death = State { time: 1.51, ..base };
    let (without_source, count, _, _) = render(State {
        visible: true,
        source_limit: 0,
        ..base
    })?;
    assert_eq!(count, 7);
    assert_eq!(
        without_source.rgba[..600 * 300 * 4],
        image.rgba[..600 * 300 * 4]
    );
    assert_eq!(
        render(State {
            follower_limit: 3,
            ..base
        })?
        .1,
        3
    );

    let (image_after, count, _, _) = render(after_death)?;
    assert_eq!(count, 12);
    let [left, right] = positions(&image_after, cyan).ok_or("death did not emit")?;
    assert!(left > 375 && right < 430, "{left}..{right}");
    assert!(
        positions(&image_after, yellow).is_some(),
        "children outlive their source"
    );
    assert_eq!(
        render(State {
            model: true,
            ..after_death
        })?
        .2,
        7
    );
    assert_eq!(
        render(State {
            source_limit: 0,
            follower_limit: 2,
            model: true,
            ..after_death
        })?
        .2,
        2
    );
    let [left, right] = positions(
        &render(State {
            time: 0.26,
            event: "birth",
            ..base
        })?
        .0,
        cyan,
    )
    .ok_or("birth did not emit")?;
    assert!(left > 125 && right < 180, "{left}..{right}");
    assert_eq!(render(State { time: 2.4, ..base })?.1, 0);
    assert_eq!(
        render(base)?.0.rgba,
        image.rgba,
        "rewinding rebuilds the same frame"
    );
    Ok(())
}

#[test]
fn particle_trails_follow_curves_rewind_and_fade_after_life_in_both_backends() -> TestResult {
    use particle_trails_ui::ParticleTrailsDemo;

    const NAME: &str = "examples/puzzle3d/particle_trails.xr";
    let text = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&text, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let interpreted = program.create("ParticleTrailsDemo")?;
    let app = ParticleTrailsDemo::new();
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
        segments: i64,
        history: f64,
        rotate: bool,
        retain: bool,
    }
    let base = State {
        time: 0.9,
        segments: 12,
        history: 0.8,
        rotate: false,
        retain: true,
    };
    let mut render = |state: State| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing particle trails demo")?;
        app.set_time(state.time);
        app.set_segments(state.segments);
        app.set_history(state.history);
        app.set_rotate_trails(state.rotate);
        app.set_retain_trails(state.retain);
        for (name, value) in [
            ("time", Value::Float(state.time)),
            ("segments", Value::Int(state.segments)),
            ("history", Value::Float(state.history)),
            ("rotate-trails", Value::Bool(state.rotate)),
            ("retain-trails", Value::Bool(state.retain)),
        ] {
            interpreted.set(name, value)?;
        }
        let before = gpu.scene_draw_stats();
        let png = generated.render(&mut gpu)?.to_vec();
        assert!(png.as_slice() == dynamic.render(&mut other_gpu)?);
        let after = gpu.scene_draw_stats();
        Ok((
            xrack_assets::decode_png(&png)?,
            after.particle_draws - before.particle_draws,
            after.particle_instances - before.particle_instances,
            after.particle_trail_segments - before.particle_trail_segments,
        ))
    };
    let blue = |pixel: &[u8; 4]| pixel[2] > 155 && pixel[1] > 105 && pixel[0] < 120;
    let bounds = |image: &xrack_assets::Raster| {
        let width = image.size[0] as usize;
        let mut min = width;
        let mut max = 0;
        for (i, pixel) in image.rgba[..width * 352 * 4]
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
        {
            let x = i % width;
            // The labels at the left of this demo overlap the viewport.
            if x >= 100 && blue(pixel) {
                min = min.min(x);
                max = max.max(x);
            }
        }
        (min <= max).then_some((min, max))
    };
    let y_midpath = |image: &xrack_assets::Raster| {
        let width = image.size[0] as usize;
        let mut sum = 0;
        let mut count = 0;
        for y in 0..352 {
            for x in 308..327 {
                if blue(&image.rgba.as_chunks::<4>().0[x + y * width]) {
                    sum += y;
                    count += 1;
                }
            }
        }
        assert!(count > 10);
        sum / count
    };

    let (curve, draws, instances, segments) = render(base)?;
    assert_eq!((draws, instances, segments), (2, 2, 12));
    assert_eq!(render(base)?.1, 0);
    let ((left, right), (short_left, short_right)) = (
        bounds(&curve).ok_or("missing curve")?,
        bounds(
            &render(State {
                history: 0.35,
                ..base
            })?
            .0,
        )
        .ok_or("missing short trail")?,
    );
    assert!(right - left > 130 && short_left > left + 55 && right.abs_diff(short_right) < 3);
    let (chord, _, _, segments) = render(State {
        segments: 1,
        ..base
    })?;
    assert_eq!(segments, 1);
    assert!(y_midpath(&curve) + 15 < y_midpath(&chord));
    let (points, draws, _, segments) = render(State {
        segments: 0,
        ..base
    })?;
    assert_eq!((draws, segments), (1, 0));
    let (point_min, point_max) = bounds(&points).ok_or("missing point sprite")?;
    assert!(point_max - point_min < 17);

    let rotated = render(State {
        rotate: true,
        ..base
    })?
    .0;
    assert_ne!(rotated.rgba[..670 * 352 * 4], curve.rgba[..670 * 352 * 4]);
    assert_eq!(render(base)?.0.rgba, curve.rgba);
    let early = render(State { time: 0.0, ..base })?.0;
    assert!(
        bounds(&early).is_none(),
        "a newborn particle has no prior trail"
    );

    let end = render(State { time: 1.25, ..base })?.0;
    let (faded, _, instances, segments) = render(State { time: 1.45, ..base })?;
    assert_eq!((instances, segments), (2, 12));
    let (_, end_x) = bounds(&end).ok_or("missing trail at end of life")?;
    let (_, faded_x) = bounds(&faded).ok_or("missing retained trail")?;
    assert!(
        end_x.abs_diff(faded_x) <= 2,
        "retained trail holds its terminal geometry"
    );
    let energy = |image: &xrack_assets::Raster| -> u32 {
        image.rgba[..670 * 352 * 4]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| u32::from(p[2].saturating_sub(100)))
            .sum()
    };
    assert!(energy(&faded) < energy(&end));
    assert!(
        bounds(
            &render(State {
                time: 1.45,
                retain: false,
                ..base
            })?
            .0
        )
        .is_none()
    );
    let (expired, _, instances, segments) = render(State { time: 1.96, ..base })?;
    assert_eq!((instances, segments), (1, 0));
    assert!(bounds(&expired).is_none());
    Ok(())
}
