use crate::*;

#[test]
fn scoped_lights_follow_subtrees_and_keep_geometry_batched_in_both_backends() -> TestResult {
    use light_scope_ui::LightScopeDemo;

    const SOURCE: &str = "examples/puzzle3d/light_scope.xr";
    let compiled = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &compiled.module,
        SOURCE,
        None,
    )?;
    let dynamic = program.create("LightScopeDemo")?;
    let generated = LightScopeDemo::new();
    let weak = generated.as_weak();
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let make_gpu = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut preview_gpu) = (make_gpu()?, make_gpu()?);
    let draw = |view: &mut PreviewScene, gpu: &mut Renderer| -> TestResult<_> {
        let before = gpu.scene_draw_stats().color_draws;
        let png = view.render(gpu)?.to_vec();
        let (node, _) = inspect(view)?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = node.properties.get("model")
        else {
            return Err("missing scene model".into());
        };
        let (lights, _, _) = xrack_runtime::scene3d::viewport_lighting(node, Some(model), 1);
        let stats = gpu.scene_draw_stats();
        Ok((
            png,
            model.clone(),
            lights,
            [
                gpu.scene_mesh_uploads(),
                gpu.scene_instance_uploads(),
                stats.light_buffer_uploads,
                gpu.scene_shadow_passes(),
                stats.color_draws - before,
            ],
        ))
    };
    let mut render = |scope, reparent| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing light scope demo")?;
        app.set_scope_mode(scope);
        app.set_reparent(reparent);
        dynamic.set("scope-mode", Value::Int(scope))?;
        dynamic.set("reparent", Value::Bool(reparent))?;
        let (png, model, lights, work) = draw(&mut aot, &mut gpu)?;
        let (other, preview_model, preview_lights, preview_work) =
            draw(&mut interpreted, &mut preview_gpu)?;
        assert!(
            png == other,
            "AOT and interpreter disagree in scope mode {scope}"
        );
        assert_eq!(model, preview_model);
        assert_eq!(lights, preview_lights);
        assert_eq!(work, preview_work);
        let image = xrack_assets::decode_png(&png)?;
        let pixels = image.rgba.as_chunks::<4>().0;
        let colors = [[153, 76], [277, 76], [153, 128]].map(|[x, y]| {
            let [r, _, b, _] = pixels[y * 432 + x];
            r > b
        });
        if let Some(key) = lights.as_ref().and_then(|lights| lights.get(1)) {
            for (id, expected) in ["left-plate", "right-plate", "left-leaf"]
                .into_iter()
                .zip(colors)
            {
                let object = model
                    .objects()
                    .iter()
                    .find(|object| object.id == id)
                    .ok_or("missing demo object")?;
                assert_eq!(
                    key.scope.contains(object.lighting_index()),
                    expected,
                    "{id}"
                );
            }
        }
        Ok((colors, work))
    };
    let (left, initial) = render(0, false)?;
    assert_eq!(left, [true, false, true]);
    assert_eq!(
        initial[3..],
        [0, 1],
        "scoped objects stay in one draw with no real-time shadow pass"
    );
    let (right, changed) = render(1, false)?;
    assert_eq!(right, [false, true, false]);
    assert_eq!(
        changed[..2],
        initial[..2],
        "rescoping reuses mesh and instance buffers"
    );
    assert_eq!(changed[2..], [initial[2] + 1, 0, 1]);
    let (all, global) = render(2, false)?;
    assert_eq!(all, [true; 3]);
    assert!(
        global[3] > 0,
        "unscoped lights can render real-time shadows"
    );
    assert_eq!(global[..2], initial[..2]);
    assert_eq!(
        render(3, false)?.0,
        [false; 3],
        "an unresolved scope lights nothing"
    );
    assert_eq!(
        render(0, true)?.0,
        [true, false, false],
        "grandchild follows its new parent"
    );
    Ok(())
}

#[test]
fn gpu_sprites_scrub_batch_and_share_opaque_depth_in_both_backends() -> TestResult {
    use particles_ui::ParticleDemo;

    const NAME: &str = "examples/puzzle3d/particles.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let interpreted = program.create("ParticleDemo")?;
    let app = ParticleDemo::new();
    let weak = app.as_weak();
    let mut generated = PreviewScene::new(Box::new(app));
    let mut dynamic = PreviewScene::new(Box::new(interpreted.clone()));
    let new_renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut other_gpu) = (new_renderer()?, new_renderer()?);

    #[derive(Clone, Copy)]
    struct State {
        time: f64,
        layers: i64,
        emission: f64,
        cover: bool,
        enabled: bool,
        weighted: bool,
        msaa: bool,
        hdr: bool,
    }
    let base = State {
        time: 0.65,
        layers: 3,
        emission: 100.0,
        cover: true,
        enabled: true,
        weighted: true,
        msaa: false,
        hdr: false,
    };
    let mut render = |state: State| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing particle demo")?;
        app.set_time(state.time);
        app.set_layers(state.layers);
        app.set_emission(state.emission);
        app.set_cover(state.cover);
        app.set_emitting(state.enabled);
        app.set_weighted(state.weighted);
        app.set_msaa(state.msaa);
        app.set_hdr(state.hdr);
        for (name, value) in [
            ("time", Value::Float(state.time)),
            ("layers", Value::Int(state.layers)),
            ("emission", Value::Float(state.emission)),
            ("cover", Value::Bool(state.cover)),
            ("emitting", Value::Bool(state.enabled)),
            ("weighted", Value::Bool(state.weighted)),
            ("msaa", Value::Bool(state.msaa)),
            ("hdr", Value::Bool(state.hdr)),
        ] {
            interpreted.set(name, value)?;
        }
        let before = gpu.scene_draw_stats();
        let mesh_uploads = gpu.scene_mesh_uploads();
        let png = generated.render(&mut gpu)?.to_vec();
        assert!(png.as_slice() == dynamic.render(&mut other_gpu)?);
        let after = gpu.scene_draw_stats();
        let scene = xrack_assets::decode_png(&png)?.rgba[..620 * 330 * 4].to_vec();
        Ok((
            scene,
            after.particle_draws - before.particle_draws,
            after.particle_instances - before.particle_instances,
            gpu.scene_mesh_uploads() - mesh_uploads,
            after.viewport_renders - before.viewport_renders,
        ))
    };

    let count_orange = |image: &[u8]| {
        image
            .chunks_exact(4)
            .filter(|rgba| rgba[0] > rgba[2].saturating_add(35))
            .count()
    };
    let count_cyan = |image: &[u8]| {
        image
            .chunks_exact(4)
            .filter(|rgba| rgba[1] > rgba[0].saturating_add(35))
            .count()
    };
    let (first, draws, instances, _, _) = render(base)?;
    assert_eq!((draws, instances), (1, 125));
    let (unchanged, draws, _, _, _) = render(base)?;
    assert_eq!(first, unchanged);
    assert_eq!(draws, 0, "a stationary view reuses its completed texture");

    let (moved, draws, instances, geometry_uploads, _) = render(State { time: 0.91, ..base })?;
    assert_ne!(first, moved);
    assert_eq!((draws, instances, geometry_uploads), (1, 151, 0));
    assert_eq!(
        first,
        render(base)?.0,
        "rewinding reconstructs the same sprites"
    );
    assert_eq!((0, 0), {
        let (_, draws, instances, _, _) = render(State { time: 0.0, ..base })?;
        (draws, instances)
    });
    let (expired, _, instances, _, _) = render(State {
        time: 2.0,
        emission: 0.0,
        ..base
    })?;
    assert_eq!(instances, 0, "burst expires at the end of its lifetime");
    assert_eq!(
        expired,
        render(State {
            enabled: false,
            ..base
        })?
        .0
    );
    let (disabled, _, _, _, viewport_renders) = render(State {
        enabled: false,
        time: 30.0,
        ..base
    })?;
    assert_eq!(expired, disabled);
    assert_eq!(
        viewport_renders, 0,
        "the clock is irrelevant with no emitters"
    );

    let (open, draws, _, _, _) = render(State {
        cover: false,
        ..base
    })?;
    assert_eq!(
        draws, 1,
        "a particle-only view records its own depth and color"
    );
    assert!(
        count_orange(&first) + 50 < count_orange(&open),
        "opaque cover tests sprite depth"
    );
    assert!(count_cyan(&open) > 100);
    let (cyan, draws, instances, _, _) = render(State { layers: 2, ..base })?;
    assert_eq!((draws, instances), (1, 60));
    assert_eq!(count_orange(&cyan), 0);
    assert_eq!(count_cyan(&open), count_cyan(&cyan));

    let (hdr, draws, instances, _, _) = render(State {
        msaa: true,
        hdr: true,
        ..base
    })?;
    assert_eq!((draws, instances), (1, 125));
    assert_ne!(hdr, first);
    let (source_over, draws, instances, _, _) = render(State {
        weighted: false,
        msaa: true,
        ..base
    })?;
    assert_eq!((draws, instances), (1, 125));
    assert!(count_cyan(&source_over) > 100);
    let (_, draws, instances, _, _) = render(State {
        emission: 10000.0,
        ..base
    })?;
    assert_eq!((draws, instances), (1, 4096 + 60));

    let invalid = source
        .replace("velocity-spread: vector3d", "velocity-spread: string")
        .replace("Vector3D.new(1.3, 1.6, 0.8)", r#""invalid""#)
        .replace("Vector3D.new(3, 2.4, 1)", r#""invalid""#);
    let diagnostic = match xrack_compiler::prepare_preview(&invalid, NAME, Default::default()) {
        Ok(_) => return Err("invalid emitter schema accepted".into()),
        Err(diagnostic) => diagnostic,
    };
    assert!(
        diagnostic
            .to_string()
            .contains("requires a vector3d field named `velocity-spread`")
    );
    Ok(())
}

#[test]
fn physics_clock_batches_and_interpolates_in_both_backends() -> TestResult {
    use physics_clock_ui::PhysicsClockDemo;
    use std::time::{Duration, Instant};
    const NAME: &str = "examples/puzzle3d/physics_clock.xr";
    let source = std::fs::read_to_string(NAME)?;
    let module = xrack_compiler::prepare_preview(&source, NAME, Default::default())?.module;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&module, NAME, None)?;
    let interpreted = program.create("PhysicsClockDemo")?;
    let demo = PhysicsClockDemo::new();
    let weak = demo.as_weak();
    let mut aot_view = PreviewScene::new(Box::new(demo));
    let mut interpreted_view = PreviewScene::new(Box::new(interpreted.clone()));
    let mut demo = weak.upgrade().ok_or("missing PhysicsClockDemo")?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let exact = |demo: &PhysicsClockDemo| -> TestResult {
        for (name, value) in [
            ("steps", Value::Int(demo.get_steps())),
            ("rendered-frames", Value::Int(demo.get_rendered_frames())),
            ("frame-delta", Value::Float(demo.get_frame_delta())),
            ("frame-elapsed", Value::Float(demo.get_frame_elapsed())),
            ("entered", Value::Int(demo.get_entered())),
            ("exited", Value::Int(demo.get_exited())),
            ("world-running", Value::Bool(demo.get_world_running())),
            ("scale", Value::Float(demo.get_scale())),
            ("simulated", Value::Float(demo.get_simulated())),
            ("dropped", Value::Float(demo.get_dropped())),
            ("alpha", Value::Float(demo.get_alpha())),
            ("actual", Value::Point3D(demo.get_actual())),
            ("drawn", Value::Point3D(demo.get_drawn())),
            ("yaw-pitch-roll", Value::Vector3D(demo.get_yaw_pitch_roll())),
        ] {
            assert_eq!(interpreted.get(name)?, value, "{name}");
        }
        Ok(())
    };
    let advance = |demo: &mut PhysicsClockDemo, time, limit| -> TestResult {
        demo.invoke_frame(time, limit);
        interpreted.invoke("frame", &[Value::Float(time), Value::Int(limit)])?;
        exact(demo)
    };
    let mut render_pair = || -> TestResult {
        assert_eq!(
            aot_view.render(&mut renderer)?,
            interpreted_view.render(&mut renderer)?
        );
        Ok(())
    };
    demo.invoke_reset();
    interpreted.invoke("reset", &[])?;
    for elapsed in [0.041, 0.05, 0.029] {
        advance(&mut demo, elapsed, 8)?;
    }
    assert_eq!(demo.get_steps(), 1);
    assert_eq!(demo.get_alpha(), 0.0);
    assert_eq!(demo.get_drawn().x, -2.0);
    let committed = demo.get_actual().x;
    advance(&mut demo, 0.06, 8)?;
    assert_eq!(demo.get_steps(), 0);
    assert_eq!(demo.get_actual().x, committed);
    assert!((demo.get_drawn().x - (committed - 2.0) / 2.0).abs() < 1e-6);
    assert!((demo.get_yaw_pitch_roll().x - demo.get_actual_yaw().x * 0.5).abs() < 1e-5);
    render_pair()?;

    demo.invoke_reset();
    interpreted.invoke("reset", &[])?;
    advance(&mut demo, 1.37, 8)?;
    assert_eq!(
        (demo.get_steps(), demo.get_entered(), demo.get_exited()),
        (8, 1, 1)
    );
    assert!((demo.get_dropped() - 0.36).abs() < 1e-12);
    assert!((demo.get_simulated() - 0.96).abs() < 1e-12);
    render_pair()?;

    demo.invoke_pause(false);
    interpreted.invoke("pause", &[Value::Bool(false)])?;
    let paused = demo.get_drawn();
    advance(&mut demo, 10.0, 8)?;
    assert_eq!(demo.get_steps(), 0);
    assert_eq!(demo.get_drawn(), paused);
    demo.invoke_manual();
    interpreted.invoke("manual", &[])?;
    exact(&demo)?;
    assert_eq!((demo.get_entered(), demo.get_exited()), (1, 1));
    assert_eq!(demo.get_drawn(), demo.get_actual());
    render_pair()?;

    demo.invoke_pause(true);
    interpreted.invoke("pause", &[Value::Bool(true)])?;
    demo.invoke_slow(0.5);
    interpreted.invoke("slow", &[Value::Float(0.5)])?;
    advance(&mut demo, 0.24, 8)?;
    assert_eq!(demo.get_steps(), 1);

    demo.invoke_start_realtime();
    interpreted.invoke("start-realtime", &[])?;
    render_pair()?;
    assert_eq!(demo.get_rendered_frames(), 0);
    let now = Instant::now();
    for (millis, frame, delta, steps) in [
        (0, 1, 0.0, 0),
        (40, 2, 0.04, 0),
        (120, 3, 0.08, 1),
        (120, 3, 0.08, 1),
        (180, 4, 0.06, 0),
    ] {
        let at = now + Duration::from_millis(millis);
        aot_view.advance_at(&mut renderer, at);
        interpreted_view.advance_at(&mut renderer, at);
        exact(&demo)?;
        assert_eq!(demo.get_rendered_frames(), frame);
        assert_eq!(demo.get_frame_delta(), delta);
        assert!(
            (demo.get_frame_elapsed() - Duration::from_millis(millis).as_secs_f64()).abs() < 1e-12
        );
        assert_eq!(demo.get_steps(), steps);
        assert_eq!(
            aot_view.draw_prepared(&mut renderer)?,
            interpreted_view.draw_prepared(&mut renderer)?
        );
    }
    assert!(aot_view.next_frame_delay().is_some());
    assert!(interpreted_view.next_frame_delay().is_some());
    demo.invoke_pause(false);
    interpreted.invoke("pause", &[Value::Bool(false)])?;
    let paused = now + Duration::from_secs(3);
    aot_view.advance_at(&mut renderer, paused);
    interpreted_view.advance_at(&mut renderer, paused);
    exact(&demo)?;
    assert_eq!(demo.get_rendered_frames(), 4);
    assert_eq!(demo.get_simulated(), 0.12);
    demo.invoke_pause(true);
    interpreted.invoke("pause", &[Value::Bool(true)])?;
    let resumed = paused + Duration::from_secs(3);
    aot_view.advance_at(&mut renderer, resumed);
    interpreted_view.advance_at(&mut renderer, resumed);
    exact(&demo)?;
    assert_eq!(demo.get_rendered_frames(), 1);
    assert_eq!(demo.get_frame_delta(), 0.0);
    assert_eq!(demo.get_simulated(), 0.12);
    Ok(())
}

#[test]
fn lightmaps_keep_the_original_chart_and_batch_distinct_atlas_regions() -> TestResult {
    use lightmaps_ui::LightmapsDemo;

    const NAME: &str = "examples/puzzle3d/lightmaps.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("LightmapsDemo")?;
    let app = LightmapsDemo::new();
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
    struct State {
        baked: bool,
        full: bool,
        live: f64,
        gain: f64,
        chart: bool,
        swap: bool,
        msaa: bool,
        ssgi: bool,
    }
    struct Frame {
        view: Vec<u8>,
        draws: u64,
        instances: u64,
        baked: u64,
        uploads: u64,
        compacted: u64,
        ssgi: u64,
    }
    let initial = State {
        baked: true,
        full: true,
        live: 0.0,
        gain: 2.6,
        chart: true,
        swap: false,
        msaa: false,
        ssgi: false,
    };
    let mut draw = |state: State| -> TestResult<Frame> {
        let mut app = weak.upgrade().ok_or("missing lightmap demo")?;
        app.set_baked(state.baked);
        app.set_full_diffuse(state.full);
        app.set_live_light(state.live);
        app.set_gain(state.gain);
        app.set_chart(state.chart);
        app.set_swap_tiles(state.swap);
        app.set_msaa(state.msaa);
        app.set_ssgi(state.ssgi);
        for (name, value) in [
            ("baked", Value::Bool(state.baked)),
            ("full-diffuse", Value::Bool(state.full)),
            ("live-light", Value::Float(state.live)),
            ("gain", Value::Float(state.gain)),
            ("chart", Value::Bool(state.chart)),
            ("swap-tiles", Value::Bool(state.swap)),
            ("msaa", Value::Bool(state.msaa)),
            ("ssgi", Value::Bool(state.ssgi)),
        ] {
            dynamic.set(name, value)?;
        }
        let before = gpu.scene_draw_stats();
        let image = aot.render(&mut gpu)?.to_vec();
        assert!(
            image.as_slice() == interpreted.render(&mut preview_gpu)?,
            "{state:?}"
        );
        let after = gpu.scene_draw_stats();
        Ok(Frame {
            view: xrack_assets::decode_png(&image)?.rgba[..600 * 340 * 4].to_vec(),
            draws: after.color_draws - before.color_draws,
            instances: after.color_instances - before.color_instances,
            baked: after.lightmapped_draws - before.lightmapped_draws,
            uploads: after.lightmap_uploads,
            compacted: after.color_compaction_uploads - before.color_compaction_uploads,
            ssgi: after.screen_indirect_resolves - before.screen_indirect_resolves,
        })
    };
    let colors = |image: &Frame, left: bool| {
        let mut warm = 0;
        let mut cool = 0;
        let mut min = u8::MAX;
        let mut max = 0;
        for y in 70..270 {
            let range = if left { 38..282 } else { 318..562 };
            for x in range {
                let offset = 4 * (y * 600 + x);
                let [r, g, b] = [0, 1, 2].map(|channel| image.view[offset + channel]);
                if r > g.saturating_add(20) && r > b.saturating_add(26) {
                    warm += 1;
                    min = min.min(r);
                    max = max.max(r);
                }
                if b > r.saturating_add(40) && b > g.saturating_add(20) {
                    cool += 1;
                }
            }
        }
        [warm, cool, usize::from(max.saturating_sub(min))]
    };

    let first = draw(initial)?;
    assert_eq!([first.draws, first.instances, first.baked], [1, 2, 1]);
    assert_eq!(
        first.compacted, 1,
        "the offscreen instance fragments the draw"
    );
    assert_eq!(first.uploads, 1, "both atlas regions share the texture");
    let left = colors(&first, true);
    let right = colors(&first, false);
    assert!(left[0] > 3000 && right[1] > 3000, "{left:?} {right:?}");
    assert!(
        left[2] > 45,
        "the dedicated chart preserves the baked light and shadow gradient"
    );
    let cached = draw(initial)?;
    assert_eq!([cached.draws, cached.baked, cached.uploads], [0, 0, 1]);
    assert!(cached.view == first.view);

    let swapped = draw(State {
        swap: true,
        ..initial
    })?;
    assert!(colors(&swapped, true)[1] > 3000 && colors(&swapped, false)[0] > 3000);
    assert_eq!([swapped.draws, swapped.uploads], [1, 1]);
    let full_with_live = draw(State {
        live: 2.0,
        ..initial
    })?;
    assert!(
        full_with_live.view == first.view,
        "a diffuse bake replaces live diffuse on matte geometry"
    );
    let indirect = State {
        full: false,
        ..initial
    };
    let indirect_unlit = draw(indirect)?;
    let indirect_lit = draw(State {
        live: 2.0,
        ..indirect
    })?;
    let lit_pixels = indirect_lit
        .view
        .iter()
        .zip(&indirect_unlit.view)
        .filter(|(after, before)| **after > before.saturating_add(20))
        .count();
    assert!(
        lit_pixels > 5000,
        "an indirect bake keeps additional direct lighting"
    );

    let uncharted = State {
        chart: false,
        ..initial
    };
    let chartless = draw(uncharted)?;
    let no_bake = draw(State {
        baked: false,
        ..uncharted
    })?;
    assert_eq!(chartless.baked, 0);
    assert!(chartless.view == no_bake.view);
    let zero = draw(State {
        gain: 0.0,
        ..initial
    })?;
    assert_eq!(zero.baked, 0);

    // Compare below display clipping to isolate SSGI's lighting contribution.
    // Its linear intermediate resolves overbright MSAA samples before clamping.
    let combined = State {
        msaa: true,
        gain: 1.0,
        ..initial
    };
    let msaa = draw(combined)?;
    let with_ssgi = draw(State {
        ssgi: true,
        ..combined
    })?;
    assert_eq!(
        [with_ssgi.baked, with_ssgi.ssgi, with_ssgi.uploads],
        [1, 1, 1]
    );
    assert!(
        with_ssgi
            .view
            .iter()
            .zip(&msaa.view)
            .all(|(a, b)| a.abs_diff(*b) <= 1),
        "SSGI preserves the stored illumination of baked receivers"
    );
    eprintln!(
        "Shared atlas produced {} warm and {} cool pixels in one draw",
        left[0], right[1]
    );
    Ok(())
}

#[test]
fn authored_instance_tables_share_the_prototype_and_keep_row_identity() -> TestResult {
    use instance_table_ui::InstanceTableDemo;
    use xrack_runtime::Color;

    const NAME: &str = "examples/puzzle3d/instance_table.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("InstanceTableDemo")?;
    let generated = InstanceTableDemo::new();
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
    struct Frame {
        shift: f64,
        color: Color,
        pickable: bool,
        far: bool,
        imported: bool,
        phase: f64,
    }
    let original = Frame {
        shift: 0.0,
        color: Color(0xed9768ff),
        pickable: true,
        far: false,
        imported: false,
        phase: 0.0,
    };
    let mut render = |frame: Frame| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing authored instance demo")?;
        app.set_shift(frame.shift);
        app.set_left_color(frame.color);
        app.set_left_pickable(frame.pickable);
        app.set_far(frame.far);
        app.set_imported(frame.imported);
        app.set_phase(frame.phase);
        for (property, value) in [
            ("shift", Value::Float(frame.shift)),
            ("left-color", Value::Color(frame.color)),
            ("left-pickable", Value::Bool(frame.pickable)),
            ("far", Value::Bool(frame.far)),
            ("imported", Value::Bool(frame.imported)),
            ("phase", Value::Float(frame.phase)),
        ] {
            dynamic.set(property, value)?;
        }
        let before = gpu.scene_draw_stats();
        let png = aot.render(&mut gpu)?.to_vec();
        let after = gpu.scene_draw_stats();
        assert_eq!(png.as_slice(), interpreted.render(&mut preview_gpu)?);
        let hit = app.get_left_hit();
        assert_eq!(Value::Hit3D(hit.clone()), dynamic.get("left-hit")?);

        let (view, _) = inspect(&aot)?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model")
        else {
            return Err("missing projected instance table".into());
        };
        let stride = if frame.imported { 33 } else { 1 };
        assert_eq!(model.len(), 3 * stride);
        assert_eq!(model[0].id, "left");
        assert_eq!(model[stride].id, "right");
        assert_eq!(model[2 * stride].id, "remote");
        let (Mesh3D::Imported(left), Mesh3D::Imported(right)) =
            (&model[0].mesh, &model[stride].mesh)
        else {
            return Err("missing shared styled mesh".into());
        };
        assert!(std::sync::Arc::ptr_eq(left, right));
        assert_eq!(model[0].color, frame.color);
        assert_eq!(model[stride].color, Color(0x74bfe9ff));
        let left_origin = model[0].transform_rows().map(|row| row[3]);
        assert!(
            (left_origin[0]
                - (-1.3
                    + if frame.imported {
                        -2.0 + frame.phase as f32
                    } else {
                        0.0
                    }))
            .abs()
                < 0.001
        );
        assert_eq!(left_origin[1], frame.shift as f32);

        if !frame.imported {
            use xrack_runtime::{Point3D, Vector3D, scene3d::ray_hit};
            for (id, row, x, y) in [("right", 5, 1.3, frame.shift), ("remote", 6, 60.0, 0.0)] {
                let ray = ray_hit(
                    model,
                    Point3D::new(x, y, 8.0),
                    Vector3D::new(0.0, 0.0, -1.0),
                    16.0,
                    None,
                );
                assert_eq!((&*ray.object_id, ray.row_index), (id, row));
            }
            assert!(app.get_center_hit().is_empty());
            let wanted_hit = frame.pickable && frame.shift == 0.0 && !frame.far;
            assert_eq!(hit.valid, wanted_hit);
            if wanted_hit {
                assert_eq!((&*hit.object_id, hit.row_index), ("left", 4));
            }
            let camera = model
                .camera("eye", [640.0, 320.0])
                .ok_or("missing named camera")?;
            let selected = model.geometry(&camera);
            assert_eq!(selected[0].id, "left");
            assert_eq!(
                selected[0].mesh.vertices().len() == model[0].mesh.vertices().len(),
                !frame.far
            );
            assert_eq!(after.color_instances - before.color_instances, 2);
            assert_eq!(after.color_draws - before.color_draws, 1);
        }
        Ok((png, gpu.scene_mesh_uploads()))
    };

    let (base, uploads) = render(original)?;
    let (tinted, after_color) = render(Frame {
        color: Color(0xade076ff),
        ..original
    })?;
    assert_ne!(base, tinted);
    assert_eq!(uploads, after_color);
    let (moved, after_move) = render(Frame {
        shift: 1.0,
        ..original
    })?;
    assert_ne!(base, moved);
    assert_eq!(uploads, after_move);
    let (unpickable, after_pick) = render(Frame {
        pickable: false,
        ..original
    })?;
    assert_eq!(base, unpickable);
    assert_eq!(uploads, after_pick);
    render(Frame {
        far: true,
        ..original
    })?;
    let (rig, rig_uploads) = render(Frame {
        imported: true,
        ..original
    })?;
    let (animated, animated_uploads) = render(Frame {
        imported: true,
        phase: 1.0,
        ..original
    })?;
    assert_ne!(rig, animated);
    assert_eq!(rig_uploads, animated_uploads);
    Ok(())
}

#[test]
fn file_instance_tables_share_xml_and_qtir_placements_and_prefixes() -> TestResult {
    use file_instances_ui::FileInstancesDemo;
    use xrack_runtime::{Color, Point3D, Vector3D};

    const NAME: &str = "examples/puzzle3d/file_instances.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("FileInstancesDemo")?;
    let generated = FileInstancesDemo::new();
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
    let mut frame = |binary, limit: i64, offset| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing file instances demo")?;
        app.set_binary(binary);
        app.set_limit(limit);
        app.set_offset(offset);
        for (name, value) in [
            ("binary", Value::Bool(binary)),
            ("limit", Value::Int(limit)),
            ("offset", Value::Float(offset)),
        ] {
            dynamic.set(name, value)?;
        }
        let table = app.get_table();
        assert!(table.is_loaded() && table.count() == 3);
        assert_eq!(dynamic.get("table")?, Value::InstanceTable3D(table.clone()));
        let source = app.get_source_instance();
        assert_eq!(
            dynamic.get("source-instance")?,
            Value::Instance3D(source.clone())
        );
        assert!(source.valid);
        assert_eq!(
            (
                source.row_index,
                source.mesh_node_index,
                source.instance_index
            ),
            (-1, -1, 2)
        );
        assert_eq!(source.origin, Point3D::new(2.0, 0.0, 0.0));
        assert_eq!(source.axis_x, Vector3D::new(f64::from(-0.45_f32), 0.0, 0.0));
        assert_eq!(source.color, Color(0x0000ffff));
        let expected = if limit < 0 { 3 } else { limit.min(3) };
        let before = gpu.scene_draw_stats();
        let image = aot.render(&mut gpu)?.to_vec();
        assert_eq!(image.as_slice(), interpreted.render(&mut preview_gpu)?);
        if expected == 2 {
            assert_eq!(image.as_slice(), aot.render(&mut renderer()?)?);
        }
        let after = gpu.scene_draw_stats();
        assert_eq!(
            after.color_draws - before.color_draws,
            2 * (u64::from(expected != 0) + u64::from(expected == 3))
        );
        assert_eq!(
            after.color_instances - before.color_instances,
            2 * expected as u64
        );

        let model = app.get_snapshot();
        let hit = app.get_exact();
        assert_eq!(dynamic.get("exact")?, Value::Hit3D(hit.clone()));
        assert_eq!(hit.valid, expected != 0);
        let first = app.get_first();
        assert_eq!(first.valid, expected != 0);
        assert_eq!(dynamic.get("first")?, Value::Instance3D(first.clone()));
        assert!(!model.instance([1, -1, expected]).valid);
        let mirror_hit = app.get_mirror_hit();
        assert_eq!(dynamic.get("mirror-hit")?, Value::Hit3D(mirror_hit.clone()));
        assert_eq!(mirror_hit.valid, expected == 3);
        if expected > 0 {
            assert_eq!(
                (hit.row_index, hit.mesh_node_index, hit.instance_index),
                (1, -1, 0)
            );
            assert_eq!(first.origin, Point3D::new(-2.0 + offset, 1.0, 0.0));
            assert_eq!(first.color, Color(0xff0000ff));
            assert_eq!(first.data_w, 0.5);
            let second_row = model.instance([2, -1, 0]);
            assert_eq!(second_row.origin, Point3D::new(-2.0 + offset, -1.0, 0.0));
            assert_eq!(second_row.color, first.color);
            assert_eq!(second_row.data_w, first.data_w);
        }
        if expected == 3 {
            let rotated = model.instance([1, -1, 1]);
            assert_eq!(rotated.axis_x, Vector3D::new(f64::from(-0.4f32), 0.0, 0.0));
            assert_eq!(rotated.axis_y, Vector3D::new(0.0, f64::from(-0.6f32), 0.0));
            assert_eq!(rotated.color, Color(0x00ff00ff));
            let mirrored = model.instance([2, -1, 2]);
            assert!(mirrored.valid);
            assert_eq!(
                mirrored.axis_x,
                Vector3D::new(f64::from(-0.45f32), 0.0, 0.0)
            );
            assert_eq!(mirrored.color, Color(0x0000ffff));
            assert_eq!((mirror_hit.row_index, mirror_hit.instance_index), (2, 2));
            assert!(mirror_hit.normal.z > 0.99);
        }
        Ok((image, table, gpu.scene_mesh_uploads(), after))
    };

    let viewport = |png: &[u8]| -> TestResult<Vec<u8>> {
        let raster = xrack_assets::decode_png(png)?;
        Ok(raster.rgba[..282 * 4 * raster.size[0] as usize].to_vec())
    };
    let (_, _, positive_uploads, _) = frame(false, 1, 0.0)?;
    let (xml, table, uploads, _) = frame(false, -1, 0.0)?;
    assert_eq!(
        uploads, positive_uploads,
        "reflections share resident geometry"
    );
    let (binary, same_table, reused, resident) = frame(true, -1, 0.0)?;
    assert!(
        viewport(&xml)? == viewport(&binary)?,
        "XML and QtIR draw identical viewport pixels"
    );
    assert_eq!(table, same_table);
    assert_eq!(reused, uploads);
    // Neither viewport has prepared the two-row prefix yet. Both mesh runs
    // can draw it directly from their respective ranges in the full buffer.
    for count in [2, 0, 2, 3, 2, 1, 3] {
        let (_, _, _, current) = frame(true, count, 0.0)?;
        assert_eq!(
            current.instance_upload_bytes,
            resident.instance_upload_bytes
        );
        assert_eq!(
            current.instance_buffer_allocations,
            resident.instance_buffer_allocations
        );
    }
    let (trimmed, _, reused, _) = frame(true, 1, 0.75)?;
    assert_ne!(trimmed, binary);
    assert_eq!(reused, uploads);
    assert_ne!(frame(true, 0, 0.0)?.0, trimmed);
    assert!(
        viewport(&frame(true, 100, 0.0)?.0)? == viewport(&binary)?,
        "limit saturates at the table size"
    );
    // Change the starting row without repacking either model's resident instance range.
    frame(true, -1, 0.0)?;
    let retained = gpu.scene_draw_stats();
    let mut app = weak.upgrade().ok_or("missing file instances demo")?;
    for (start, count, visible) in [
        (1, 2, 1..3),
        (2, 1, 2..3),
        (1, -1, 1..3),
        (i64::MAX, -1, 3..3),
        (-5, 1, 0..1),
        (2, 0, 2..2),
        (0, -1, 0..3),
    ] {
        app.set_start_index(start);
        app.set_limit(count);
        dynamic.set("start-index", start.into())?;
        dynamic.set("limit", count.into())?;
        let png = aot.render(&mut gpu)?.to_vec();
        assert_eq!(png, interpreted.render(&mut preview_gpu)?);
        let active = app.get_snapshot();
        for row in [1, 2] {
            for index in 0..3 {
                let avatar = active.instance([row, -1, index]);
                assert_eq!(avatar.valid, visible.contains(&index));
                if avatar.valid {
                    assert_eq!(avatar.instance_index, index);
                    let source = table.instance(index);
                    assert_eq!(avatar.color, source.color);
                    assert_eq!(avatar.data_w, source.data_w);
                }
            }
        }
        let overlap = xrack_runtime::scene3d::sphere_overlap(
            &active,
            Point3D::new(-2.0, 1.0, 0.0),
            0.08,
            None,
        );
        assert_eq!(!overlap.is_empty(), visible.contains(&0));
        assert_eq!(app.get_exact().valid, visible.contains(&0));
        assert_eq!(dynamic.get("exact")?, Value::Hit3D(app.get_exact()));
        assert!(
            app.get_source_instance().valid,
            "the source table still contains row 2"
        );
        let stats = gpu.scene_draw_stats();
        assert_eq!(stats.instance_upload_bytes, retained.instance_upload_bytes);
        assert_eq!(
            stats.instance_buffer_allocations,
            retained.instance_buffer_allocations
        );
    }
    Ok(())
}

#[test]
fn authored_instance_table_tracks_row_edits_and_reuses_gpu_streams() -> TestResult {
    use file_instances_ui::FileInstancesDemo;

    const NAME: &str = "examples/puzzle3d/file_instances.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("FileInstancesDemo")?;
    let mut app = FileInstancesDemo::new();
    app.set_authored(true);
    let weak = app.as_weak();
    dynamic.set("authored", Value::Bool(true))?;
    let mut aot = PreviewScene::new(Box::new(app));
    let mut app = weak.upgrade().ok_or("missing file instances demo")?;
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let renderer = || {
        pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
    };
    let (mut gpu, mut preview_gpu) = (renderer()?, renderer()?);
    let mut check_frame = |gpu: &mut Renderer, preview_gpu: &mut Renderer| -> TestResult<Vec<u8>> {
        let image = aot.render(gpu)?.to_vec();
        assert_eq!(image.as_slice(), interpreted.render(preview_gpu)?);
        Ok(image)
    };
    let initial = check_frame(&mut gpu, &mut preview_gpu)?;
    let previous = app.get_authored_table();
    assert!(previous.is_loaded());
    assert_eq!(previous.count(), 3);
    let before_row = app.get_source_instance();
    assert_eq!(before_row.origin.y, 0.0);
    assert_eq!(
        dynamic.get("table")?,
        Value::InstanceTable3D(previous.clone())
    );
    let original_third = app.get_snapshot().instance([2, -1, 2]);
    assert!(original_third.valid && original_third.axis_x.x < 0.0);

    let before = gpu.scene_draw_stats();
    let mesh_uploads = gpu.scene_mesh_uploads();
    app.invoke_move_third(0.45, -0.45);
    dynamic.invoke("move-third", &[Value::Float(0.45), Value::Float(-0.45)])?;
    assert_ne!(initial, check_frame(&mut gpu, &mut preview_gpu)?);
    let updated = app.get_authored_table();
    assert_ne!(previous, updated);
    assert_eq!(
        dynamic.get("table")?,
        Value::InstanceTable3D(updated.clone())
    );
    let shifted = app.get_snapshot().instance([2, -1, 2]);
    let source = app.get_source_instance();
    assert_eq!(
        dynamic.get("source-instance")?,
        Value::Instance3D(source.clone())
    );
    assert_eq!(source, updated.instance(2));
    assert!((source.origin.y - 0.45).abs() < 1e-6);
    assert!((source.data_w - 0.45).abs() < 1e-6);
    assert_eq!(previous.instance(2), before_row);
    assert!(shifted.valid && shifted.axis_x.x < 0.0 && shifted.origin.y > original_third.origin.y);
    assert!((shifted.data_w - 0.45).abs() < 1e-6);
    assert_eq!(app.get_mirror_hit().instance_index, 2);
    assert_eq!(
        dynamic.get("mirror-hit")?,
        Value::Hit3D(app.get_mirror_hit())
    );
    let after = gpu.scene_draw_stats();
    assert_eq!(
        after.instance_buffer_allocations,
        before.instance_buffer_allocations
    );
    assert_eq!(
        after.instance_upload_bytes - before.instance_upload_bytes,
        2 * (INSTANCE_BYTES + 16)
    );
    assert!(after.partial_instance_uploads > before.partial_instance_uploads);
    assert_eq!(gpu.scene_mesh_uploads(), mesh_uploads);

    app.invoke_move_third(0.0, 0.0);
    dynamic.invoke("move-third", &[Value::Float(0.0), Value::Float(0.0)])?;
    let invalid = app.get_authored_table();
    assert!(!invalid.is_loaded());
    assert!(!app.get_source_instance().valid);
    assert_eq!(dynamic.get("table")?, Value::InstanceTable3D(invalid));

    app.invoke_clear_rows();
    dynamic.invoke("clear-rows", &[])?;
    check_frame(&mut gpu, &mut preview_gpu)?;
    let empty = app.get_authored_table();
    assert!(empty.is_loaded() && empty.is_empty());
    assert!(!app.get_source_instance().valid);
    assert!(app.get_snapshot().is_empty());
    assert!(previous.is_loaded() && previous.len() == 3);
    assert_eq!(dynamic.get("table")?, Value::InstanceTable3D(empty));
    Ok(())
}

#[test]
fn instance_depth_sorting_orders_each_table_as_one_scene_group() -> TestResult {
    use instance_transparency_ui::InstanceTransparencyDemo;

    const NAME: &str = "examples/puzzle3d/instance_transparency.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let dynamic = xrack_interpreter::Program::from_module(&preview.module)?
        .create("InstanceTransparencyDemo")?;
    let mut generated = InstanceTransparencyDemo::new();
    generated.set_stacked(true);
    generated.set_instance_alpha(true);
    dynamic.set("stacked", Value::Bool(true))?;
    dynamic.set("instance-alpha", Value::Bool(true))?;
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
    let mut frame = |sorted, spacing, bias, weighted| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing instance transparency demo")?;
        app.set_depth_sorting(sorted);
        app.set_spacing(spacing);
        app.set_table_bias(bias);
        app.set_weighted(weighted);
        for (name, value) in [
            ("depth-sorting", Value::Bool(sorted)),
            ("spacing", Value::Float(spacing)),
            ("table-bias", Value::Float(bias)),
            ("weighted", Value::Bool(weighted)),
        ] {
            dynamic.set(name, value)?;
        }
        let before = gpu.scene_draw_stats();
        let image = aot.render(&mut gpu)?.to_vec();
        assert_eq!(image.as_slice(), interpreted.render(&mut preview_gpu)?);
        let hit = app.get_center_hit();
        assert_eq!(dynamic.get("center-hit")?, Value::Hit3D(hit.clone()));
        let raster = xrack_assets::decode_png(&image)?;
        let start = (120 * 400 + 200) * 4;
        let [red, green, blue, _] = raster.rgba[start..start + 4].try_into()?;
        let after = gpu.scene_draw_stats();
        Ok((
            [red, green, blue],
            hit,
            after.color_draws - before.color_draws,
            after.instance_upload_bytes,
            gpu.scene_mesh_uploads(),
        ))
    };
    let ordered = frame(false, 0.7, 0.0, false)?;
    let sorted = frame(true, 0.7, 0.0, false)?;
    assert!(
        ordered.0[2] > ordered.0[1] && ordered.0[1] > ordered.0[0],
        "{:?}",
        ordered.0
    );
    assert!(
        sorted.0[2] > sorted.0[0] && sorted.0[0] > sorted.0[1],
        "{:?}",
        sorted.0
    );
    assert_eq!(
        sorted.0[2], ordered.0[2],
        "the blue marker stays in front of the whole table"
    );
    assert_eq!(ordered.2, 3, "the two adjacent rows share one draw");
    assert_eq!(sorted.2, 4, "the reversed rows draw in the required order");
    assert_eq!((ordered.3, ordered.4), (sorted.3, sorted.4));
    assert_eq!(sorted.1, ordered.1);
    assert_eq!(sorted.1.instance_index, 0);

    let biased = frame(true, 0.7, -2.0, false)?;
    assert!(
        biased.0[0] > biased.0[1] && biased.0[1] > biased.0[2],
        "{:?}",
        biased.0
    );
    assert_eq!((biased.3, biased.4), (sorted.3, sorted.4));
    assert_eq!(biased.1, sorted.1);
    assert_eq!(
        frame(false, 0.0, 0.0, false)?.0,
        frame(true, 0.0, 0.0, false)?.0
    );
    assert_eq!(
        frame(false, 0.7, 0.0, true)?.0,
        frame(true, 0.7, 0.0, true)?.0
    );
    Ok(())
}

#[test]
fn random_instance_table_keeps_prefixes_and_shares_lod_picking_and_colliders() -> TestResult {
    use random_instances_ui::RandomInstancesDemo;

    const NAME: &str = "examples/puzzle3d/random_instances.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("RandomInstancesDemo")?;
    let generated = RandomInstancesDemo::new();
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
    let mut frame = |count: i64, seed, grid, coarse, offset, imported| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing random instance demo")?;
        app.set_count(count);
        app.set_seed(seed);
        app.set_grid(grid);
        app.set_coarse(coarse);
        app.set_imported(imported);
        app.set_offset(offset);
        for (name, value) in [
            ("count", Value::Int(count)),
            ("seed", Value::Int(seed)),
            ("grid", Value::Bool(grid)),
            ("coarse", Value::Bool(coarse)),
            ("imported", Value::Bool(imported)),
            ("offset", Value::Float(offset)),
        ] {
            dynamic.set(name, value)?;
        }
        let before = gpu.scene_draw_stats();
        let image = aot.render(&mut gpu)?.to_vec();
        assert_eq!(image.as_slice(), interpreted.render(&mut preview_gpu)?);
        let after = gpu.scene_draw_stats();
        let table_count = count.clamp(0, if grid { 8 } else { 4096 }) as u64;
        let table = app.get_table();
        assert!(table.is_loaded());
        assert_eq!(table.count(), table_count as i64);
        assert_eq!(dynamic.get("table")?, Value::InstanceTable3D(table.clone()));
        let source_first = table.instance(0);
        assert_eq!(app.get_source_first(), source_first);
        assert_eq!(
            dynamic.get("source-first")?,
            Value::Instance3D(source_first.clone())
        );
        assert_eq!(source_first.valid, table_count != 0);
        assert!(!table.instance(table_count as i64).valid);
        let visible = table_count.min(u64::try_from(app.get_draw_limit()).unwrap_or(u64::MAX));
        let echo = u64::from(app.get_reuse_table() && table_count != 0);
        let draws_per_table = if imported { 2 } else { 1 };
        let shares_box_draw = coarse && !imported && visible != 0 && echo != 0;
        assert_eq!(
            after.color_draws - before.color_draws,
            draws_per_table * u64::from(visible != 0) + echo - u64::from(shares_box_draw)
        );
        let parts_per_instance = if imported { 3 } else { 1 };
        assert_eq!(
            after.color_instances - before.color_instances,
            visible * parts_per_instance + echo
        );
        let vertices = if imported {
            9
        } else if coarse {
            36
        } else {
            Mesh3D::Sphere.vertices().len() as u64
        };
        assert_eq!(
            after.color_vertices - before.color_vertices,
            visible * vertices + echo * 36
        );

        let model = app.get_snapshot();
        let node_index = if imported { 0 } else { -1 };
        let step = if imported { 4096 } else { 1 };
        let positions: Vec<_> = (0..visible)
            .map(|index| model.instance([1, node_index, index as i64 * step]))
            .collect();
        assert!(positions.iter().all(|value| value.valid));
        if !imported && let Some(first) = positions.first() {
            assert!((first.origin.x - source_first.origin.x - offset).abs() < 1e-5);
            assert_eq!(first.origin.y, source_first.origin.y);
            assert_eq!(first.axis_x, source_first.axis_x);
            assert_eq!(first.color, source_first.color);
            assert_eq!(first.data_w, source_first.data_w);
        }
        let echo_row = model.instance([4, -1, 0]);
        assert_eq!(echo_row.valid, echo != 0);
        assert!(!model.instance([4, -1, 1]).valid);
        if echo_row.valid {
            assert!((echo_row.origin.y - source_first.origin.y + 1.2).abs() < 1e-5);
            assert_eq!(echo_row.data_w, source_first.data_w);
        }
        if grid {
            let cells = positions
                .iter()
                .map(|value| (value.origin.x.to_bits(), value.origin.y.to_bits()))
                .collect::<std::collections::HashSet<_>>();
            assert_eq!(cells.len(), positions.len());
        }
        assert!(!model.instance([1, node_index, visible as i64 * step]).valid);
        if imported {
            for index in 0..visible as i64 {
                let nested = model.instance([1, 0, index * step + 1]);
                let accent = model.instance([1, 1, index]);
                assert!(nested.valid && accent.valid);
                assert_eq!(nested.color, accent.color);
                assert_eq!(nested.data_w, accent.data_w);
            }
        }
        assert_eq!(dynamic.get("first")?, Value::Instance3D(app.get_first()));
        let exact = app.get_exact();
        assert_eq!(exact.valid, visible != 0);
        assert_eq!(dynamic.get("exact")?, Value::Hit3D(exact.clone()));
        let overlap = app.get_overlap();
        let Value::Hit3DList(dynamic_overlap) = dynamic.get("overlap")? else {
            return Err("missing interpreted collider hits".into());
        };
        assert_eq!(overlap, dynamic_overlap.snapshot());
        if visible != 0 {
            assert_eq!(
                (exact.row_index, exact.mesh_node_index, exact.instance_index),
                (1, node_index, 0)
            );
            assert!(
                overlap
                    .iter()
                    .any(|hit| hit.row_index == 1 && hit.instance_index == 0)
            );
        } else {
            assert!(overlap.is_empty());
        }
        Ok((image, positions, gpu.scene_mesh_uploads()))
    };

    let (initial, prefix, uploads) = frame(6, 7, true, false, 0.0, false)?;
    let (grown, full, reused) = frame(12, 7, true, false, 0.0, false)?;
    assert_eq!(reused, uploads);
    assert_ne!(initial, grown);
    assert_eq!(full[..prefix.len()], prefix);
    let (coarse_image, coarse_positions, _) = frame(12, 7, true, true, 0.0, false)?;
    assert_ne!(grown, coarse_image);
    assert_eq!(full, coarse_positions);
    let (_, translated, _) = frame(12, 7, true, true, 0.75, false)?;
    for (old, new) in full.iter().zip(translated) {
        assert_eq!(new.origin.x, old.origin.x + 0.75);
        assert_eq!(new.data_w, old.data_w);
        assert_eq!(new.color, old.color);
    }
    let (_, reseeded, _) = frame(12, 8, true, true, 0.0, false)?;
    assert_ne!(full, reseeded);
    assert_eq!(frame(12, 7, false, true, 0.0, false)?.1.len(), 12);
    assert!(frame(0, 7, true, false, 0.0, false)?.1.is_empty());
    let (_, imported, imported_uploads) = frame(6, 7, true, false, 0.0, true)?;
    let (_, imported_more, reused) = frame(8, 7, true, false, 0.0, true)?;
    assert_eq!(imported_more[..imported.len()], imported);
    assert_eq!(imported_uploads, reused);

    let viewport = |png: &[u8]| -> TestResult<Vec<u8>> {
        Ok(xrack_assets::decode_png(png)?.rgba[..640 * 278 * 4].to_vec())
    };
    let mut app = weak.upgrade().ok_or("missing random instance demo")?;
    let (shared, shared_rows, _) = frame(12, 7, true, true, 0.0, false)?;
    app.set_shared_table(false);
    dynamic.set("shared-table", Value::Bool(false))?;
    let (legacy, legacy_rows, _) = frame(12, 7, true, true, 0.0, false)?;
    assert_eq!(shared_rows, legacy_rows);
    assert_eq!(viewport(&shared)?, viewport(&legacy)?);

    app.set_shared_table(true);
    app.set_reuse_table(true);
    app.set_draw_limit(2);
    dynamic.set("shared-table", Value::Bool(true))?;
    dynamic.set("reuse-table", Value::Bool(true))?;
    dynamic.set("draw-limit", Value::Int(2))?;
    assert_eq!(frame(12, 7, true, true, 0.0, false)?.1, shared_rows[..2]);
    app.set_draw_limit(0);
    dynamic.set("draw-limit", Value::Int(0))?;
    assert!(frame(12, 7, true, true, 0.0, false)?.1.is_empty());

    app.set_draw_limit(-1);
    app.set_reuse_table(false);
    dynamic.set("draw-limit", Value::Int(-1))?;
    dynamic.set("reuse-table", Value::Bool(false))?;
    let (rgb, rgb_rows, mesh_uploads) = frame(12, 7, true, true, 0.0, false)?;
    let mut previous = viewport(&rgb)?;
    for mode in ["hsv", "hsl"] {
        app.set_color_model(mode.into());
        dynamic.set("color-model", Value::String(mode.into()))?;
        let (image, rows, reused) = frame(12, 7, true, true, 0.0, false)?;
        assert_eq!(reused, mesh_uploads);
        let current = viewport(&image)?;
        assert_ne!(current, previous, "{mode}");
        previous = current;
        for (old, new) in rgb_rows.iter().zip(rows) {
            assert_eq!(old.origin, new.origin);
            assert_eq!(old.axis_x, new.axis_x);
            assert_eq!(old.data_w, new.data_w);
        }
    }
    // Both the standalone generator and the shared random table use the
    // same outer source rows. Nested glTF indices preserve the original stride.
    let (_, full_nested, _) = frame(8, 7, true, false, 0.0, true)?;
    let resident = gpu.scene_draw_stats();
    app.set_start_index(1);
    app.set_draw_limit(1);
    dynamic.set("start-index", 1_i64.into())?;
    dynamic.set("draw-limit", 1_i64.into())?;
    for shared in [true, false] {
        app.set_shared_table(shared);
        dynamic.set("shared-table", shared.into())?;
        let image = aot.render(&mut gpu)?.to_vec();
        assert_eq!(image, interpreted.render(&mut preview_gpu)?);
        let model = app.get_snapshot();
        assert!(!model.instance([1, 0, 0]).valid);
        assert_eq!(model.instance([1, 0, 4096]), full_nested[1]);
        assert!(model.instance([1, 0, 4097]).valid);
        assert!(!model.instance([1, 0, 8192]).valid);
        let center = app.get_table().instance(1).origin;
        let contacts = xrack_runtime::scene3d::sphere_overlap(&model, center, 0.05, None);
        assert!(
            contacts
                .snapshot()
                .iter()
                .any(|hit| hit.row_index == 1 && hit.instance_index == 1)
        );
        assert_eq!(
            gpu.scene_draw_stats().instance_upload_bytes,
            resident.instance_upload_bytes
        );
    }
    Ok(())
}

#[test]
fn custom_instance_data_shares_draws_and_reprojects_vertex_changes() -> TestResult {
    use instance_data_ui::InstanceDataDemo;

    const NAME: &str = "examples/puzzle3d/instance_data.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("InstanceDataDemo")?;
    let generated = InstanceDataDemo::new();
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

    struct Work {
        draws: u64,
        instances: u64,
        culled: u64,
        upload_bytes: u64,
        geometry_uploads: [u64; 2],
        shadows: u64,
        motion: u64,
        reprojects: u64,
    }
    let mut frame = |phase, shadow, temporal| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing instance data demo")?;
        app.set_phase(phase);
        app.set_shadow(shadow);
        app.set_temporal(temporal);
        for (name, value) in [
            ("phase", Value::Float(phase)),
            ("shadow", Value::Bool(shadow)),
            ("temporal", Value::Bool(temporal)),
        ] {
            dynamic.set(name, value)?;
        }
        let before = gpu.scene_draw_stats();
        let shadows = gpu.scene_shadow_passes();
        let initial_uploads = [gpu.scene_mesh_uploads(), gpu.scene_instance_uploads()];
        let image = aot.render_animated(&mut gpu)?.to_vec();
        assert_eq!(image, interpreted.render_animated(&mut preview_gpu)?);
        let after = gpu.scene_draw_stats();
        Ok((
            xrack_assets::decode_png(&image)?,
            Work {
                draws: after.color_draws - before.color_draws,
                instances: after.color_instances - before.color_instances,
                culled: after.culled_instances - before.culled_instances,
                upload_bytes: after.instance_upload_bytes - before.instance_upload_bytes,
                geometry_uploads: [
                    gpu.scene_mesh_uploads() - initial_uploads[0],
                    gpu.scene_instance_uploads() - initial_uploads[1],
                ],
                shadows: gpu.scene_shadow_passes() - shadows,
                motion: after.motion_vector_draws - before.motion_vector_draws,
                reprojects: after.temporal_reprojections - before.temporal_reprojections,
            },
        ))
    };
    let pixel = |image: &xrack_assets::Raster, x, y| -> [u8; 3] {
        let offset = 4 * (y * image.size[0] as usize + x);
        std::array::from_fn(|channel| image.rgba[offset + channel])
    };
    let (start, base) = frame(0.0, false, false)?;
    assert_eq!([base.draws, base.instances, base.culled], [1, 3, 1]);
    let colors = [
        pixel(&start, 150, 150),
        pixel(&start, 300, 150),
        pixel(&start, 450, 150),
    ];
    assert_eq!(colors, [[255, 0, 0], [0, 255, 0], [0, 0, 255]]);

    let (changed, moved) = frame(1.0, false, false)?;
    assert_eq!([moved.draws, moved.instances, moved.culled], [1, 3, 1]);
    assert_eq!(moved.geometry_uploads, [0; 2]);
    assert_eq!(
        moved.upload_bytes, 32,
        "only one raw and one compacted data row"
    );
    assert_eq!(pixel(&changed, 350, 150), [255, 255, 0]);
    assert_eq!(pixel(&changed, 300, 150), pixel(&changed, 25, 25));
    assert_eq!(pixel(&changed, 150, 150), colors[0]);
    assert_eq!(pixel(&changed, 450, 150), colors[2]);

    assert!(frame(1.0, true, false)?.1.shadows > 0);
    let (unmoved, shadows) = frame(0.0, true, false)?;
    assert!(
        shadows.shadows > 0,
        "per-instance displacement invalidates cached shadows"
    );
    assert_eq!(shadows.geometry_uploads, [0; 2]);
    assert_eq!(pixel(&unmoved, 300, 150), colors[1]);

    assert!(frame(0.0, true, true)?.1.motion > 0);
    let (_, motion) = frame(1.0, true, true)?;
    assert!(motion.motion > 0 && motion.reprojects > 0);
    Ok(())
}

#[test]
fn fragment_keys_survive_reorder_and_keep_repeated_subtrees_separate() -> TestResult {
    use scene3d_model_ui::FragmentScene;
    use xrack_layout::Size;
    use xrack_testing::UiDriver;

    const NAME: &str = "tests/scene3d/scene3d_model.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("../scene3d_model.xr"),
        NAME,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let size = Size::new(240.0, 180.0);
    let mut interpreted = UiDriver::headless(program.create("FragmentScene")?, size);
    let mut app = FragmentScene::new();
    let aot_rows = VecModel::from(app.get_actors());
    app.bind_model_actors(aot_rows.clone());
    let mut aot = UiDriver::headless(app, size);
    let picked = |instance: &xrack_interpreter::Instance| -> TestResult<String> {
        let Value::String(reference) = instance.get("picked")? else {
            return Err("invalid interpretation of pick-node".into());
        };
        Ok(reference)
    };
    let left = aot.component().get_left_ref();
    let right = aot.component().get_right_ref();
    assert!(!left.is_empty());
    assert!(!right.is_empty());
    assert_ne!(left, right);
    assert_eq!(aot.component().get_left_row(), 0);
    assert_eq!(aot.component().get_right_row(), 2);
    assert_eq!(interpreted.component().get("left-row")?, Value::Int(0));
    assert_eq!(interpreted.component().get("right-row")?, Value::Int(2));
    assert_eq!(aot.component().get_left_x(), -3.0);
    assert_eq!(interpreted.component().get("left-x")?, Value::Float(-3.0));
    assert_eq!(aot.component().get_attached_x(), 2.0);
    assert_eq!(
        interpreted.component().get("attached-x")?,
        Value::Float(2.0)
    );

    let aot_reference = aot.component().get_picked();
    let interpreted_reference = picked(interpreted.component())?;
    assert!(!aot_reference.is_empty());
    assert!(!interpreted_reference.is_empty());
    aot.update(|ui| ui.set_selection(aot_reference.clone()));
    let instance = interpreted.component().clone();
    interpreted.update(|_| {
        instance
            .set("selection", interpreted_reference.clone().into())
            .unwrap();
    });
    assert_eq!(aot.component().get_selected_row(), 0);
    assert_eq!(instance.get("selected-row")?, Value::Int(0));

    let Value::RecordList(rows) = instance.get("actors")? else {
        return Err("invalid interpreted actor model".into());
    };
    aot.update(|_| assert!(aot_rows.move_row(0, 1)));
    interpreted.update(|_| assert!(rows.model().move_row(0, 1)));
    assert_eq!(aot.component().get_selected_row(), 1);
    assert_eq!(instance.get("selected-row")?, Value::Int(1));
    assert_eq!(aot.component().get_picked(), aot_reference);
    assert_eq!(picked(interpreted.component())?, interpreted_reference);

    aot.update(|ui| ui.set_mounted(false));
    interpreted.update(|_| instance.set("mounted", false.into()).unwrap());
    assert!(!aot.component().get_valid());
    assert_eq!(instance.get("valid")?, Value::Bool(false));
    assert_eq!(aot.component().get_selected_row(), -1);
    assert_eq!(instance.get("selected-row")?, Value::Int(-1));

    aot.update(|ui| {
        assert!(aot_rows.remove(1).is_some());
        ui.set_mounted(true);
    });
    interpreted.update(|_| {
        assert!(rows.model().remove(1).is_some());
        instance.set("mounted", true.into()).unwrap();
    });
    assert_eq!(aot.component().get_selected_row(), -1);
    assert_eq!(instance.get("selected-row")?, Value::Int(-1));
    Ok(())
}

#[test]
fn repeated_placement_rows_keep_selection_and_render_in_both_backends() -> TestResult {
    use scene3d_model_ui::{FragmentPlacement, RepeatedPlacementScene};
    use xrack_renderer_wgpu::RenderDevice;
    use xrack_runtime::{Point3D, RecordValue};

    const SOURCE: &str = "tests/scene3d/scene3d_model.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("../scene3d_model.xr"),
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let dynamic = program.create("RepeatedPlacementScene")?;
    let mut app = RepeatedPlacementScene::new();
    let rows = VecModel::from(app.get_placements());
    app.bind_model_placements(rows.clone());
    let Value::RecordList(dynamic_rows) = dynamic.get("placements")? else {
        return Err("missing interpreted placement rows".into());
    };
    let weak = app.as_weak();
    let mut rendered = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut app = weak.upgrade().ok_or("missing AOT component")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut draw = || -> TestResult<Vec<u8>> {
        let aot = rendered.render_animated(&mut gpu)?.to_vec();
        assert!(
            aot == interpreted.render_animated(&mut preview_gpu)?,
            "repeated frames differ"
        );
        Ok(aot)
    };
    let start = draw()?;
    assert!(!app.get_first_reference().is_empty());
    assert_eq!(app.get_picked(), app.get_first_reference());
    assert_eq!(dynamic.get("picked")?, dynamic.get("first-reference")?);
    app.set_selection(app.get_child_reference());
    dynamic.set("selection", dynamic.get("child-reference")?)?;
    let check = |app: &RepeatedPlacementScene, row, x| -> TestResult {
        assert_eq!(app.get_selected_row(), row);
        assert_eq!(dynamic.get("selected-row")?, Value::Int(row));
        assert_eq!(app.get_selected_x(), x);
        assert_eq!(dynamic.get("selected-x")?, Value::Float(x));
        Ok(())
    };
    check(&app, 1, 0.0)?;

    assert!(rows.move_row(0, 1));
    assert!(dynamic_rows.model().move_row(0, 1));
    check(&app, 3, 0.0)?;
    assert!(
        start == draw()?,
        "reordering independent objects changed the frame"
    );

    let replacement = |x| FragmentPlacement {
        position: Point3D::new(x, 0.0, 0.0),
    };
    let record = |x| {
        RecordValue::new(
            "FragmentPlacement",
            [("position".into(), Value::Point3D(Point3D::new(x, 0.0, 0.0)))]
                .into_iter()
                .collect(),
        )
    };
    assert!(rows.insert(0, replacement(-2.0)));
    assert!(dynamic_rows.model().insert(0, record(-2.0)));
    check(&app, 5, 0.0)?;
    assert!(rows.set_row(2, replacement(5.0)));
    assert!(dynamic_rows.model().set_row(2, record(5.0)));
    check(&app, 5, 5.0)?;
    assert!(
        start != draw()?,
        "edited placement did not move in the frame"
    );
    assert!(app.get_picked().is_empty());
    assert_eq!(dynamic.get("picked")?, Value::String(String::new()));
    assert!(rows.remove(2).is_some());
    assert!(dynamic_rows.model().remove(2).is_some());
    check(&app, -1, 999.0)?;

    app.set_use_names(true);
    dynamic.set("use-names", Value::Bool(true))?;
    let mut named = app.get_named_placements();
    let initial_name = dynamic.get("first-reference")?;
    app.set_selection(app.get_first_reference());
    dynamic.set("selection", initial_name.clone())?;
    check(&app, 0, 0.0)?;
    named[0].active = false;
    app.set_named_placements(named.clone());
    let Value::RecordList(named_rows) = dynamic.get("named-placements")? else {
        return Err("missing interpreted named placement rows".into());
    };
    let named_row = named_rows.model().row(0).ok_or("missing named placement")?;
    let disabled = named_row
        .with_field(&["active".into()], Value::Bool(false))
        .ok_or("missing active field")?;
    assert!(named_rows.model().set_row(0, disabled));
    check(&app, -1, 999.0)?;
    let empty = draw()?;
    named[0].active = true;
    app.set_named_placements(named);
    assert!(named_rows.model().set_row(0, named_row));
    check(&app, 0, 0.0)?;
    assert_eq!(dynamic.get("first-reference")?, initial_name);
    assert!(empty != draw()?, "reactivated placement did not render");
    Ok(())
}

#[test]
fn component_repeater_keeps_scene_identity_through_model_edits() -> TestResult {
    const SOURCE: &str = "examples/puzzle3d/repeater3d.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let interpreted = program.create("RepeaterScene")?;
    let native = repeater3d_ui::RepeaterScene::new();
    assert_eq!(native.get_first_edits(), -1);
    let weak = native.as_weak();
    let mut native_view = PreviewScene::new(Box::new(native));
    let mut interpreted_view = PreviewScene::new(Box::new(interpreted.clone()));
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;

    assert_eq!(interpreted.get("delegate-count")?, Value::Int(2));
    assert_eq!(interpreted.get("first-edits")?, Value::Int(-1));
    interpreted.invoke("track-first", &[])?;
    assert_eq!(interpreted.get("tracked-mounted")?, Value::Bool(false));
    let before = native_view.render(&mut gpu)?.to_vec();
    assert_eq!(before.as_slice(), interpreted_view.render(&mut gpu)?);
    let mut native = weak.upgrade().ok_or("missing AOT scene repeater")?;
    assert_eq!(native.get_delegate_count(), 2);
    assert_eq!(native.get_added_count(), 2);
    assert_eq!(native.get_last_add_index(), 1);
    assert_eq!(interpreted.get("added-count")?, Value::Int(2));
    assert_eq!(interpreted.get("last-add-index")?, Value::Int(1));
    assert_eq!(native.get_first_edits(), 0);
    assert_eq!(interpreted.get("first-edits")?, Value::Int(0));
    native.invoke_track_first();
    interpreted.invoke("track-first", &[])?;
    assert!(native.get_tracked_mounted());
    assert_eq!(interpreted.get("tracked-mounted")?, Value::Bool(true));
    assert_eq!(native.get_tracked_edits(), 0);
    assert_eq!(interpreted.get("tracked-edits")?, Value::Int(0));
    assert!(native.get_left_hit());
    assert!(native.get_right_hit());
    assert_eq!(interpreted.get("left-hit")?, Value::Bool(true));
    assert_eq!(interpreted.get("right-hit")?, Value::Bool(true));
    let native_reference = native.get_first_node();
    let Value::String(interpreted_reference) = interpreted.get("first-node")? else {
        return Err("missing interpreter node reference".into());
    };
    assert!(!native_reference.is_empty() && !interpreted_reference.is_empty());
    native.set_tracked_node(native_reference);
    interpreted.set("tracked-node", Value::String(interpreted_reference))?;
    let draws_before = gpu.scene_draw_stats();
    let selection_pixels = |png: &[u8]| -> TestResult<[usize; 2]> {
        let image = xrack_assets::decode_png(png)?;
        let width = image.size[0] as usize;
        let background = &image.rgba[..4];
        let mut pixels = [0, 0];
        for row in image.rgba.chunks_exact(width * 4).take(220) {
            for (x, pixel) in row.chunks_exact(4).enumerate() {
                pixels[usize::from(x >= width / 2)] += usize::from(pixel != background);
            }
        }
        Ok(pixels)
    };
    native.set_capture_selection(true);
    interpreted.set("capture-selection", Value::Bool(true))?;
    let selected = native_view.render(&mut gpu)?.to_vec();
    assert_eq!(selected.as_slice(), interpreted_view.render(&mut gpu)?);
    let selected_pixels = selection_pixels(&selected)?;
    assert!(
        selected_pixels[0] > 0 && selected_pixels[1] == 0,
        "{selected_pixels:?}"
    );

    native.set_select_descendants(false);
    interpreted.set("select-descendants", Value::Bool(false))?;
    let exact = native_view.render(&mut gpu)?.to_vec();
    assert_eq!(exact.as_slice(), interpreted_view.render(&mut gpu)?);
    let exact = selection_pixels(&exact)?;
    assert!(
        exact[0] > 0 && exact[0] < selected_pixels[0] && exact[1] == 0,
        "{exact:?}"
    );
    native.set_select_descendants(true);
    interpreted.set("select-descendants", Value::Bool(true))?;

    native.invoke_move_first();
    interpreted.invoke("move-first", &[])?;
    assert_eq!(native.get_tracked_row(), 2);
    assert_eq!(interpreted.get("tracked-row")?, Value::Int(2));
    assert_eq!(selected.as_slice(), native_view.render(&mut gpu)?);
    assert_eq!(selected.as_slice(), interpreted_view.render(&mut gpu)?);
    native.set_exclude_selection(true);
    interpreted.set("exclude-selection", Value::Bool(true))?;
    let remaining = native_view.render(&mut gpu)?.to_vec();
    assert_eq!(remaining.as_slice(), interpreted_view.render(&mut gpu)?);
    let remaining = selection_pixels(&remaining)?;
    assert!(remaining[0] == 0 && remaining[1] > 0, "{remaining:?}");
    native.set_exclude_selection(false);
    interpreted.set("exclude-selection", Value::Bool(false))?;
    native.set_capture_selection(false);
    interpreted.set("capture-selection", Value::Bool(false))?;

    let moved = native_view.render(&mut gpu)?.to_vec();
    assert_eq!(moved.as_slice(), interpreted_view.render(&mut gpu)?);
    assert_eq!(moved, before);
    assert_eq!(
        gpu.scene_draw_stats().mesh_vertex_bytes_uploaded,
        draws_before.mesh_vertex_bytes_uploaded
    );

    assert_eq!(native.get_added_count(), 2);
    assert_eq!(native.get_removed_count(), 0);
    assert_eq!(interpreted.get("added-count")?, Value::Int(2));
    assert_eq!(interpreted.get("removed-count")?, Value::Int(0));
    native.set_model_writable(false);
    interpreted.set("model-writable", Value::Bool(false))?;
    native.invoke_edit_tracked();
    interpreted.invoke("edit-tracked", &[])?;
    native.invoke_edit_from_delegate();
    interpreted.invoke("edit-from-delegate", &[])?;
    assert!(!native.get_model_write_result());
    assert_eq!(interpreted.get("model-write-result")?, Value::Bool(false));
    assert_eq!(native.get_second_size(), 1.0);
    assert_eq!(interpreted.get("second-size")?, Value::Float(1.0));

    native.set_model_writable(true);
    interpreted.set("model-writable", Value::Bool(true))?;
    native.invoke_edit_tracked();
    interpreted.invoke("edit-tracked", &[])?;
    assert!(native.get_model_write_result());
    assert_eq!(interpreted.get("model-write-result")?, Value::Bool(true));
    assert_eq!(native.get_first_size(), 1.0);
    assert_eq!(interpreted.get("first-size")?, Value::Float(1.0));
    assert_eq!(native.get_second_size(), 0.8);
    assert_eq!(interpreted.get("second-size")?, Value::Float(0.8));
    assert_eq!(native.get_tracked_edits(), 6);
    assert_eq!(interpreted.get("tracked-edits")?, Value::Int(6));
    assert_eq!(native.get_action_result(), 6);
    assert_eq!(interpreted.get("action-result")?, Value::Int(6));
    let edited = native_view.render(&mut gpu)?.to_vec();
    assert_eq!(edited.as_slice(), interpreted_view.render(&mut gpu)?);
    assert_ne!(edited, moved);

    native.invoke_remove_last();
    interpreted.invoke("remove-last", &[])?;
    assert_eq!(native.get_delegate_count(), 1);
    assert_eq!(interpreted.get("delegate-count")?, Value::Int(1));
    assert!(!native.get_tracked_mounted());
    assert_eq!(interpreted.get("tracked-mounted")?, Value::Bool(false));
    assert_eq!(native.get_tracked_edits(), -1);
    assert_eq!(interpreted.get("tracked-edits")?, Value::Int(-1));
    native.invoke_edit_tracked();
    interpreted.invoke("edit-tracked", &[])?;
    assert_eq!(native.get_action_result(), -1);
    assert_eq!(interpreted.get("action-result")?, Value::Int(-1));
    assert_eq!(native.get_first_edits(), 0);
    assert_eq!(interpreted.get("first-edits")?, Value::Int(0));
    assert_eq!(native.get_tracked_row(), -1);
    assert_eq!(interpreted.get("tracked-row")?, Value::Int(-1));
    assert!(!native.get_left_hit());
    assert_eq!(interpreted.get("left-hit")?, Value::Bool(false));
    let after = native_view.render(&mut gpu)?.to_vec();
    assert_eq!(after.as_slice(), interpreted_view.render(&mut gpu)?);
    assert_ne!(after, moved);
    assert_eq!(native.get_removed_count(), 1);
    assert_eq!(native.get_last_remove_index(), 1);
    assert_eq!(native.get_edits_before_release(), 6);
    assert_eq!(native.get_removed_edits(), -1);
    assert_eq!(interpreted.get("removed-count")?, Value::Int(1));
    assert_eq!(interpreted.get("last-remove-index")?, Value::Int(1));
    assert_eq!(interpreted.get("edits-before-release")?, Value::Int(6));
    assert_eq!(native.get_removed_size(), 0.8);
    assert_eq!(interpreted.get("removed-size")?, Value::Float(0.8));
    assert!(native.get_removed_write_rejected());
    assert_eq!(
        interpreted.get("removed-write-rejected")?,
        Value::Bool(true)
    );
    native.set_capture_selection(true);
    interpreted.set("capture-selection", Value::Bool(true))?;
    let stale = native_view.render(&mut gpu)?.to_vec();
    assert_eq!(stale.as_slice(), interpreted_view.render(&mut gpu)?);
    assert_eq!(
        selection_pixels(&stale)?,
        [0, 0],
        "removed reference must not bind the surviving copy"
    );
    native.set_capture_selection(false);
    interpreted.set("capture-selection", Value::Bool(false))?;
    assert_eq!(native.get_first_size(), 1.0);
    assert_eq!(interpreted.get("first-size")?, Value::Float(1.0));
    assert_eq!(interpreted.get("removed-edits")?, Value::Int(-1));

    native.invoke_remove_last();
    interpreted.invoke("remove-last", &[])?;
    assert!(native.get_first_node().is_empty());
    assert!(!native.get_right_hit());
    assert_eq!(interpreted.get("first-node")?, Value::String(String::new()));
    assert_eq!(interpreted.get("right-hit")?, Value::Bool(false));
    let empty = native_view.render(&mut gpu)?.to_vec();
    assert_eq!(empty.as_slice(), interpreted_view.render(&mut gpu)?);
    assert_ne!(empty, after);
    assert_eq!(native.get_removed_count(), 2);
    assert_eq!(interpreted.get("removed-count")?, Value::Int(2));

    let mut pruned = repeater3d_ui::RepeaterScene::new();
    pruned.set_prune_on_add(true);
    let pruned_native = pruned.as_weak();
    let pruned_interpreted = program.create("RepeaterScene")?;
    pruned_interpreted.set("prune-on-add", Value::Bool(true))?;
    let mut pruned_native_view = PreviewScene::new(Box::new(pruned));
    let mut pruned_interpreted_view = PreviewScene::new(Box::new(pruned_interpreted.clone()));
    let pruned_frame = pruned_native_view.render(&mut gpu)?.to_vec();
    assert_eq!(
        pruned_frame.as_slice(),
        pruned_interpreted_view.render(&mut gpu)?
    );
    let pruned = pruned_native
        .upgrade()
        .ok_or("missing AOT pruned repeater")?;
    assert_eq!(pruned.get_delegate_count(), 1);
    assert_eq!(pruned.get_added_count(), 1);
    assert_eq!(pruned.get_removed_count(), 0);
    assert_eq!(pruned_interpreted.get("delegate-count")?, Value::Int(1));
    assert_eq!(pruned_interpreted.get("added-count")?, Value::Int(1));
    assert_eq!(pruned_interpreted.get("removed-count")?, Value::Int(0));
    Ok(())
}

#[test]
fn instance_tables_drive_virtual_ui_lists_and_gpu_instances_in_both_backends() -> TestResult {
    use instance_model_ui::InstanceModelDemo;

    const SOURCE: &str = "examples/puzzle3d/instance_model.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let dynamic = program.create("InstanceModelDemo")?;
    let native = InstanceModelDemo::new();
    let weak = native.as_weak();
    let mut aot = PreviewScene::new(Box::new(native));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));

    let device = pollster::block_on(xrack_renderer_wgpu::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut interpreter_gpu = Renderer::with_device(device)?;
    let mut app = weak.upgrade().ok_or("missing instance list example")?;

    assert!(aot.render(&mut gpu)? == interpreted.render(&mut interpreter_gpu)?);
    assert_eq!(app.get_count(), 24);
    assert_eq!(dynamic.get("count")?, Value::Int(24));
    for scene in [&aot, &interpreted] {
        let (root, _, _) = scene.inspect_frame().ok_or("missing instance list frame")?;
        let list = root
            .children
            .iter()
            .find(|node| node.element_id() == Some("list"))
            .ok_or("missing virtual instance list")?;
        assert_eq!(
            list.list_view().metrics.map(|metrics| metrics.row_count),
            Some(24)
        );
        assert!(!list.children.is_empty() && list.children.len() < 24);
    }
    assert_eq!(app.get_first(), 0);
    assert_eq!(dynamic.get("first")?, Value::Int(0));
    let center = |x, y| Point { x, y };
    aot.click(center(75.0, 264.0));
    interpreted.click(center(75.0, 264.0));
    assert!(aot.render(&mut gpu)? == interpreted.render(&mut interpreter_gpu)?);
    assert_eq!(app.get_first(), 6);
    assert_eq!(dynamic.get("first")?, Value::Int(6));
    aot.click(center(376.0, 30.0));
    interpreted.click(center(376.0, 30.0));
    assert!(aot.render(&mut gpu)? == interpreted.render(&mut interpreter_gpu)?);
    assert_eq!(app.get_selected(), 6);
    assert_eq!(dynamic.get("selected")?, Value::Int(6));

    aot.click(center(195.0, 264.0));
    interpreted.click(center(195.0, 264.0));
    assert!(aot.render(&mut gpu)? == interpreted.render(&mut interpreter_gpu)?);
    assert_eq!(app.get_counted(), 24);
    assert_eq!(dynamic.get("counted")?, Value::Int(24));
    app.set_start(96);
    dynamic.set("start", Value::Int(96))?;
    assert!(aot.render(&mut gpu)? == interpreted.render(&mut interpreter_gpu)?);
    assert!(app.get_empty());
    assert_eq!(app.get_first(), -1);
    assert_eq!(dynamic.get("empty")?, Value::Bool(true));
    assert_eq!(dynamic.get("first")?, Value::Int(-1));
    Ok(())
}

#[test]
fn instance_table_delegates_match_gpu_placements_and_keep_cached_scenes() -> TestResult {
    use instance_repeater_ui::InstanceRepeaterDemo;
    use std::sync::Arc;
    use xrack_runtime::{Point3D, Vector3D, scene3d::ray_hit_model};

    const SOURCE: &str = "examples/puzzle3d/instance_repeater.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let interpreted = program.create("InstanceRepeaterDemo")?;
    let app = InstanceRepeaterDemo::new();
    let weak = app.as_weak();
    let mut native = PreviewScene::new(Box::new(app));
    let mut dynamic = PreviewScene::new(Box::new(interpreted.clone()));
    let device = pollster::block_on(xrack_renderer_wgpu::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut app = weak.upgrade().ok_or("missing instance repeater")?;
    assert_eq!(native.render(&mut gpu)?, dynamic.render(&mut preview_gpu)?);
    let scene = app.get_stations();
    let Value::SceneObjects(other) = interpreted.get("stations")? else {
        return Err("missing interpreted instance scene".into());
    };
    let near = |actual: f64, expected: f64| {
        assert!((actual - expected).abs() < 0.0001, "{actual} vs {expected}");
    };
    let hardware = app.get_hardware();
    let Value::SceneObjects(interpreted_hardware) = interpreted.get("hardware")? else {
        return Err("missing GPU instance scene".into());
    };
    for (model, hardware) in [(&scene, &hardware), (&other, &interpreted_hardware)] {
        assert_eq!(model.objects().len(), 4);
        for (row, x) in [-1.2, -1.95, 1.2, 0.45].into_iter().enumerate() {
            let placed = model.instance([row as i64, -1, -1]);
            assert!(placed.valid);
            near(placed.origin.x, x);
        }
        for index in 0..2 {
            let delegated = model.instance([2 * index, -1, -1]);
            let instanced = hardware.instance([0, -1, index]);
            assert!(instanced.valid);
            assert_eq!(delegated.origin, instanced.origin);
            for (cpu, gpu) in [
                (delegated.axis_x, instanced.axis_x),
                (delegated.axis_y, instanced.axis_y),
                (delegated.axis_z, instanced.axis_z),
            ] {
                near(cpu.x, gpu.x);
                near(cpu.y, gpu.y);
                near(cpu.z, gpu.z);
            }
            assert_eq!(delegated.color, instanced.color);
        }
        near(model.instance([0, -1, -1]).axis_x.x, -0.9);
        near(model.instance([2, -1, -1]).axis_x.x, -0.9);
        assert!(
            model
                .map_position("marker", "", Point3D::default())
                .is_none()
        );
        for (row, x) in [(1, -1.95), (3, 0.45)] {
            let marker = model.node_reference(row);
            assert!(!marker.is_empty());
            near(
                model
                    .map_position(&marker, "", Point3D::default())
                    .ok_or("missing scoped nested frame")?
                    .x,
                x,
            );
        }
        let hit = ray_hit_model(
            model,
            Point3D::new(0.45, 0.0, 4.0),
            Vector3D::new(0.0, 0.0, -1.0),
            10.0,
            None,
        );
        assert!(hit.valid);
        assert_eq!((hit.object_id.as_str(), hit.row_index), ("marker", 3));
    }
    assert_eq!(app.get_station_count(), 2);
    assert_eq!(interpreted.get("station-count")?, Value::Int(2));
    assert_eq!(app.get_source_index(), 1);
    assert_eq!(interpreted.get("source-index")?, Value::Int(1));
    assert_eq!(app.get_source_channel(), 0.5);
    assert_eq!(interpreted.get("source-channel")?, Value::Float(0.5));
    assert_eq!(app.get_additions(), 2);
    assert_eq!(interpreted.get("additions")?, Value::Int(2));
    app.invoke_choose();
    interpreted.invoke("choose", &[])?;
    assert_eq!(app.get_presses(), 1);
    assert_eq!(interpreted.get("presses")?, Value::Int(1));

    let stats = gpu.scene_draw_stats();
    assert_eq!(native.render(&mut gpu)?, dynamic.render(&mut preview_gpu)?);
    assert!(Arc::ptr_eq(&scene, &app.get_stations()));
    assert_eq!(
        gpu.scene_draw_stats().viewport_renders,
        stats.viewport_renders
    );
    let uploads = gpu.scene_mesh_uploads();
    let before = scene.node_reference(0);
    assert!(!before.is_empty());

    app.set_shift(0.6);
    interpreted.set("shift", Value::Float(0.6))?;
    assert_eq!(native.render(&mut gpu)?, dynamic.render(&mut preview_gpu)?);
    let moved = app.get_stations();
    near(moved.instance([0, -1, -1]).origin.x, -0.6);
    near(moved.instance([1, -1, -1]).origin.x, -1.35);
    assert_eq!(moved.resolve_node(&before), -1);
    assert_eq!(gpu.scene_mesh_uploads(), uploads);
    assert_eq!(app.get_additions(), 4);
    assert_eq!(interpreted.get("additions")?, Value::Int(4));
    assert_eq!(app.get_removals(), 2);
    assert_eq!(interpreted.get("removals")?, Value::Int(2));
    assert!(!app.get_mounted());
    assert_eq!(interpreted.get("mounted")?, Value::Bool(false));

    app.set_enabled_table(false);
    interpreted.set("enabled-table", Value::Bool(false))?;
    assert_eq!(native.render(&mut gpu)?, dynamic.render(&mut preview_gpu)?);
    assert!(app.get_stations().objects().is_empty());
    assert_eq!(app.get_station_count(), 0);
    assert_eq!(interpreted.get("station-count")?, Value::Int(0));
    assert_eq!(app.get_removals(), 4);
    assert_eq!(interpreted.get("removals")?, Value::Int(4));
    Ok(())
}

#[test]
fn viewport_model_selection_routes_one_branch_without_reuploading_main_instances() -> TestResult {
    use capture_model_outline_ui::ViewportModelRoutingDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const SOURCE: &str = "examples/puzzle3d/capture_model_outline.xr";
    let preview = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(SOURCE)?,
        SOURCE,
        Default::default(),
    )?;
    let dynamic = xrack_interpreter::Program::from_module(&preview.module)?
        .create("ViewportModelRoutingDemo")?;
    let native = ViewportModelRoutingDemo::new();
    let weak = native.as_weak();
    let mut aot = PreviewScene::new(Box::new(native));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut other = Renderer::with_device(device)?;
    let mut app = weak.upgrade().ok_or("missing viewport routing demo")?;

    let mut frame = || -> TestResult<_> {
        let png = aot.render(&mut gpu)?;
        assert_eq!(png, interpreted.render(&mut other)?);
        assert_eq!(dynamic.get("overlap-pick")?, Value::String("front".into()));
        let image = xrack_assets::decode_png(png)?;
        let sample = |x: usize| {
            let start = (50 * image.size[0] as usize + x) * 4;
            <[u8; 4]>::try_from(&image.rgba[start..start + 4])
        };
        let stats = gpu.scene_draw_stats();
        assert_eq!(
            stats.scene_capture_passes,
            other.scene_draw_stats().scene_capture_passes
        );
        Ok((
            [
                sample(15)?,
                sample(57)?,
                sample(70)?,
                sample(88)?,
                sample(114)?,
            ],
            [gpu.scene_mesh_uploads(), gpu.scene_instance_uploads()],
            stats,
        ))
    };

    let (original, uploads, first) = frame()?;
    assert_eq!(app.get_overlap_pick(), "front");
    assert_ne!(original[0], original[1]);
    assert_eq!(original[1], original[3]);
    assert_ne!(original[3], original[4]);
    assert_eq!(
        first.scene_capture_passes, 0,
        "unused capture stays dormant"
    );

    app.set_route(true);
    dynamic.set("route", Value::Bool(true))?;
    let (filtered, reused, second) = frame()?;
    assert_eq!(
        filtered,
        [
            original[0],
            original[0],
            original[0],
            original[4],
            original[4]
        ]
    );
    assert_eq!(
        reused, uploads,
        "changing the mask keeps the original GPU instance order"
    );
    assert_eq!(second.scene_capture_passes, 0);
    assert_eq!(frame()?.2.viewport_renders, second.viewport_renders);

    app.set_show_replacement(true);
    dynamic.set("show-replacement", Value::Bool(true))?;
    let (replaced, _, captured) = frame()?;
    assert_eq!(
        replaced[1], original[0],
        "the original large surface was excluded"
    );
    assert!(replaced[2][2] > replaced[2][1] && replaced[2][2] > replaced[2][0]);
    assert_eq!(
        replaced[3], replaced[2],
        "captured depth occludes the ordinary mesh"
    );
    assert_eq!(replaced[4], original[4]);
    assert!(captured.scene_capture_passes > second.scene_capture_passes);

    app.set_share_depth(false);
    dynamic.set("share-depth", Value::Bool(false))?;
    let (color_only, _, unlinked) = frame()?;
    assert_eq!(color_only[2], replaced[2]);
    assert_eq!(
        color_only[3], original[4],
        "without depth the ordinary mesh draws over the capture"
    );

    app.set_route(false);
    dynamic.set("route", Value::Bool(false))?;
    let (restored, _, last) = frame()?;
    assert_eq!(restored[1], original[1]);
    assert_eq!(
        last.scene_capture_passes, unlinked.scene_capture_passes,
        "the viewport filter does not invalidate the capture texture"
    );
    Ok(())
}

#[test]
fn large_fragmented_instances_keep_pixels_and_order_on_gpu() -> TestResult {
    use scene3d_model_ui::{CameraRow, CullScene};
    use xrack_runtime::Color;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let limits = renderer.device.limits();
    let supports_compute = renderer
        .adapter
        .get_downlevel_capabilities()
        .flags
        .contains(wgpu::DownlevelFlags::COMPUTE_SHADERS)
        && limits.max_compute_invocations_per_workgroup >= 32
        && limits.max_compute_workgroup_size_x >= 32
        && limits.max_storage_buffers_per_shader_stage >= 3
        && limits.max_storage_buffer_binding_size >= 2051 * INSTANCE_BYTES
        && limits.max_compute_workgroups_per_dimension >= 65;
    let mut rows = vec![CameraRow {
        id: "view".into(),
        visible: true,
        z: 8.,
        scale_x: 1.,
        scale_y: 1.,
        scale_z: 1.,
        camera_kind: "orthographic".into(),
        camera_height: 8.,
        camera_near: 0.1,
        camera_far: 40.,
        camera_fov: 45.,
        ..Default::default()
    }];
    for i in 0..2051 {
        let n = i / 2;
        rows.push(CameraRow {
            mesh: "primitive:box".into(),
            visible: true,
            x: if i % 2 == 0 {
                (n % 32) as f64 * 0.2 - 3.1
            } else {
                40.
            },
            y: (n / 32) as f64 * 0.2 - 3.1,
            z: 0.,
            scale_x: 0.16,
            scale_y: 0.16,
            scale_z: 0.16,
            color: if n % 3 == 0 {
                Color(0x4488ddff)
            } else {
                Color(0xee8044ff)
            },
            ..Default::default()
        });
    }
    let rows = VecModel::from(rows);
    let mut generated = CullScene::new();
    generated.bind_model_actors(rows.clone());
    let weak = generated.as_weak();
    let mut scene = PreviewScene::new(Box::new(generated));
    let mut draw = |cull: bool| -> TestResult<_> {
        weak.upgrade().ok_or("missing cull scene")?.set_cull(cull);
        let pixels = scene.render(&mut renderer)?.to_vec();
        Ok((pixels, renderer.scene_draw_stats()))
    };
    let (all, before) = draw(false)?;
    let (culled, after) = draw(true)?;
    assert_eq!(all, culled);
    assert_eq!(after.color_draws - before.color_draws, 1);
    assert_eq!(after.color_instances - before.color_instances, 1026);
    if !supports_compute {
        assert_eq!(
            after.gpu_instance_compactions,
            before.gpu_instance_compactions
        );
        assert_eq!(
            after.color_compaction_uploads,
            before.color_compaction_uploads + 1
        );
        return Ok(());
    }
    assert_eq!(
        after.gpu_instance_compactions - before.gpu_instance_compactions,
        1
    );
    assert_eq!(
        after.gpu_compacted_instances - before.gpu_compacted_instances,
        1026
    );
    assert_eq!(
        after.gpu_compaction_mask_bytes - before.gpu_compaction_mask_bytes,
        65 * 8
    );
    assert_eq!(after.instance_upload_bytes, before.instance_upload_bytes);
    let mut changed = rows.row(33).ok_or("missing row")?;
    changed.color = Color(0x44ff77ff);
    rows.set_row(33, changed);
    let (edited, new) = draw(true)?;
    assert_ne!(edited, all);
    assert_eq!(
        new.gpu_instance_compactions,
        after.gpu_instance_compactions + 1
    );
    assert_eq!(edited, draw(false)?.0);
    Ok(())
}
