use crate::*;

#[test]
fn temporal_aa_follows_motion_then_settles_and_matches_both_backends() -> TestResult {
    use temporal_aa_ui::TemporalAaDemo;

    const NAME: &str = "examples/puzzle3d/temporal_aa.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("TemporalAaDemo")?;
    let app = TemporalAaDemo::new();
    let weak = app.as_weak();
    let mut generated = PreviewScene::new(Box::new(app));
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
        angle: f64,
        temporal: bool,
        progressive: bool,
        warm: bool,
        texture_size: i64,
        msaa: bool,
    }
    let initial = State {
        angle: 0.0,
        temporal: false,
        progressive: false,
        warm: true,
        texture_size: 0,
        msaa: false,
    };
    let mut draw = |state: State, work: [u64; 4], pending| -> TestResult<Vec<u8>> {
        let mut app = weak.upgrade().ok_or("missing temporal demo")?;
        app.set_angle(state.angle);
        app.set_temporal(state.temporal);
        app.set_progressive(state.progressive);
        app.set_warm(state.warm);
        app.set_texture_size(state.texture_size);
        app.set_msaa(state.msaa);
        for (name, value) in [
            ("angle", Value::Float(state.angle)),
            ("temporal", Value::Bool(state.temporal)),
            ("progressive", Value::Bool(state.progressive)),
            ("warm", Value::Bool(state.warm)),
            ("texture-size", Value::Int(state.texture_size)),
            ("msaa", Value::Bool(state.msaa)),
        ] {
            dynamic.set(name, value)?;
        }
        let before = gpu.scene_draw_stats();
        let png = generated.render_animated(&mut gpu)?.to_vec();
        assert!(png.as_slice() == interpreted.render_animated(&mut preview_gpu)?);
        let after = gpu.scene_draw_stats();
        assert_eq!(
            [
                after.viewport_renders - before.viewport_renders,
                after.temporal_aa_samples - before.temporal_aa_samples,
                after.temporal_aa_blends - before.temporal_aa_blends,
                after.progressive_aa_samples - before.progressive_aa_samples,
            ],
            work,
            "{state:?}"
        );
        assert_eq!(gpu.needs_redraw(), pending);
        assert_eq!(generated.next_frame_delay().is_some(), pending);
        assert_eq!(interpreted.next_frame_delay().is_some(), pending);
        Ok(png)
    };

    let baseline = draw(initial, [2, 0, 0, 0], false)?;
    let enabled = State {
        temporal: true,
        ..initial
    };
    let _ = draw(enabled, [1, 1, 0, 0], true)?;
    let filtered = draw(enabled, [1, 1, 1, 0], false)?;
    assert!(filtered != baseline);
    assert!(draw(enabled, [0, 0, 0, 0], false)? == filtered);

    // Keep history across both model transforms and a changing orbit camera.
    for angle in [15.0, 42.0, 85.0] {
        let _ = draw(State { angle, ..enabled }, [2, 1, 1, 0], true)?;
    }
    let moved = State {
        angle: 85.0,
        ..enabled
    };
    let settled = draw(moved, [1, 1, 1, 0], false)?;
    let _ = draw(
        State {
            temporal: false,
            ..moved
        },
        [1, 0, 0, 0],
        false,
    )?;
    let _ = draw(moved, [1, 1, 0, 0], true)?;
    let cold_settled = draw(moved, [1, 1, 1, 0], false)?;
    assert!(
        settled == cold_settled,
        "previous motion cannot survive two stable samples"
    );

    let switched = State {
        warm: false,
        ..moved
    };
    let _ = draw(switched, [2, 1, 0, 0], true)?;
    let resized = State {
        texture_size: 192,
        ..switched
    };
    let _ = draw(resized, [1, 1, 0, 0], true)?;
    let _ = draw(resized, [1, 1, 1, 0], false)?;

    let dual = State {
        progressive: true,
        ..resized
    };
    let _ = draw(dual, [1, 1, 0, 0], true)?;
    let dual_moved = State {
        angle: 112.0,
        ..dual
    };
    let _ = draw(dual_moved, [2, 1, 1, 0], true)?;
    for step in 0..4 {
        let _ = draw(dual_moved, [1, 0, 0, 1], step < 3)?;
    }
    let _ = draw(dual_moved, [0, 0, 0, 0], false)?;
    let _ = draw(
        State {
            angle: 125.0,
            ..dual_moved
        },
        [2, 1, 0, 0],
        true,
    )?;
    let _ = draw(
        State {
            msaa: true,
            progressive: false,
            ..dual_moved
        },
        [2, 0, 0, 0],
        false,
    )?;
    Ok(())
}

#[test]
fn screen_indirect_light_bounces_color_and_shares_the_opaque_pass() -> TestResult {
    use screen_indirect_ui::ScreenIndirectDemo;

    const NAME: &str = "examples/puzzle3d/screen_indirect.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ScreenIndirectDemo")?;
    let generated = ScreenIndirectDemo::new();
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

    #[derive(Clone, Copy, Debug)]
    struct State {
        enabled: bool,
        indirect: bool,
        bounce: bool,
        bounce_factor: f64,
        warm: bool,
        strength: f64,
        occlusion: f64,
        ambient: f64,
        scale: f64,
        msaa: bool,
        sample_count: i64,
        ssr: bool,
        ssao: bool,
    }
    struct Frame {
        view: Vec<u8>,
        rays: [u64; 2],
        bounce: [u64; 2],
        depth: u64,
        geometry: u64,
        ssao: u64,
        samples: u32,
    }
    let base = State {
        enabled: false,
        indirect: true,
        bounce: false,
        bounce_factor: 0.5,
        warm: true,
        strength: 3.0,
        occlusion: 0.0,
        ambient: 0.32,
        scale: 0.5,
        msaa: false,
        sample_count: 0,
        ssr: false,
        ssao: false,
    };
    let mut draw = |state: State| -> TestResult<Frame> {
        let mut app = weak.upgrade().ok_or("missing screen indirect demo")?;
        app.set_global_light(state.enabled);
        app.set_indirect_light(state.indirect);
        app.set_second_bounce(state.bounce);
        app.set_bounce_factor(state.bounce_factor);
        app.set_warm_panel(state.warm);
        app.set_strength(state.strength);
        app.set_occlusion(state.occlusion);
        app.set_ambient_level(state.ambient);
        app.set_buffer_scale(state.scale);
        app.set_msaa(state.msaa);
        app.set_msaa_count(state.sample_count);
        app.set_reflect_screen(state.ssr);
        app.set_ambient_occlusion(state.ssao);
        for (name, value) in [
            ("global-light", Value::Bool(state.enabled)),
            ("indirect-light", Value::Bool(state.indirect)),
            ("second-bounce", Value::Bool(state.bounce)),
            ("bounce-factor", Value::Float(state.bounce_factor)),
            ("warm-panel", Value::Bool(state.warm)),
            ("strength", Value::Float(state.strength)),
            ("occlusion", Value::Float(state.occlusion)),
            ("ambient-level", Value::Float(state.ambient)),
            ("buffer-scale", Value::Float(state.scale)),
            ("msaa", Value::Bool(state.msaa)),
            ("msaa-count", Value::Int(state.sample_count)),
            ("reflect-screen", Value::Bool(state.ssr)),
            ("ambient-occlusion", Value::Bool(state.ssao)),
        ] {
            dynamic.set(name, value)?;
        }
        let before = gpu.scene_draw_stats();
        let preview_before = preview_gpu.scene_draw_stats();
        let image = aot.render(&mut gpu)?.to_vec();
        assert!(
            image.as_slice() == interpreted.render(&mut preview_gpu)?,
            "{state:?}"
        );
        let after = gpu.scene_draw_stats();
        let preview_after = preview_gpu.scene_draw_stats();
        let bounce = [
            after.screen_indirect_bounce_passes - before.screen_indirect_bounce_passes,
            after.screen_indirect_bounce_pixels - before.screen_indirect_bounce_pixels,
        ];
        assert_eq!(
            bounce,
            [
                preview_after.screen_indirect_bounce_passes
                    - preview_before.screen_indirect_bounce_passes,
                preview_after.screen_indirect_bounce_pixels
                    - preview_before.screen_indirect_bounce_pixels,
            ]
        );
        Ok(Frame {
            samples: after.last_sample_count,
            view: xrack_assets::decode_png(&image)?.rgba[..600 * 340 * 4].to_vec(),
            rays: [
                after.screen_indirect_pixels - before.screen_indirect_pixels,
                after.screen_reflection_pixels - before.screen_reflection_pixels,
            ],
            bounce,
            depth: after.opaque_depth_captures - before.opaque_depth_captures,
            geometry: after.color_draws - before.color_draws,
            ssao: after.occlusion_evaluations - before.occlusion_evaluations,
        })
    };

    let warm_off = draw(base)?;
    let cool = State {
        warm: false,
        ..base
    };
    let cool_off = draw(cool)?;
    let warm_on = draw(State {
        enabled: true,
        ..base
    })?;
    let cached = draw(State {
        enabled: true,
        ..base
    })?;
    let cool_on = draw(State {
        enabled: true,
        ..cool
    })?;
    assert_eq!(warm_off.rays, [0, 0]);
    assert_eq!(warm_on.rays, [300 * 170, 0]);
    assert_eq!(warm_on.geometry, warm_off.geometry);
    assert_eq!([cached.rays[0], cached.rays[1], cached.geometry], [0; 3]);
    assert!(cached.view == warm_on.view);
    // Compare only receivers whose direct color is identical with either
    // emitter. A changed panel pixel alone cannot satisfy the assertion.
    let spill = warm_off
        .view
        .chunks_exact(4)
        .zip(cool_off.view.chunks_exact(4))
        .zip(
            warm_on
                .view
                .chunks_exact(4)
                .zip(cool_on.view.chunks_exact(4)),
        )
        .filter(|((old, other), (warm, cool))| {
            old == other
                && warm[0] > cool[0].saturating_add(3)
                && cool[2] > warm[2].saturating_add(3)
        })
        .count();
    assert!(spill > 100, "only {spill} receiver pixels changed hue");
    eprintln!("Screen-space bounce changed hue at {spill} receiver pixels");

    let second_bounce = State {
        enabled: true,
        bounce: true,
        bounce_factor: 1.0,
        ..base
    };
    let second = draw(second_bounce)?;
    assert_eq!(second.bounce, [1, 300 * 170]);
    assert_eq!(second.rays, warm_on.rays);
    assert_eq!(second.geometry, warm_on.geometry);
    let brighter = second
        .view
        .chunks_exact(4)
        .zip(warm_on.view.chunks_exact(4))
        .filter(|(new, old)| new[0] > old[0].saturating_add(2))
        .count();
    assert!(
        brighter > 50,
        "only {brighter} pixels visibly received the second bounce"
    );
    assert!(
        second
            .view
            .iter()
            .zip(&warm_on.view)
            .all(|(new, old)| new.saturating_add(1) >= *old)
    );
    let held = draw(second_bounce)?;
    assert_eq!(held.bounce, [0; 2]);
    assert!(held.view == second.view);
    let zero_factor = draw(State {
        bounce_factor: 0.0,
        ..second_bounce
    })?;
    assert_eq!(zero_factor.bounce, [0; 2]);
    assert!(zero_factor.view == warm_on.view);
    let second_msaa = draw(State {
        msaa: true,
        ssr: true,
        ..second_bounce
    })?;
    assert_eq!(second_msaa.bounce, [1, 300 * 170]);
    assert_eq!(second_msaa.rays, [300 * 170, 300 * 170]);
    for requested in [8, 2, 1, 4] {
        let frame = draw(State {
            sample_count: requested,
            msaa: true,
            ssr: true,
            ..second_bounce
        })?;
        let actual = i64::from(frame.samples);
        assert!([1, 2, 4, 8].contains(&actual) && actual <= requested);
        assert_eq!(frame.depth, u64::from(actual > 1));
        assert_eq!(frame.bounce, second_msaa.bounce);
        assert_eq!(frame.rays, second_msaa.rays);
        assert_eq!(frame.geometry, second_msaa.geometry);
        if actual == 4 {
            assert!(frame.view == second_msaa.view, "requested {requested}");
        }
        eprintln!("joint SSR/SSGI requested {requested} samples, rendered {actual}");
    }

    let ao_only = State {
        enabled: true,
        strength: 0.0,
        occlusion: 1.0,
        ..base
    };
    let ao = draw(ao_only)?;
    let toggled_ao = draw(State {
        indirect: false,
        bounce: true,
        strength: 8.0,
        ..ao_only
    })?;
    assert!(toggled_ao.view == ao.view);
    assert_eq!(toggled_ao.bounce, [0; 2]);
    let darkened = ao
        .view
        .iter()
        .zip(&warm_off.view)
        .filter(|(a, b)| a.saturating_add(3) < **b)
        .count();
    assert!(darkened > 100);
    assert!(
        ao.view
            .iter()
            .zip(&warm_off.view)
            .all(|(a, b)| *a <= b.saturating_add(1))
    );
    let direct = draw(State {
        ambient: 0.0,
        ..base
    })?;
    let direct_with_ao = draw(State {
        ambient: 0.0,
        ..ao_only
    })?;
    assert!(
        direct
            .view
            .iter()
            .zip(&direct_with_ao.view)
            .all(|(a, b)| a.abs_diff(*b) <= 1),
        "occlusion must not attenuate direct light"
    );
    let zero = draw(State {
        enabled: true,
        strength: 0.0,
        ..base
    })?;
    assert_eq!(zero.rays, [0, 0]);
    let _ = draw(State {
        enabled: true,
        scale: 0.25,
        ..base
    })?;
    let combined = State {
        enabled: true,
        msaa: true,
        ssr: true,
        ..base
    };
    let both = draw(combined)?;
    let plain = draw(State {
        enabled: false,
        ssr: false,
        ..combined
    })?;
    assert_eq!(both.rays, [300 * 170; 2]);
    assert_eq!(both.depth, 1);
    assert_eq!(both.geometry, plain.geometry);
    assert!(both.view != plain.view);
    let quarter = draw(State {
        scale: 0.25,
        ..combined
    })?;
    assert_eq!(quarter.rays, [150 * 85, 300 * 170]);
    assert_eq!(quarter.depth, 1);
    let replacement = draw(State {
        ssao: true,
        ..ao_only
    })?;
    assert_eq!(replacement.ssao, 0);
    let separate = draw(State {
        enabled: true,
        ssao: true,
        ..base
    })?;
    assert_eq!(separate.ssao, 1);
    Ok(())
}

#[test]
fn temporal_history_tracks_the_viewport_name_across_owned_and_static_ids() -> TestResult {
    let mut app = temporal_aa_ui::TemporalAaDemo::new();
    app.set_progressive(false);
    let mut scene = app.render();
    let slot = scene
        .children
        .iter()
        .position(|node| node.element_id() == Some("filtered"))
        .ok_or("missing temporal comparison viewport")?;
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let input = xrack_layout::Interaction::default();

    // A new ID at the same path cannot inherit the previous viewport's history.
    for (i, name) in ["first-view", "second-view"].into_iter().enumerate() {
        scene.children_mut()[slot].set_owned_id(Some(name.into()));
        let _ = gpu.snapshot(&scene, 760, 352, 1.0, &input)?;
        let stats = gpu.scene_draw_stats();
        assert_eq!(stats.temporal_aa_samples, i as u64 + 1);
        assert_eq!(stats.temporal_aa_blends, 0);
        assert!(gpu.needs_redraw());
    }

    // The source of the same name may change without changing the viewport.
    scene.children_mut()[slot].set_static_id(Some("second-view"));
    let _ = gpu.snapshot(&scene, 760, 352, 1.0, &input)?;
    assert_eq!(gpu.scene_draw_stats().temporal_aa_blends, 1);
    assert!(!gpu.needs_redraw());
    Ok(())
}

#[test]
fn temporal_history_clears_after_aborted_hdr_supersampled_frame() -> TestResult {
    use xrack_layout::Interaction;
    use xrack_runtime::Length;

    let mut app = temporal_aa_ui::TemporalAaDemo::new();
    app.set_progressive(false);
    let mut scene = app.render();
    let view = scene
        .children_mut()
        .iter_mut()
        .find(|node| node.element_id() == Some("filtered"))
        .ok_or("missing temporal comparison viewport")?;
    view.write_input("scene-hdr", true);
    view.write_input("supersampling", 1.5);
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let input = Interaction::default();
    let first = gpu.snapshot(&scene, 760, 352, 1.0, &input)?;
    let stats = gpu.scene_draw_stats();
    assert_eq!(stats.hdr_resolves, 1);
    assert_eq!(stats.supersample_resolves, 1);
    assert_eq!(stats.temporal_aa_samples, 1);
    assert_eq!(stats.temporal_aa_blends, 0);

    let registration = xrack_renderer_wgpu::register_gpu("abort-temporal-aa", |_| {
        Err("interrupted temporal frame".into())
    })?;
    let mut broken = Node::new("CustomRender", Some("abort"));
    for (name, value) in [
        ("renderer", Value::String("abort-temporal-aa".into())),
        ("width", Value::Length(Length(24.0))),
        ("height", Value::Length(Length(24.0))),
        ("z", Value::Float(200.0)),
    ] {
        broken.try_set_property(name, value).unwrap();
    }
    let mut failing = scene.clone();
    failing.push_child(broken);
    let error = gpu
        .snapshot(&failing, 760, 352, 1.0, &input)
        .err()
        .ok_or("expected failed temporal frame")?;
    assert!(error.contains("interrupted temporal frame"));
    assert_eq!(gpu.scene_draw_stats().temporal_aa_blends, 1);
    drop(registration);

    let restarted = gpu.snapshot(&scene, 760, 352, 1.0, &input)?;
    assert!(restarted.rgba == first.rgba);
    assert_eq!(gpu.scene_draw_stats().temporal_aa_blends, 1);
    assert!(gpu.needs_redraw());
    let _ = gpu.snapshot(&scene, 760, 352, 1.0, &input)?;
    assert_eq!(gpu.scene_draw_stats().temporal_aa_blends, 2);
    assert!(!gpu.needs_redraw());
    Ok(())
}

#[test]
fn material_culling_matches_rendering_rays_and_marquee_for_mirrored_meshes() -> TestResult {
    use material_cull_ui::MaterialCullDemo;
    use xrack_runtime::Hit3D;

    const NAME: &str = "examples/puzzle3d/material_cull.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("MaterialCullDemo")?;
    let generated = MaterialCullDemo::new();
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
    struct State {
        mode: &'static str,
        rear: bool,
        slot_override: bool,
        prepass: bool,
        motion: bool,
        shadows: bool,
        perspective: bool,
        mirror_y: bool,
    }
    let initial = State {
        mode: "back",
        rear: false,
        slot_override: false,
        prepass: false,
        motion: false,
        shadows: false,
        perspective: false,
        mirror_y: false,
    };
    struct Frame {
        pixels: [[u8; 4]; 2],
        hits: [Hit3D; 2],
        rows: [Vec<i64>; 2],
        uploads: u64,
        prepasses: u64,
        motion_draws: u64,
        shadow: Vec<u8>,
    }
    let mut render = |state: State| -> TestResult<Frame> {
        let mut app = weak.upgrade().ok_or("missing material culling demo")?;
        app.set_mode(state.mode.into());
        app.set_rear(state.rear);
        app.set_slot_override(state.slot_override);
        app.set_prepass(state.prepass);
        app.set_motion(state.motion);
        app.set_shadows(state.shadows);
        app.set_perspective(state.perspective);
        app.set_mirror_y(state.mirror_y);
        for (name, value) in [
            ("mode", Value::String(state.mode.into())),
            ("rear", Value::Bool(state.rear)),
            ("slot-override", Value::Bool(state.slot_override)),
            ("prepass", Value::Bool(state.prepass)),
            ("motion", Value::Bool(state.motion)),
            ("shadows", Value::Bool(state.shadows)),
            ("perspective", Value::Bool(state.perspective)),
            ("mirror-y", Value::Bool(state.mirror_y)),
        ] {
            dynamic.set(name, value)?;
        }

        let before = gpu.scene_draw_stats();
        let png = aot.render(&mut gpu)?.to_vec();
        assert_eq!(png, interpreted.render(&mut preview_gpu)?);
        let after = gpu.scene_draw_stats();
        let hits = [app.get_left_hit(), app.get_right_hit()];
        for (name, hit) in ["left-hit", "right-hit"].into_iter().zip(&hits) {
            assert_eq!(dynamic.get(name)?, Value::Hit3D(hit.clone()));
        }
        let rows = [app.get_all_rows(), app.get_partial_rows()];
        for (name, list) in ["all-rows", "partial-rows"].into_iter().zip(&rows) {
            let dynamic_rows = match dynamic.get(name)? {
                Value::IntList(values) => values.to_vec(),
                Value::IntModel(model) => model.snapshot(),
                _ => return Err(format!("missing interpreted selection {name}").into()),
            };
            assert_eq!(list, &dynamic_rows, "{name}");
        }
        let raster = xrack_assets::decode_png(&png)?;
        assert_eq!(raster.size, [600, 372]);
        let columns = if state.perspective {
            [240, 360]
        } else {
            [200, 400]
        };
        let pixels = columns.map(|x| {
            let start = (160 * 600 + x) * 4;
            std::array::from_fn(|channel| raster.rgba[start + channel])
        });
        Ok(Frame {
            pixels,
            hits,
            rows,
            uploads: gpu.scene_mesh_uploads(),
            prepasses: after.material_depth_prepass_draws - before.material_depth_prepass_draws,
            motion_draws: after.motion_vector_draws - before.motion_vector_draws,
            shadow: raster
                .rgba
                .chunks_exact(2400)
                .take(320)
                .flat_map(|row| row[..4 * 150].iter().chain(&row[4 * 455..]).copied())
                .collect(),
        })
    };

    let panel = [0xe4, 0x68, 0x32, 255];
    let clear = [0x22, 0x33, 0x4b, 255];
    let check = |frame: &Frame, visible, rear| {
        assert_eq!(frame.pixels, [if visible { panel } else { clear }; 2]);
        for hit in &frame.hits {
            assert_eq!(hit.valid, visible);
            if visible {
                assert_eq!(hit.object_id, "panels");
                assert!(if rear {
                    hit.normal.z < -0.99
                } else {
                    hit.normal.z > 0.99
                });
            }
        }
        for list in &frame.rows {
            assert_eq!(list.as_slice(), if visible { &[2][..] } else { &[][..] });
        }
    };

    let original = render(initial)?;
    check(&original, true, false);
    let mirrored_parent = render(State {
        mirror_y: true,
        ..initial
    })?;
    check(&mirrored_parent, true, false);
    assert_eq!(mirrored_parent.uploads, original.uploads);
    for (mode, rear, visible) in [
        ("back", true, false),
        ("front", false, false),
        ("front", true, true),
        ("none", false, true),
        ("none", true, true),
    ] {
        let frame = render(State {
            mode,
            rear,
            ..initial
        })?;
        check(&frame, visible, rear);
        assert_eq!(
            frame.uploads, original.uploads,
            "culling changes pipeline state, not mesh buffers"
        );
    }

    check(
        &render(State {
            mode: "front",
            slot_override: true,
            ..initial
        })?,
        true,
        false,
    );
    check(
        &render(State {
            mode: "front",
            perspective: true,
            ..initial
        })?,
        false,
        false,
    );
    check(
        &render(State {
            mode: "front",
            perspective: true,
            rear: true,
            ..initial
        })?,
        true,
        true,
    );

    let prepass = render(State {
        mode: "front",
        prepass: true,
        ..initial
    })?;
    check(&prepass, false, false);
    assert!(prepass.prepasses > 0);
    check(
        &render(State {
            mode: "front",
            prepass: true,
            rear: true,
            ..initial
        })?,
        true,
        true,
    );
    let motion = render(State {
        mode: "front",
        motion: true,
        rear: true,
        ..initial
    })?;
    check(&motion, true, true);
    assert!(motion.motion_draws > 0);

    let shadowed = render(State {
        shadows: true,
        ..initial
    })?;
    let culled_shadow = render(State {
        mode: "front",
        shadows: true,
        ..initial
    })?;
    assert!(
        shadowed
            .shadow
            .iter()
            .zip(&culled_shadow.shadow)
            .any(|(&a, &b)| a.abs_diff(b) > 5)
    );
    Ok(())
}
