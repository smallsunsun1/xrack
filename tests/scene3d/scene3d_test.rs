mod cases;
use puzzle_ui::Puzzle3D;
use xrack_layout::{LayoutNode, Point};
use xrack_renderer_wgpu::{
    Renderer,
    preview::{PointerContact, PreviewScene},
};
use xrack_runtime::ItemKind;
use xrack_runtime::{
    Component, Node, Value, VecModel,
    scene3d::{Mesh3D, SceneCamera},
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const INSTANCE_BYTES: u64 = 72;

fn output_format_supported(gpu: &Renderer, format: wgpu::TextureFormat, blended: bool) -> bool {
    use wgpu::{Features, TextureFormatFeatureFlags as Flags, TextureUsages as Usages};

    let features = gpu.device.features();
    if !features.contains(format.required_features())
        || matches!(
            format,
            wgpu::TextureFormat::R32Float
                | wgpu::TextureFormat::Rg32Float
                | wgpu::TextureFormat::Rgba32Float
        ) && !features.contains(Features::FLOAT32_FILTERABLE)
    {
        return false;
    }
    let support = if features.contains(Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES) {
        gpu.adapter.get_texture_format_features(format)
    } else {
        format.guaranteed_format_features(features)
    };
    support
        .allowed_usages
        .contains(Usages::RENDER_ATTACHMENT | Usages::TEXTURE_BINDING)
        && support.flags.contains(Flags::FILTERABLE)
        && (!blended || support.flags.contains(Flags::BLENDABLE))
}

fn viewport<'a>(node: &'a Node, layout: &'a LayoutNode) -> Option<(&'a Node, &'a LayoutNode)> {
    if node.kind == ItemKind::SceneView3D {
        return Some((node, layout));
    }
    layout
        .children_in_paint_order(node)
        .find_map(|(_, node, layout)| viewport(node, layout))
}

fn inspect(scene: &PreviewScene) -> TestResult<(&Node, &LayoutNode)> {
    let (node, layout, _) = scene
        .inspect_frame()
        .ok_or("preview needs a prepared frame")?;
    viewport(node, layout).ok_or_else(|| "missing SceneView3D".into())
}

#[test]
fn combined_scene_keeps_source_rows_and_mounts_in_both_backends() -> TestResult {
    use content_layers_ui::CombinedSceneDemo;
    use xrack_runtime::{PhysicsBodySpec, PhysicsShapeSpec, PhysicsWorld3D, Point3D, Vector3D};

    const NAME: &str = "examples/puzzle3d/content_layers.xr";
    let preview =
        xrack_compiler::prepare_preview(&std::fs::read_to_string(NAME)?, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("CombinedSceneDemo")?;
    let app = CombinedSceneDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let device = pollster::block_on(xrack_renderer_wgpu::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let mut app = weak.upgrade().ok_or("missing combined demo")?;
    let frame = |aot: &mut PreviewScene,
                 interpreted: &mut PreviewScene,
                 gpu: &mut Renderer,
                 preview_gpu: &mut Renderer|
     -> TestResult<Vec<u8>> {
        let png = aot.render(gpu)?.to_vec();
        assert_eq!(png, interpreted.render(preview_gpu)?);
        Ok(xrack_assets::decode_png(&png)?.rgba)
    };
    let near = |actual: f64, expected: f64| {
        assert!((actual - expected).abs() < 0.0001, "{actual} vs {expected}");
    };
    let before = frame(&mut aot, &mut interpreted, &mut gpu, &mut preview_gpu)?;
    let left = app.get_left_hit();
    let right = app.get_right_hit();
    let shared = app.get_shared_hit();
    let contact = app.get_right_contact();
    for (name, hit, id, row) in [
        ("left-hit", left, "left-token", 7),
        ("right-hit", right.clone(), "right-token", 7),
        ("shared-hit", shared.clone(), "landmark", 3),
        ("right-contact", contact.clone(), "right-token", 7),
    ] {
        assert!(hit.valid, "{name}");
        assert_eq!(hit.object_id, id);
        assert_eq!(hit.row_index, row);
        assert_eq!(dynamic.get(name)?, Value::Hit3D(hit));
    }
    // The selected camera uses the shared landmark's coarse mesh.
    near(shared.position.z, 0.5);
    // Authored colliders in the local fragment keep their own dimensions.
    assert!(contact.distance > right.distance);
    near(app.get_right_axis().z, -1.0);
    assert_eq!(
        dynamic.get("right-axis")?,
        Value::Vector3D(app.get_right_axis())
    );

    let kept_left = app.get_left_scene();
    let old_right = app.get_right_scene();
    let Value::SceneObjects(dynamic_right) = dynamic.get("right-scene")? else {
        return Err("missing interpreted combined scene".into());
    };
    let world = PhysicsWorld3D::new(Vector3D::default(), 1.0 / 60.0);
    let moved = Point3D::new(2.5, 0.25, 0.4);
    assert!(world.sync_bodies(
        vec![PhysicsBodySpec {
            id: "right-body".into(),
            kind: "fixed".into(),
            position: moved,
            rotation: Vector3D::default(),
            orientation: None,
            collision: None,
            axis_locks: None,
            shapes: vec![PhysicsShapeSpec {
                shape: "box".into(),
                position: Point3D::default(),
                size: Vector3D::new(1.0, 1.0, 1.0),
                angles: [0.0; 3],
                mesh: String::new(),
            }],
            mass: 0.0,
            friction: 0.5,
            restitution: 0.0,
        }],
        |_| None,
    ));
    for scene in [&old_right, &dynamic_right] {
        let resolved = scene.resolve_physics(&world);
        assert!(std::sync::Arc::ptr_eq(
            &resolved,
            &scene.resolve_physics(&world)
        ));
        let placed = resolved.instance([7, -1, -1]);
        assert!(placed.valid);
        assert_eq!(placed.object_id, "right-token");
        near(placed.origin.x, moved.x);
        near(placed.origin.y, moved.y);
        near(placed.origin.z, moved.z);
        near(scene.instance([7, -1, -1]).origin.x, 1.25);
        assert_eq!(resolved.instance([3, -1, -1]), scene.instance([3, -1, -1]));
    }

    let cache = xrack_runtime::scene3d::SceneProjectionCache::new();
    let nested = cache.combine_scenes(&kept_left, &old_right);
    assert!(std::sync::Arc::ptr_eq(
        &nested,
        &cache.combine_scenes(&kept_left, &old_right)
    ));
    assert_eq!(nested.instance([7, -1, -1]).object_id, "left-token");
    assert_eq!(nested.instance([15, -1, -1]).object_id, "right-token");
    assert!(nested.camera("shared-eye", [240.0, 220.0]).is_some());
    assert!(nested.camera("right-eye", [240.0, 220.0]).is_some());

    let renders = gpu.scene_draw_stats().viewport_renders;
    assert_eq!(
        frame(&mut aot, &mut interpreted, &mut gpu, &mut preview_gpu)?,
        before
    );
    assert_eq!(gpu.scene_draw_stats().viewport_renders, renders);

    app.set_show_extra(false);
    dynamic.set("show-extra", Value::Bool(false))?;
    let after = frame(&mut aot, &mut interpreted, &mut gpu, &mut preview_gpu)?;
    assert!(std::sync::Arc::ptr_eq(&kept_left, &app.get_left_scene()));
    assert!(!std::sync::Arc::ptr_eq(&old_right, &app.get_right_scene()));
    assert_eq!(gpu.scene_draw_stats().viewport_renders, renders + 1);
    for (old, new) in before
        .chunks_exact(520 * 4)
        .zip(after.chunks_exact(520 * 4))
    {
        assert_eq!(&old[..252 * 4], &new[..252 * 4]);
    }
    assert_ne!(before, after);
    for (name, hit) in [
        ("right-hit", app.get_right_hit()),
        ("right-contact", app.get_right_contact()),
    ] {
        assert!(!hit.valid, "{name}");
        assert_eq!(dynamic.get(name)?, Value::Hit3D(hit));
    }
    assert_eq!(app.get_shared_hit(), shared);
    Ok(())
}

#[test]
fn content_layers_share_model_buffers_across_views_and_filter_shadows_and_picks() -> TestResult {
    use content_layers_ui::ContentLayersDemo;
    use xrack_runtime::scene3d::Hit3D;

    const NAME: &str = "examples/puzzle3d/content_layers.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ContentLayersDemo")?;
    let app = ContentLayersDemo::new();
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
    // With temporal rays each viewport advances its own sample sequence.
    // Keep the same masks in a third view, but never move its hidden caster
    // or disable its frustum culling. Compare the same samples after each edit.
    let fixed = ContentLayersDemo::new();
    let fixed_handle = fixed.as_weak();
    let mut reference = PreviewScene::new(Box::new(fixed));
    let mut reference_gpu = None;
    struct Frame {
        image: xrack_assets::Raster,
        traced: bool,
        submitted: u64,
        layers: u64,
        clipped: u64,
        shadow_passes: u64,
        uploads: [u64; 2],
    }
    let mut draw = |mask, hidden_x, culling, expected: &[&str]| -> TestResult<Frame> {
        let mut app = weak.upgrade().ok_or("missing layer demo")?;
        app.set_mask(mask);
        app.set_hidden_x(hidden_x);
        app.set_culling(culling);
        dynamic.set("mask", Value::Int(mask))?;
        dynamic.set("hidden-x", Value::Float(hidden_x))?;
        dynamic.set("culling", Value::Bool(culling))?;
        let first = expected.first().copied().unwrap_or_default();
        assert_eq!(app.get_picked(), first);
        assert_eq!(dynamic.get("picked")?, Value::String(first.into()));
        assert_eq!(app.get_map_picked(), "objective");
        assert_eq!(
            dynamic.get("map-picked")?,
            Value::String("objective".into())
        );
        for (name, hit, id) in [
            ("hit", app.get_hit(), first),
            ("ray-hit", app.get_ray_hit(), first),
            ("map-hit", app.get_map_hit(), "objective"),
        ] {
            assert_eq!((hit.valid, hit.object_id.as_str()), (!id.is_empty(), id));
            assert_eq!(dynamic.get(name)?, Value::Hit3D(hit));
        }
        let ids = |hits: &VecModel<Hit3D>| {
            (0..hits.len())
                .filter_map(|i| hits.row(i))
                .map(|hit| hit.object_id.clone())
                .collect::<Vec<_>>()
        };
        for (name, hits) in [
            ("hits", app.get_hits()),
            ("map-hits", app.get_map_hits()),
            ("ray-hits", app.get_ray_hits()),
        ] {
            assert_eq!(
                hits.iter()
                    .map(|hit| hit.object_id.as_str())
                    .collect::<Vec<_>>(),
                expected
            );
            let Value::Hit3DList(interpreted_hits) = dynamic.get(name)? else {
                return Err("expected scene hit list".into());
            };
            assert_eq!(ids(&interpreted_hits), expected);
        }
        let prior = gpu.scene_draw_stats();
        let png = aot.render(&mut gpu)?.to_vec();
        let after = gpu.scene_draw_stats();
        assert!(
            png.as_slice() == interpreted.render(&mut preview_gpu)?,
            "layer mask {mask}"
        );
        if after.ray_frames > 0 && reference_gpu.is_none() {
            reference_gpu = Some(renderer()?);
        }
        if let Some(ref_gpu) = &mut reference_gpu {
            fixed_handle
                .upgrade()
                .ok_or("missing layer reference")?
                .set_mask(mask);
            assert!(
                png.as_slice() == reference.render(ref_gpu)?,
                "hidden caster or culling changed a visible sample at mask {mask}"
            );
            assert_eq!(
                after.ray_history_frames,
                ref_gpu.scene_draw_stats().ray_history_frames
            );
        }
        let (root, _, _) = aot.inspect_frame().ok_or("missing rendered layer scene")?;
        let models: Vec<_> = root
            .materialized_children()
            .filter_map(|(_, node)| {
                if let Some(xrack_runtime::PropertyRef::SceneObjects(model)) =
                    node.properties.get("model")
                {
                    Some(model)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(models.len(), 2);
        assert!(std::sync::Arc::ptr_eq(models[0], models[1]));
        Ok(Frame {
            image: xrack_assets::decode_png(&png)?,
            traced: after.ray_frames != 0,
            submitted: after.color_instances - prior.color_instances,
            layers: after.layer_filtered_instances - prior.layer_filtered_instances,
            clipped: after.culled_instances - prior.culled_instances,
            shadow_passes: gpu.scene_shadow_passes(),
            uploads: [gpu.scene_mesh_uploads(), gpu.scene_instance_uploads()],
        })
    };
    let main = draw(1, -2.0, true, &["marker"])?;
    assert_eq!((main.submitted, main.layers, main.clipped), (6, 5, 1));
    assert_eq!(
        main.uploads[1], 1,
        "both views share the GPU instance buffer"
    );
    let pixel = |image: &xrack_assets::Raster, x: usize, y: usize| -> [u8; 4] {
        let i = (y * 552 + x) * 4;
        std::array::from_fn(|channel| image.rgba[i + channel])
    };
    let left_reflection = pixel(&main.image, 218, 142);
    let right_reflection = pixel(&main.image, 490, 142);
    assert!(
        left_reflection[0] > left_reflection[2].saturating_add(30),
        "{left_reflection:?}"
    );
    assert!(
        right_reflection[2] > right_reflection[0].saturating_add(30),
        "{right_reflection:?}"
    );

    let objective = draw(2, -2.0, true, &["objective"])?;
    assert_eq!(
        (objective.submitted, objective.layers, objective.clipped),
        (6, 6, 0)
    );
    assert_eq!(objective.uploads, main.uploads);
    assert_eq!(pixel(&objective.image, 218, 142), right_reflection);
    let combined = draw(-1, -2.0, true, &["objective", "marker"])?;
    assert_eq!(
        (combined.submitted, combined.layers, combined.clipped),
        (8, 3, 1)
    );
    assert_eq!(combined.uploads, main.uploads);
    let empty = draw(0, -2.0, true, &[])?;
    assert_eq!((empty.submitted, empty.layers, empty.clipped), (3, 9, 0));
    assert_eq!(empty.uploads, main.uploads);

    let base = draw(1, -2.0, true, &["marker"])?;
    let moved = draw(1, -1.4, true, &["marker"])?;
    if !moved.traced {
        assert!(
            moved.image.rgba == base.image.rgba,
            "excluded objects do not cast into either view"
        );
    }
    assert_eq!(
        moved.shadow_passes, base.shadow_passes,
        "moving an excluded object reuses the shadow atlases"
    );
    let uncull = draw(1, -1.4, false, &["marker"])?;
    assert_eq!((uncull.submitted, uncull.layers, uncull.clipped), (7, 5, 0));
    if !uncull.traced {
        assert!(uncull.image.rgba == moved.image.rgba);
    }
    Ok(())
}

#[test]
fn high_resolution_reflections_keep_complete_cubes_during_budgeted_updates_in_both_backends()
-> TestResult {
    use probe_background_ui::ProbeBackgroundDemo;

    const NAME: &str = "examples/puzzle3d/probe_background.xr";
    let source = std::fs::read_to_string(NAME)?;
    let preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, NAME, None)?;
    let dynamic = program.create("ProbeBackgroundDemo")?;
    let mut app = ProbeBackgroundDemo::new();
    app.set_caster(true);
    app.set_show_sky(false);
    dynamic.set("caster", Value::Bool(true))?;
    dynamic.set("show-sky", Value::Bool(false))?;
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
    let expected_large = 2048.min(gpu.device.limits().max_texture_dimension_2d);
    let expected_medium = 512.min(gpu.device.limits().max_texture_dimension_2d);
    let mut render = |size: i64, faces: i64, texels: i64| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing reflection size fixture")?;
        app.set_probe_size(size);
        app.set_face_budget(faces);
        app.set_texel_budget(texels);
        dynamic.set("probe-size", Value::Int(size))?;
        dynamic.set("face-budget", Value::Int(faces))?;
        dynamic.set("texel-budget", Value::Int(texels))?;
        let image = aot.render(&mut gpu)?.to_vec();
        assert!(image.as_slice() == interpreter.render(&mut other_gpu)?);
        let stats = gpu.scene_draw_stats();
        let other = other_gpu.scene_draw_stats();
        assert_eq!(
            stats.reflection_last_face_size,
            other.reflection_last_face_size
        );
        assert_eq!(
            stats.reflection_cubemap_bytes,
            other.reflection_cubemap_bytes
        );
        assert_eq!(
            stats.reflection_size_reductions,
            other.reflection_size_reductions
        );
        assert_eq!(
            stats.reflection_capture_faces,
            other.reflection_capture_faces
        );
        assert!(stats.reflection_cubemap_bytes <= 576 * 1024 * 1024);
        Ok((image, stats))
    };
    let (small, initial) = render(64, 0, 0)?;
    assert_eq!(initial.reflection_cubemap_updates, 2);
    // A dirty viewport takes another ray sample while it still displays
    // the old cube. Give that sample an independent, fully published
    // reference. The budget edit redraws the old size without resizing it.
    let mut reference = if initial.ray_frames == 0 {
        None
    } else {
        let mut fixed = ProbeBackgroundDemo::new();
        fixed.set_caster(true);
        fixed.set_show_sky(false);
        let handle = fixed.as_weak();
        let mut stable = PreviewScene::new(Box::new(fixed));
        let mut ref_gpu = renderer()?;
        Some(
            move |size,
                  faces,
                  texels,
                  sample: xrack_renderer_wgpu::SceneDrawStats|
                  -> TestResult<Vec<u8>> {
                let mut control = handle.upgrade().ok_or("missing probe reference")?;
                control.set_probe_size(size);
                control.set_face_budget(faces);
                control.set_texel_budget(texels);
                let image = stable.render(&mut ref_gpu)?.to_vec();
                let matched = ref_gpu.scene_draw_stats();
                assert_eq!(
                    (sample.ray_frames, sample.ray_history_frames),
                    (matched.ray_frames, matched.ray_history_frames),
                    "reference must reach the same trace sample"
                );
                Ok(image)
            },
        )
    };
    if let Some(control) = &mut reference {
        assert!(small == control(64, 0, 0, initial)?);
    }
    let mut last = initial;
    let mut ready = None;
    for _ in 0..15 {
        let (image, stats) = render(512, 1, 100_000)?;
        assert!(stats.reflection_capture_faces - last.reflection_capture_faces <= 1);
        assert!(stats.reflection_prefilter_texels - last.reflection_prefilter_texels <= 100_000);
        assert_eq!(stats.reflection_last_face_size, expected_medium);
        if stats.reflection_cubemap_updates > initial.reflection_cubemap_updates {
            ready = Some((image, stats));
            break;
        }
        if let Some(control) = &mut reference {
            // Replay cached frames too. A cache hit does not trace a new
            // sample and does not retain next-frame motion history.
            assert!(image == control(64, 1, 100_000, stats)?);
        } else {
            assert!(image == small);
        }
        last = stats;
    }
    let (medium, medium_stats) =
        ready.ok_or("budgeted medium-resolution capture did not publish")?;
    assert_eq!(
        medium_stats.reflection_capture_faces - initial.reflection_capture_faces,
        6
    );
    if expected_medium == 512 {
        assert_eq!(
            medium_stats.reflection_prefilter_texels - initial.reflection_prefilter_texels,
            524_286
        );
        assert!(medium_stats.reflection_cubemap_bytes >= 16 * 1024 * 1024);
    }
    let (warm, cached) = render(512, 1, 100_000)?;
    assert!(warm == medium);
    assert_eq!(
        cached.reflection_capture_faces,
        medium_stats.reflection_capture_faces
    );
    assert_eq!(
        cached.reflection_cubemap_bytes,
        medium_stats.reflection_cubemap_bytes
    );

    let (held, recording) = render(2048, 1, 100_000)?;
    if let Some(control) = &mut reference {
        assert!(medium == control(512, 0, 0, medium_stats)?);
        assert!(warm == control(512, 0, 0, cached)?);
        assert!(held == control(512, 1, 100_000, recording)?);
    } else {
        assert!(held == medium);
    }
    assert_eq!(recording.reflection_last_face_size, expected_large);
    assert_eq!(
        recording.reflection_capture_faces,
        cached.reflection_capture_faces + 1
    );
    assert_eq!(
        recording.reflection_cubemap_updates,
        cached.reflection_cubemap_updates
    );
    if expected_large == 2048 {
        assert!(recording.reflection_cubemap_bytes >= 256 * 1024 * 1024);
    }
    assert_eq!(
        recording.mesh_vertex_bytes_uploaded,
        initial.mesh_vertex_bytes_uploaded
    );
    Ok(())
}

#[test]
fn interleaved_preview_scopes_converge_independently() -> TestResult {
    use xrack_layout::Interaction;

    let mut app = quality_ui::QualityDemo::new();
    app.set_aa_frames(2);
    let first = app.render();
    app.set_yaw(16.0);
    let second = app.render();
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let input = Interaction::default();
    let mut render = |scope, scene: &Node, expected: [u64; 2], pending| -> TestResult {
        gpu.set_scene_observation(scope, false);
        let before = gpu.scene_draw_stats();
        let _ = gpu.snapshot(scene, 480, 300, 1.0, &input)?;
        let after = gpu.scene_draw_stats();
        assert_eq!(
            [
                after.viewport_renders - before.viewport_renders,
                after.progressive_aa_samples - before.progressive_aa_samples,
            ],
            expected
        );
        assert_eq!(gpu.needs_redraw(), pending);
        Ok(())
    };
    for (work, pending) in [
        ([1, 0], true),
        ([1, 1], true),
        ([1, 1], false),
        ([0, 0], false),
    ] {
        render(1, &first, work, pending)?;
        render(2, &second, work, pending)?;
    }
    Ok(())
}

#[test]
fn unmarked_views_follow_the_verified_device_by_default() -> TestResult {
    // Run the application's unmodified automatic policy in a separate
    // process. Other fixtures compare raster output across independent frames.
    if std::env::var_os("XRACK_TEST_DEVICE_POLICY").is_none() {
        let status = std::process::Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "unmarked_views_follow_the_verified_device_by_default",
                "loader_subscene_follows_component_lifetime_and_input_bindings",
                "loader3d_mounts_scene_sources_without_rendering_candidate_controls",
                "content_layers_share_model_buffers_across_views_and_filter_shadows_and_picks",
                "high_resolution_reflections_keep_complete_cubes_during_budgeted_updates_in_both_backends",
                "--test-threads=1",
                "--nocapture",
            ])
            .env("XRACK_TEST_DEVICE_POLICY", "1")
            .env_remove("XRACK_RT_SCENE_ONLY")
            .env_remove("XRACK_RAY_TRACING")
            .env_remove("XRACK_RT_MODE")
            .env_remove("XRACK_RT_EFFECTS")
            .env_remove("XRACK_RT_DEBUG")
            .status()?;
        assert!(status.success());
        return Ok(());
    }

    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let native = gpu
        .device
        .features()
        .contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY);
    let mut preview = PreviewScene::new(Box::new(material_study_ui::MaterialStudy::new()));
    let before = gpu.scene_draw_stats();
    preview.render(&mut gpu)?;
    let after = gpu.scene_draw_stats();
    assert!(after.color_draws > before.color_draws);
    assert_eq!(after.ray_frames - before.ray_frames, u64::from(native));
    Ok(())
}

#[test]
fn path_materials_integrate_emission_transmission_and_history() -> TestResult {
    // The backend is selected before the first device. Keep this experiment
    // isolated from other fixtures, including concurrent Rust test workers.
    if std::env::var_os("XRACK_TEST_PT_CHILD").is_none() {
        let status = std::process::Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "path_materials_integrate_emission_transmission_and_history",
                "--nocapture",
            ])
            .env("XRACK_TEST_PT_CHILD", "1")
            .env_remove("XRACK_RT_SCENE_ONLY")
            .env("XRACK_RAY_TRACING", "compute")
            .env("XRACK_RT_MODE", "path")
            .env("XRACK_PT_BOUNCES", "3")
            .env("XRACK_RT_TEMPORAL", "1")
            .env("XRACK_PT_DENOISE", "1")
            .env("XRACK_RT_DEBUG", "off")
            .env("XRACK_RT_STATS", "1")
            .status()?;
        assert!(status.success());
        return Ok(());
    }
    use material_study_ui::MaterialStudy;
    let app = MaterialStudy::new();
    let weak = app.as_weak();
    let mut preview = PreviewScene::new(Box::new(app));
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut frame = |lamp: bool, glass: f64| -> TestResult<Vec<u8>> {
        let mut ui = weak.upgrade().ok_or("lost study")?;
        ui.set_area_light(lamp);
        ui.set_glass(glass);
        let before = gpu.scene_draw_stats();
        let image = preview.render(&mut gpu)?.to_vec();
        let after = gpu.scene_draw_stats();
        assert_eq!(after.path_frames - before.path_frames, 1);
        assert_eq!(after.path_bounces, 3);
        assert_eq!(after.path_denoised_frames - before.path_denoised_frames, 1);
        assert_eq!(after.path_emitters > before.path_emitters, lamp);
        if let Some(dir) = std::env::var_os("TEST_UNDECLARED_OUTPUTS_DIR") {
            std::fs::write(
                std::path::PathBuf::from(dir).join(format!("pt-{lamp}-{glass}.png")),
                &image,
            )?;
        }
        Ok(xrack_assets::decode_png(&image)?.rgba[..800 * 240 * 4].to_vec())
    };
    let unlit = frame(false, 0.94)?;
    let lit = frame(true, 0.94)?;
    let opaque = frame(true, 0.)?;
    let changed = |a: &[u8], b: &[u8], range: std::ops::Range<usize>| {
        a.chunks_exact(4)
            .zip(b.chunks_exact(4))
            .enumerate()
            .filter(|(i, (x, y))| range.contains(&(i % 800)) && x[0].abs_diff(y[0]) > 4)
            .count()
    };
    assert!(changed(&unlit, &lit, 400..600) > 100);
    assert!(changed(&lit, &opaque, 200..400) > 100);
    let mut previous = opaque;
    let mut deltas = Vec::new();
    for _ in 0..12 {
        let image = frame(true, 0.)?;
        deltas.push(
            image
                .iter()
                .zip(&previous)
                .map(|(a, b)| u64::from(a.abs_diff(*b)))
                .sum::<u64>(),
        );
        previous = image;
    }
    assert!(
        deltas[11] < deltas[0],
        "stationary samples did not converge: {deltas:?}"
    );
    eprintln!("Path successive frame absolute differences: {deltas:?}");
    assert!(gpu.scene_draw_stats().ray_history_frames > 0);
    assert!(gpu.scene_draw_stats().ray_motion_frames > 0);
    Ok(())
}

fn exercise(component: Box<dyn Component>, renderer: &mut Renderer) -> TestResult<Vec<Vec<u8>>> {
    let mut scene = PreviewScene::new(component);
    let mut frames = vec![scene.render(renderer)?.to_vec()];
    let (view, layout) = inspect(&scene)?;
    let Some(xrack_runtime::PropertyRef::SceneObjects(objects)) = view.properties.get("model")
    else {
        return Err("missing prepared scene objects".into());
    };
    for id in ["amber", "exit"] {
        assert!(
            objects
                .iter()
                .any(|object| object.id == id && matches!(object.mesh, Mesh3D::Imported(_)))
        );
    }
    let amber = objects
        .iter()
        .find(|object| object.id == "amber")
        .ok_or("missing amber mesh")?;
    let exit = objects
        .iter()
        .find(|object| object.id == "exit")
        .ok_or("missing exit mesh")?;
    assert!(amber.mesh.tangents().iter().any(|tangent| tangent[3] != 0));
    assert!(
        exit.mesh.tangents().is_empty(),
        "materials without normal maps skip tangent data"
    );
    let original_yaw = view.number("camera-yaw").ok_or("missing camera yaw")?;
    let bounds = layout.bounds;
    assert!(bounds.width > 200.0 && bounds.height > 200.0, "{bounds:?}");

    let contact = PointerContact {
        id: 7,
        primary: true,
        event: Default::default(),
    };
    let first = Point {
        x: bounds.x + 60.0,
        y: bounds.y + 75.0,
    };
    let second = Point {
        x: first.x + 42.0,
        y: first.y - 16.0,
    };
    assert!(scene.press_contact(contact, first, false));
    assert!(scene.move_contact(contact, second));
    assert!(scene.finish_contact(contact, second, false, false));
    frames.push(scene.render(renderer)?.to_vec());
    assert_ne!(frames[0], frames[1]);

    let (view, layout) = inspect(&scene)?;
    let yaw = view
        .number("camera-yaw")
        .ok_or("missing updated camera yaw")?;
    assert_ne!(yaw, original_yaw);
    let bounds = layout.bounds;
    let camera = SceneCamera::new(
        yaw,
        view.number("camera-pitch").ok_or("missing camera pitch")?,
        view.number("camera-distance")
            .ok_or("missing camera distance")?,
        [bounds.width.into(), bounds.height.into()],
    )
    .ok_or("invalid preview camera")?;
    let [x, y, _, w] = camera.clip_position([-1.0, 0.15, 0.0]);
    let amber = Point {
        x: bounds.x + bounds.width * (x / w + 1.0) * 0.5,
        y: bounds.y + bounds.height * (1.0 - y / w) * 0.5,
    };
    assert!(scene.press_contact(contact, amber, false));
    assert!(scene.finish_contact(contact, amber, true, false));
    frames.push(scene.render(renderer)?.to_vec());
    assert_eq!(inspect(&scene)?.0.text("selected-object"), Some("amber"));
    assert_ne!(frames[1], frames[2]);
    Ok(frames)
}

fn exercise_live_model(
    renderer: &mut Renderer,
    fixture: &xrack_interpreter::Program,
) -> TestResult {
    use scene3d_model_ui::SceneModelTest;

    let interpreted = fixture.create("SceneModelTest")?;
    let mut generated = SceneModelTest::new();
    let generated_model = VecModel::from(generated.get_actors());
    generated.bind_model_actors(generated_model.clone());
    let interpreted_model = interpreted.record_model("actors")?;
    interpreted.set("actors", Value::RecordList(interpreted_model.clone()))?;
    assert_eq!(generated.get_hit(), "orb");
    assert_eq!(interpreted.get("hit")?, Value::String("orb".into()));

    let generated_handle = generated.as_weak();
    let mut generated_scene = PreviewScene::new(Box::new(generated));
    let mut interpreted_scene = PreviewScene::new(Box::new(interpreted.clone()));
    let first = generated_scene.render(renderer)?.to_vec();
    assert_eq!(first, interpreted_scene.render(renderer)?);

    let mut generated_orb = generated_model.row(0).ok_or("missing generated row")?;
    generated_orb.x = 6.0;
    let interpreted_orb = interpreted_model
        .model()
        .row(0)
        .ok_or("missing interpreted row")?;
    let interpreted_orb = interpreted_orb
        .with_field(&["x".into()], Value::Float(6.0))
        .ok_or("missing object coordinate")?;
    assert!(generated_model.set_row(0, generated_orb));
    assert!(interpreted_model.model().set_row(0, interpreted_orb));

    let moved = generated_scene.render(renderer)?.to_vec();
    assert_ne!(first, moved);
    assert_eq!(moved, interpreted_scene.render(renderer)?);
    let generated = generated_handle
        .upgrade()
        .ok_or("missing generated component")?;
    assert_eq!(generated.get_hit(), "");
    assert_eq!(interpreted.get("hit")?, Value::String(String::new()));
    Ok(())
}

fn exercise_masked_material(
    renderer: &mut Renderer,
    fixture: &xrack_interpreter::Program,
) -> TestResult {
    use scene3d_model_ui::MaterialScene;

    let aot = MaterialScene::new();
    let interpreted = fixture.create("MaterialScene")?;
    assert_eq!(aot.get_left_hit(), "mask");
    assert_eq!(aot.get_right_hit(), "back");
    assert_eq!(interpreted.get("left-hit")?, Value::String("mask".into()));
    assert_eq!(interpreted.get("right-hit")?, Value::String("back".into()));
    let solid = aot.get_solid_texel();
    let hole = aot.get_transparent_texel();
    assert_eq!(interpreted.get("solid-texel")?, Value::Hit3D(solid.clone()));
    assert_eq!(
        interpreted.get("transparent-texel")?,
        Value::Hit3D(hole.clone())
    );
    assert!(solid.valid && hole.valid);
    assert_eq!(solid.object_id, "mask");
    assert_eq!(hole.object_id, "back");
    assert!(solid.u < 0.5 && (solid.v - 0.5).abs() < 1e-4, "{solid:?}");
    assert!(solid.normal.z > 0.99, "{solid:?}");
    assert!((solid.local_position.x * 4.0 - solid.position.x).abs() < 1e-5);
    assert!(hole.distance > solid.distance);
    assert_eq!(aot.get_world_x(), solid.position.x);
    assert_eq!(aot.get_normal_z(), solid.normal.z);
    let mut aot = PreviewScene::new(Box::new(aot));
    let mut dynamic = PreviewScene::new(Box::new(interpreted));
    let aot_pixels = aot.render(renderer)?.to_vec();
    assert_eq!(aot_pixels, dynamic.render(renderer)?);
    let pixels = xrack_assets::decode_png(&aot_pixels)?;
    let [width, height] = pixels.size.map(|value| value as usize);
    let pixel = |x: usize| {
        let offset = (width * (height / 2) + x * width / 200) * 4;
        &pixels.rgba[offset..offset + 4]
    };
    let left = pixel(78);
    let right = pixel(122);
    assert!(
        u16::from(left[1]) > u16::from(left[0]) + 50,
        "left texture: {left:?}"
    );
    assert!(
        u16::from(right[0]) > u16::from(right[1]) + 50,
        "right cutout: {right:?}"
    );
    Ok(())
}

fn scene_pixel(image: &xrack_assets::Raster, [x, y]: [usize; 2]) -> [u8; 4] {
    let [width, height] = image.size.map(|value| value as usize);
    let offset = (width * (y * height / 200) + x * width / 200) * 4;
    std::array::from_fn(|i| image.rgba[offset + i])
}

fn exercise_blended_material(
    renderer: &mut Renderer,
    fixture: &xrack_interpreter::Program,
) -> TestResult {
    use scene3d_model_ui::BlendedScene;

    for rear in [false, true] {
        let mut generated = BlendedScene::new();
        let interpreted = fixture.create("BlendedScene")?;
        generated.set_rear(rear);
        interpreted.set("rear", Value::Bool(rear))?;
        assert_eq!(generated.get_center_hit(), "glass");
        assert_eq!(generated.get_left_hit(), "occluder");
        assert_eq!(
            interpreted.get("center-hit")?,
            Value::String("glass".into())
        );
        assert_eq!(
            interpreted.get("left-hit")?,
            Value::String("occluder".into())
        );
        let mut generated = PreviewScene::new(Box::new(generated));
        let mut interpreted = PreviewScene::new(Box::new(interpreted));
        let bytes = generated.render(renderer)?.to_vec();
        assert_eq!(bytes, interpreted.render(renderer)?);
        let image = xrack_assets::decode_png(&bytes)?;
        // The layers compose in linear light. Orbiting swaps their depth order.
        let expected = if rear {
            [188, 137, 137, 255]
        } else {
            [137, 188, 137, 255]
        };
        let center = scene_pixel(&image, [100, 100]);
        for (actual, expected) in center.into_iter().zip(expected) {
            assert!(actual.abs_diff(expected) <= 2, "center pixel {center:?}");
        }
        assert_eq!(scene_pixel(&image, [70, 100]), [0, 0, 255, 255]);
        assert_eq!(scene_pixel(&image, [0, 0]), [32, 42, 56, 255]);
    }
    Ok(())
}

fn exercise_material_sides(
    renderer: &mut Renderer,
    fixture: &xrack_interpreter::Program,
) -> TestResult {
    use scene3d_model_ui::SidedScene;

    let mut front_double = [0; 4];
    for rear in [false, true] {
        let mut generated = SidedScene::new();
        let interpreted = fixture.create("SidedScene")?;
        generated.set_rear(rear);
        interpreted.set("rear", Value::Bool(rear))?;
        let right_hit = if rear { "" } else { "panels" };
        assert_eq!(generated.get_left_hit(), "panels");
        assert_eq!(generated.get_right_hit(), right_hit);
        assert_eq!(interpreted.get("left-hit")?, Value::String("panels".into()));
        assert_eq!(
            interpreted.get("right-hit")?,
            Value::String(right_hit.into())
        );
        let mut generated = PreviewScene::new(Box::new(generated));
        let mut interpreted = PreviewScene::new(Box::new(interpreted));
        let bytes = generated.render(renderer)?.to_vec();
        assert_eq!(bytes, interpreted.render(renderer)?);
        let image = xrack_assets::decode_png(&bytes)?;
        let (left, right) = (
            scene_pixel(&image, [69, 100]),
            scene_pixel(&image, [131, 100]),
        );
        if rear {
            for (actual, expected) in left.into_iter().zip(front_double) {
                assert!(
                    actual.abs_diff(expected) <= 1,
                    "back-face normal should face the light: {left:?}"
                );
            }
            assert_eq!(
                right,
                [32, 42, 56, 255],
                "single-sided surface should be culled"
            );
        } else {
            assert!(
                left[0] > 225 && left[1] < 45,
                "mirrored glTF winding should be preserved: {left:?}"
            );
            assert!(
                right[1] > 225 && right[0] < 45,
                "double-sided front lighting: {right:?}"
            );
            front_double = right;
        }
    }
    Ok(())
}

fn exercise_pbr_materials(
    renderer: &mut Renderer,
    fixture: &xrack_interpreter::Program,
) -> TestResult {
    use scene3d_model_ui::PbrScene;

    for lamp in 0..3 {
        let mut generated = PbrScene::new();
        let interpreted = fixture.create("PbrScene")?;
        generated.set_lamp(lamp);
        interpreted.set("lamp", Value::Int(lamp))?;
        let mut generated = PreviewScene::new(Box::new(generated));
        let mut interpreted = PreviewScene::new(Box::new(interpreted));
        let bytes = generated.render(renderer)?.to_vec();
        assert_eq!(bytes, interpreted.render(renderer)?);
        let image = xrack_assets::decode_png(&bytes)?;
        match lamp {
            0 => {
                // The symmetric dielectric panels differ only in sampled roughness.
                let smooth = scene_pixel(&image, [52, 68]);
                let rough = scene_pixel(&image, [148, 68]);
                assert!(
                    u16::from(smooth[0]) > u16::from(rough[0]) + 5,
                    "{smooth:?} vs {rough:?}"
                );
            }
            1 => {
                let metal = scene_pixel(&image, [100, 68]);
                let dielectric = scene_pixel(&image, [148, 68]);
                assert!(
                    u16::from(dielectric[0]) > u16::from(metal[0]) + 15,
                    "{dielectric:?} vs {metal:?}"
                );
            }
            _ => {
                // No direct light. Occlusion attenuates ambient and emission remains visible.
                assert_eq!(scene_pixel(&image, [52, 132]), [0, 0, 0, 255]);
                let partly_occluded = scene_pixel(&image, [100, 132]);
                assert!(
                    (74..=82).contains(&partly_occluded[0]),
                    "{partly_occluded:?}"
                );
                let emissive = scene_pixel(&image, [148, 132]);
                assert!(
                    emissive[0].abs_diff(128) <= 1 && emissive[1..] == [0, 0, 255],
                    "{emissive:?}"
                );
            }
        }
    }
    Ok(())
}

fn exercise_normal_maps(
    renderer: &mut Renderer,
    fixture: &xrack_interpreter::Program,
) -> TestResult {
    use scene3d_model_ui::NormalMapScene;

    for rear in [false, true] {
        let mut aot = NormalMapScene::new();
        let interpreted = fixture.create("NormalMapScene")?;
        aot.set_rear(rear);
        interpreted.set("rear", Value::Bool(rear))?;
        assert_eq!(aot.get_top_hit(), "tiles");
        assert_eq!(interpreted.get("top-hit")?, Value::String("tiles".into()));
        let mut aot = PreviewScene::new(Box::new(aot));
        let mut dynamic = PreviewScene::new(Box::new(interpreted));
        let bytes = aot.render(renderer)?.to_vec();
        assert_eq!(bytes, dynamic.render(renderer)?);
        let image = xrack_assets::decode_png(&bytes)?;
        let mapped = [52, 100, 148].map(|x| scene_pixel(&image, [x, 68])[0]);
        let flat = scene_pixel(&image, [100, 132])[0];
        let mirrored_explicit = scene_pixel(&image, [if rear { 148 } else { 52 }, 132])[0];
        // Both authored and MikkTSpace-generated frames should keep the normal
        // pointed into the light, including in the two mirrored nodes.
        for light in mapped.into_iter().chain([mirrored_explicit]) {
            assert!(
                u16::from(light) > u16::from(flat) + 12,
                "mapped {light}, plain {flat}, rear {rear}"
            );
            assert!(
                light.abs_diff(mapped[1]) <= 6,
                "mapped {mapped:?}, mirrored authored {mirrored_explicit}, rear {rear}"
            );
        }
    }
    Ok(())
}

fn exercise_scene_lights(
    renderer: &mut Renderer,
    fixture: &xrack_interpreter::Program,
) -> TestResult {
    use scene3d_model_ui::LightsScene;

    let aot = LightsScene::new();
    let generated = aot.as_weak();
    let interpreted = fixture.create("LightsScene")?;
    let mut aot = PreviewScene::new(Box::new(aot));
    let mut dynamic = PreviewScene::new(Box::new(interpreted.clone()));
    let mut last_aot: Option<Node> = None;
    let mut last_interpreted: Option<Node> = None;
    let mut frame =
        |mode: i64, distance: f64, range: f64, ambient: f64| -> TestResult<xrack_assets::Raster> {
            let mut app = generated.upgrade().ok_or("missing generated light scene")?;
            app.set_mode(mode);
            app.set_point_distance(distance);
            app.set_point_range(range);
            app.set_ambient(ambient);
            interpreted.set("mode", Value::Int(mode))?;
            interpreted.set("point-distance", Value::Float(distance))?;
            interpreted.set("point-range", Value::Float(range))?;
            interpreted.set("ambient", Value::Float(ambient))?;
            let image = aot.render(renderer)?.to_vec();
            assert_eq!(image, dynamic.render(renderer)?);
            let aot_frame = aot.inspect_frame().ok_or("missing AOT light frame")?.0;
            let interpreter_frame = dynamic
                .inspect_frame()
                .ok_or("missing interpreter light frame")?
                .0;
            for (previous, next) in [
                (&mut last_aot, aot_frame),
                (&mut last_interpreted, interpreter_frame),
            ] {
                if let Some(previous) = previous {
                    assert!(
                        previous.same_frame_inputs(next),
                        "light update should preserve layout inputs"
                    );
                }
                *previous = Some(next.clone());
            }
            Ok(xrack_assets::decode_png(&image)?)
        };

    let off = frame(0, 2.0, 2.6, 0.0)?;
    let directional = frame(1, 2.0, 2.6, 0.0)?;
    let point = frame(2, 2.0, 2.6, 0.0)?;
    let spot = frame(3, 2.0, 2.6, 0.0)?;
    let combined = frame(4, 2.0, 2.6, 0.0)?;
    let left = [61, 100];
    let spot_center = [139, 100];
    let spot_edge = [154, 100];
    let spot_outside = [174, 100];
    assert_eq!(
        scene_pixel(&off, left),
        [0, 0, 0, 255],
        "explicit empty light list"
    );
    assert!(scene_pixel(&directional, left)[0] > 80);
    assert!(scene_pixel(&point, left)[1] > 90);
    assert_eq!(scene_pixel(&point, spot_center)[1], 0, "point range cutoff");
    let bright = scene_pixel(&spot, spot_center)[2];
    let edge = scene_pixel(&spot, spot_edge)[2];
    assert!(
        bright > 100 && edge > 35 && u16::from(edge) + 12 < u16::from(bright),
        "spot core {bright}, fade {edge}"
    );
    assert_eq!(scene_pixel(&spot, spot_outside)[2], 0, "spot cone cutoff");
    for position in [left, spot_center, spot_edge] {
        let colors = [
            scene_pixel(&directional, position)[0],
            scene_pixel(&point, position)[1],
            scene_pixel(&spot, position)[2],
        ];
        let combined = scene_pixel(&combined, position);
        assert!(
            colors
                .into_iter()
                .zip(combined)
                .all(|(a, b)| a.abs_diff(b) <= 1),
            "{combined:?}"
        );
    }
    let near = scene_pixel(&frame(2, 2.0, 0.0, 0.0)?, left)[1];
    let far = scene_pixel(&frame(2, 4.0, 0.0, 0.0)?, left)[1];
    let green = |channel| {
        xrack_runtime::scene3d::linear_color(xrack_runtime::Color((u32::from(channel) << 16) | 255))
            [1]
    };
    assert!(
        (green(far) / green(near) - 0.25).abs() < 0.025,
        "inverse-square light: {near} → {far}"
    );
    let ambient = scene_pixel(&frame(0, 2.0, 0.0, 1.0)?, left);
    assert!(
        ambient[0] > 20 && ambient[1] > ambient[0] + 30 && ambient[1] == ambient[2],
        "{ambient:?}"
    );
    Ok(())
}

fn exercise_shadows(renderer: &mut Renderer, fixture: &xrack_interpreter::Program) -> TestResult {
    use scene3d_model_ui::ShadowScene;

    let generated = ShadowScene::new();
    let weak = generated.as_weak();
    let interpreted = fixture.create("ShadowScene")?;
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut dynamic = PreviewScene::new(Box::new(interpreted.clone()));
    let mut frame =
        |enabled: bool, mode: i64, orbit: f64| -> TestResult<(xrack_assets::Raster, u64)> {
            let mut aot_instance = weak.upgrade().ok_or("missing generated shadow scene")?;
            aot_instance.set_enabled(enabled);
            aot_instance.set_mode(mode);
            aot_instance.set_orbit(orbit);
            interpreted.set("enabled", Value::Bool(enabled))?;
            interpreted.set("mode", Value::Int(mode))?;
            interpreted.set("orbit", Value::Float(orbit))?;
            let image = aot.render(renderer)?.to_vec();
            assert_eq!(image, dynamic.render(renderer)?, "shadow mode {mode}");
            Ok((
                xrack_assets::decode_png(&image)?,
                renderer.scene_shadow_passes(),
            ))
        };

    let midpoint = [100, 100];
    let (without, before) = frame(false, 0, 0.0)?;
    let (with, baked) = frame(true, 0, 0.0)?;
    assert_eq!(
        baked,
        before + 1,
        "the same scene reuses its map across hosts"
    );
    let lit = scene_pixel(&without, midpoint)[0];
    let occluded = scene_pixel(&with, midpoint)[0];
    assert!(
        lit > 140 && occluded < 80,
        "directional: {lit} → {occluded}"
    );
    assert_eq!(
        scene_pixel(&without, [132, 100]),
        scene_pixel(&with, [132, 100])
    );
    let (orbited, after_orbit) = frame(true, 0, 20.0)?;
    assert_eq!(after_orbit, baked);
    assert_ne!(orbited.rgba, with.rgba);

    for mode in [2, 3, 4] {
        let (disabled, _) = frame(true, mode, 0.0)?;
        assert_eq!(scene_pixel(&disabled, midpoint)[0], lit, "mode {mode}");
    }
    let (spot_lit, before_spot) = frame(false, 5, 0.0)?;
    let (spot_shadow, after_spot) = frame(true, 5, 0.0)?;
    assert_eq!(after_spot, before_spot + 1);
    let lit = scene_pixel(&spot_lit, midpoint)[0];
    let occluded = scene_pixel(&spot_shadow, midpoint)[0];
    assert!(lit > 140 && occluded < 80, "spot: {lit} → {occluded}");

    let (mask_lit, _) = frame(false, 6, 0.0)?;
    let (mask_shadow, _) = frame(true, 6, 0.0)?;
    let left = [86, 100];
    let right = [113, 100];
    assert!(scene_pixel(&mask_lit, left)[0] > 140);
    assert!(
        scene_pixel(&mask_shadow, left)[0] < 80,
        "masked solid texels cast shadows"
    );
    assert_eq!(
        scene_pixel(&mask_lit, right),
        scene_pixel(&mask_shadow, right)
    );

    let (blend_unshadowed, before_blend) = frame(false, 7, 0.0)?;
    let (blend_shadowed, after_blend) = frame(true, 7, 0.0)?;
    assert_eq!(blend_unshadowed.rgba, blend_shadowed.rgba);
    assert_eq!(before_blend, after_blend);

    let (_, before_layers) = frame(false, 8, 0.0)?;
    let (both, after_layers) = frame(true, 8, 0.0)?;
    assert_eq!(after_layers, before_layers + 2);
    assert!(scene_pixel(&both, midpoint)[1] < 80);
    let (one, _) = frame(true, 11, 0.0)?;
    let center = scene_pixel(&one, midpoint);
    assert!(center[0] < 80 && center[1] > 140, "{center:?}");

    let (_, before_relight) = frame(true, 0, 0.0)?;
    let (_, relit) = frame(true, 9, 0.0)?;
    assert_eq!(relit, before_relight, "intensity does not invalidate depth");
    let (moved, after_move) = frame(true, 10, 0.0)?;
    assert_eq!(after_move, relit + 1);
    assert!(scene_pixel(&moved, midpoint)[0] > 140);
    let (unshadowed_point, point_before) = frame(false, 12, 0.0)?;
    let (shadowed_point, point_after) = frame(true, 12, 0.0)?;
    assert_eq!(
        point_after,
        point_before + 2,
        "only the two faces intersecting the caster"
    );
    // These rays hit opposite faces at the +X/-Z seam.
    for pixel in [[97, 100], [102, 100]] {
        let lit = scene_pixel(&unshadowed_point, pixel)[0];
        let shadow = scene_pixel(&shadowed_point, pixel)[0];
        assert!(
            lit > 140 && shadow < 80,
            "cube seam at {pixel:?}: {lit} → {shadow}"
        );
    }
    let (_, point_orbit) = frame(true, 12, 20.0)?;
    assert_eq!(point_orbit, point_after);
    let (_, point_relight) = frame(true, 15, 0.0)?;
    assert_eq!(point_relight, point_after);
    let (point_moved, point_refit) = frame(true, 13, 0.0)?;
    assert_eq!(
        point_refit,
        point_after + 1,
        "moved light sees the caster in one face"
    );
    assert_ne!(point_moved.rgba, shadowed_point.rgba);

    let (short_range, short_passes) = frame(true, 14, 0.0)?;
    let (short_baseline, short_baseline_passes) = frame(false, 14, 0.0)?;
    assert_eq!(short_passes, point_refit);
    assert_eq!(short_passes, short_baseline_passes);
    assert_eq!(short_range.rgba, short_baseline.rgba);
    let (disabled, _) = frame(true, 16, 0.0)?;
    assert_eq!(disabled.rgba, unshadowed_point.rgba);
    Ok(())
}

fn exercise_point_shadow_faces(
    renderer: &mut Renderer,
    fixture: &xrack_interpreter::Program,
) -> TestResult {
    use scene3d_model_ui::PointShadows;

    let generated = PointShadows::new();
    let weak = generated.as_weak();
    let interpreted = fixture.create("PointShadows")?;
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut dynamic = PreviewScene::new(Box::new(interpreted.clone()));
    for (face, axis) in ["+X", "-X", "+Y", "-Y", "+Z", "-Z"].into_iter().enumerate() {
        let mut generated = weak.upgrade().ok_or("missing point shadow scene")?;
        generated.set_face(face as i64);
        interpreted.set("face", Value::Int(face as i64))?;
        let passes = renderer.scene_shadow_passes();
        let mut pixels = [0; 2];
        for (index, enabled) in [false, true].into_iter().enumerate() {
            generated.set_enabled(enabled);
            interpreted.set("enabled", Value::Bool(enabled))?;
            let image = aot.render(renderer)?.to_vec();
            assert_eq!(image, dynamic.render(renderer)?, "point shadow {axis}");
            let image = xrack_assets::decode_png(&image)?;
            pixels[index] = scene_pixel(&image, [100, 100])[0];
            assert_eq!(
                renderer.scene_shadow_passes(),
                passes + index as u64,
                "{axis}"
            );
        }
        assert!(
            pixels[0] > 140 && pixels[1] < 80,
            "point shadow {axis}: {pixels:?}"
        );
    }
    Ok(())
}

fn exercise_directional_cascades(
    renderer: &mut Renderer,
    fixture: &xrack_interpreter::Program,
) -> TestResult {
    use scene3d_model_ui::CascadeScene;

    let generated = CascadeScene::new();
    let weak = generated.as_weak();
    let interpreted = fixture.create("CascadeScene")?;
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut dynamic = PreviewScene::new(Box::new(interpreted.clone()));
    let mut previous = None;
    let mut frame =
        |enable, distance, orbit, punctual| -> TestResult<(xrack_assets::Raster, u64)> {
            let mut generated = weak.upgrade().ok_or("missing cascade scene")?;
            generated.set_enabled(enable);
            generated.set_coverage(distance);
            generated.set_orbit(orbit);
            generated.set_punctual_on(punctual);
            interpreted.set("enabled", Value::Bool(enable))?;
            interpreted.set("coverage", Value::Float(distance))?;
            interpreted.set("orbit", Value::Float(orbit))?;
            interpreted.set("punctual-on", Value::Bool(punctual))?;
            let image = aot.render(renderer)?.to_vec();
            assert!(
                image == dynamic.render(renderer)?,
                "cascade AOT/interpret mismatch at yaw {orbit}"
            );
            let config = (enable, distance, punctual);
            let aot_node = aot.inspect_frame().ok_or("missing AOT frame")?.0;
            let dynamic_node = dynamic
                .inspect_frame()
                .ok_or("missing interpreter frame")?
                .0;
            if let Some((last, last_aot, last_dynamic)) = previous.as_ref()
                && *last == config
            {
                assert!(aot_node.same_frame_inputs(last_aot));
                assert!(dynamic_node.same_frame_inputs(last_dynamic));
            }
            previous = Some((config, aot_node.clone(), dynamic_node.clone()));
            Ok((
                xrack_assets::decode_png(&image)?,
                renderer.scene_shadow_passes(),
            ))
        };

    let near = [60, 100];
    let far = [140, 100];
    let (lit, before) = frame(false, 30.0, 0.0, false)?;
    let (shadows, baked) = frame(true, 30.0, 0.0, false)?;
    assert!((2..=3).contains(&(baked - before)), "populated cascades");
    for pixel in [near, far] {
        let (bright, dark) = (scene_pixel(&lit, pixel)[0], scene_pixel(&shadows, pixel)[0]);
        assert!(
            bright > 140 && dark < 80,
            "cascade at {pixel:?}: {bright} → {dark}"
        );
    }

    let (_, stable) = frame(true, 30.0, 0.0001, false)?;
    assert_eq!(
        stable, baked,
        "a sub-texel orbit should preserve the shadow maps"
    );
    let (_, moved) = frame(true, 30.0, 8.0, false)?;
    assert!((1..=3).contains(&(moved - stable)));
    let (_, mixed) = frame(true, 30.0, 0.0, true)?;
    assert!(
        mixed - moved >= baked - before + 2,
        "the point and spot maps must exist"
    );
    let (_, mixed_moved) = frame(true, 30.0, 8.0, true)?;
    assert_eq!(
        mixed_moved - mixed,
        moved - stable,
        "camera must leave the point and spot maps resident"
    );

    let (short, _) = frame(true, 12.0, 0.0, false)?;
    assert!(scene_pixel(&short, near)[0] < 80);
    assert_eq!(scene_pixel(&short, far), scene_pixel(&lit, far));
    let (blend, _) = frame(true, 17.65, 0.0, false)?;
    assert!(
        scene_pixel(&blend, near)[0] < 80,
        "the shadow must survive the split overlap"
    );
    Ok(())
}

fn exercise_environment(
    renderer: &mut Renderer,
    fixture: &xrack_interpreter::Program,
) -> TestResult {
    use scene3d_model_ui::EnvironmentScene;

    #[derive(Clone, Copy)]
    struct Frame {
        enabled: bool,
        sky: bool,
        geometry: bool,
        yaw: f64,
        camera: f64,
        exposure: f64,
        intensity: f64,
    }

    let settings = Frame {
        enabled: true,
        sky: true,
        geometry: true,
        yaw: 0.0,
        camera: 0.0,
        exposure: 1.0,
        intensity: 1.0,
    };
    let app = EnvironmentScene::new();
    let weak = app.as_weak();
    let dynamic = fixture.create("EnvironmentScene")?;
    let mut generated = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut frame = |state: Frame| -> TestResult<(xrack_assets::Raster, u64)> {
        let mut app = weak
            .upgrade()
            .ok_or("missing generated environment scene")?;
        app.set_enabled(state.enabled);
        app.set_sky(state.sky);
        app.set_geometry(state.geometry);
        app.set_camera(state.camera);
        app.set_yaw(state.yaw);
        app.set_exposure(state.exposure);
        app.set_intensity(state.intensity);
        for (name, value) in [
            ("enabled", Value::Bool(state.enabled)),
            ("sky", Value::Bool(state.sky)),
            ("geometry", Value::Bool(state.geometry)),
            ("camera", Value::Float(state.camera)),
            ("yaw", Value::Float(state.yaw)),
            ("exposure", Value::Float(state.exposure)),
            ("intensity", Value::Float(state.intensity)),
        ] {
            dynamic.set(name, value)?;
        }
        let image = generated.render(renderer)?.to_vec();
        assert!(
            image == interpreted.render(renderer)?,
            "environment AOT/interpreter pixels disagree"
        );
        Ok((
            xrack_assets::decode_png(&image)?,
            renderer.scene_environment_uploads(),
        ))
    };

    let sharp = [62, 73];
    let rough = [138, 73];
    let diffuse = [100, 133];
    let sky = [100, 8];
    let (off, initial_uploads) = frame(Frame {
        enabled: false,
        ..settings
    })?;
    assert_eq!(scene_pixel(&off, diffuse), [0, 0, 0, 255]);
    let (lit, uploads) = frame(settings)?;
    // The interpreted puzzle and fixture use the same source probe.
    // Only the independently embedded AOT probe needs a new upload here.
    assert_eq!(uploads, initial_uploads + 1);
    let warm = scene_pixel(&lit, sharp);
    let broad = scene_pixel(&lit, rough);
    assert!(
        warm[0] > 155 && u16::from(warm[0]) > u16::from(warm[2]) + 50,
        "smooth reflected key: {warm:?}"
    );
    assert!(
        u16::from(warm[0]) > u16::from(broad[0]) + 25,
        "prefiltered roughness: {warm:?} > {broad:?}"
    );
    assert!(scene_pixel(&lit, diffuse)[0] > 50, "diffuse irradiance");
    let sky_pixel = scene_pixel(&lit, sky);
    assert!(
        u16::from(sky_pixel[2]) > u16::from(sky_pixel[0]) + 50,
        "sky at -Z: {sky_pixel:?}"
    );

    let (rotated, after_rotation) = frame(Frame {
        yaw: 180.0,
        ..settings
    })?;
    assert_eq!(after_rotation, uploads);
    let cool = scene_pixel(&rotated, sharp);
    assert!(
        u16::from(cool[2]) > u16::from(cool[0]) + 45,
        "rotated reflection: {cool:?}"
    );
    let (lower_exposure, after_exposure) = frame(Frame {
        exposure: 0.3,
        ..settings
    })?;
    assert_eq!(after_exposure, uploads);
    assert!(u16::from(scene_pixel(&lower_exposure, sky)[2]) + 15 < u16::from(sky_pixel[2]));
    let (no_sky, after_sky) = frame(Frame {
        sky: false,
        ..settings
    })?;
    assert_eq!(scene_pixel(&no_sky, sharp), warm);
    assert_eq!(after_sky, uploads);
    assert!(scene_pixel(&no_sky, sky)[2] < 20);
    let (sky_only, after_model) = frame(Frame {
        geometry: false,
        ..settings
    })?;
    assert_eq!(scene_pixel(&sky_only, sky), sky_pixel);
    assert_eq!(after_model, uploads);
    let (_, after_orbit) = frame(Frame {
        camera: 10.0,
        ..settings
    })?;
    assert_eq!(after_orbit, uploads);
    let (zero_probe, after_fade) = frame(Frame {
        intensity: 0.0,
        ..settings
    })?;
    assert_eq!(scene_pixel(&zero_probe, diffuse), [0, 0, 0, 255]);
    assert_eq!(after_fade, uploads);
    Ok(())
}

fn exercise_hierarchy(renderer: &mut Renderer, fixture: &xrack_interpreter::Program) -> TestResult {
    use scene3d_model_ui::HierarchyScene;
    use xrack_runtime::scene3d::{Ray3D, raycast};

    let app = HierarchyScene::new();
    let weak = app.as_weak();
    let instance = fixture.create("HierarchyScene")?;
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(instance.clone()));
    let mut previous_nodes = None;
    let mut frame =
        |mode, shift, orbit, expected: &str| -> TestResult<(xrack_assets::Raster, u64, u64)> {
            let mut app = weak.upgrade().ok_or("missing hierarchy scene")?;
            app.set_mode(mode);
            app.set_shift(shift);
            app.set_orbit(orbit);
            instance.set("mode", Value::Int(mode))?;
            instance.set("shift", Value::Float(shift))?;
            instance.set("orbit", Value::Float(orbit))?;
            assert_eq!(app.get_hit(), expected);
            assert_eq!(instance.get("hit")?, Value::String(expected.into()));
            let aot_pixels = aot.render(renderer)?.to_vec();
            assert!(
                aot_pixels == interpreted.render(renderer)?,
                "hierarchy AOT/interpreter differ"
            );
            let (aot_node, _, _) = aot.inspect_frame().ok_or("missing AOT hierarchy frame")?;
            let (runtime_node, layout, _) = interpreted
                .inspect_frame()
                .ok_or("missing interpreter hierarchy frame")?;
            if let Some((previous_aot, previous_runtime)) = &previous_nodes {
                assert!(
                    aot_node.same_frame_inputs(previous_aot),
                    "model updates must keep layout inputs"
                );
                assert!(runtime_node.same_frame_inputs(previous_runtime));
            }
            previous_nodes = Some((aot_node.clone(), runtime_node.clone()));
            let (view, _) = viewport(runtime_node, layout).ok_or("missing SceneView3D")?;
            let Some(xrack_runtime::PropertyRef::SceneObjects(objects)) =
                view.properties.get("model")
            else {
                return Err("missing prepared model".into());
            };
            assert_eq!(objects.len(), if mode == 0 { 2 } else { 1 });
            assert!(
                objects
                    .iter()
                    .all(|object| matches!(object.id.as_str(), "target" | "rear"))
            );
            if mode == 0 {
                let target = &objects[0];
                assert_eq!(target.id, "target");
                let rows = target.transform_rows();
                assert!(
                    (rows[0][3] - shift as f32).abs() < 0.000_01,
                    "parent-space pivot"
                );
                let ray =
                    Ray3D::new([shift as f32, 0.0, 8.0], [0.0, 0.0, -1.0]).ok_or("valid ray")?;
                let hit = raycast(objects, ray, 16.0).ok_or("missing transformed surface")?;
                assert_eq!(hit.object_id, "target");
                assert!((hit.distance - (8.0 - 0.5_f32.sqrt() * 0.5)).abs() < 0.0001);
                for (actual, expected) in hit.normal.into_iter().zip([0.4472136, 0.0, 0.8944272]) {
                    assert!(
                        (actual - expected).abs() < 0.0001,
                        "incorrect affine normal"
                    );
                }
            }
            Ok((
                xrack_assets::decode_png(&aot_pixels)?,
                renderer.scene_instance_uploads(),
                renderer.scene_shadow_passes(),
            ))
        };

    let (visible, uploaded, shadow_passes) = frame(0, 0.0, 0.0, "target")?;
    let center = [100, 100];
    let lit = scene_pixel(&visible, center);
    assert!(
        (138..=154).contains(&lit[0]),
        "inverse-transpose lighting: {lit:?}"
    );
    let (_, orbited, _) = frame(0, 0.0, 14.0, "target")?;
    assert_eq!(orbited, uploaded, "orbit must preserve the instance buffer");

    let (moved, after_move, moved_shadows) = frame(0, 1.6, 0.0, "rear")?;
    assert_eq!(
        after_move,
        uploaded + 1,
        "both backends reuse the changed instance set"
    );
    assert!(moved_shadows > shadow_passes);
    assert!(scene_pixel(&moved, center)[2] > 90);
    assert!(scene_pixel(&moved, [148, 100])[0] > 100);
    for mode in 1..=4 {
        let (hidden, _, passes) = frame(mode, 0.0, 0.0, "rear")?;
        assert!(scene_pixel(&hidden, center)[2] > 90);
        assert_eq!(
            passes, moved_shadows,
            "hidden or invalid branches cast no shadows"
        );
    }
    Ok(())
}

fn exercise_named_cameras(
    renderer: &mut Renderer,
    fixture: &xrack_interpreter::Program,
) -> TestResult {
    use scene3d_model_ui::CameraScene;
    use xrack_runtime::{Length, Point3D, ProjectedPoint3D};

    let original = Point3D::new(0.65, 0.35, 0.0);
    let assert_world = |point: Point3D| {
        assert!((point.x - original.x).abs() < 2e-5, "{point:?}");
        assert!((point.y - original.y).abs() < 2e-5, "{point:?}");
        assert!((point.z - original.z).abs() < 2e-5, "{point:?}");
    };
    #[derive(Clone, Copy)]
    struct View<'a> {
        camera: &'a str,
        x: f64,
        yaw: f64,
        target_x: f64,
        target_visible: bool,
        visible: bool,
        near: f64,
        far: f64,
        fov: f64,
        width: f64,
        shadows: bool,
    }
    let defaults = View {
        camera: "perspective",
        x: 0.0,
        yaw: 0.0,
        target_x: 0.0,
        target_visible: true,
        visible: true,
        near: 0.1,
        far: 40.0,
        fov: 45.0,
        width: 200.0,
        shadows: false,
    };
    let generated = CameraScene::new();
    let weak = generated.as_weak();
    let dynamic = fixture.create("CameraScene")?;
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut previous = None;
    let mut frame =
        |view: View<'_>, [center, edge]: [&str; 2]| -> TestResult<(xrack_assets::Raster, u64)> {
            let mut generated = weak.upgrade().ok_or("missing generated camera scene")?;
            generated.set_active(view.camera.into());
            generated.set_rig_x(view.x);
            generated.set_rig_yaw(view.yaw);
            generated.set_target_x(view.target_x);
            generated.set_target_visible(view.target_visible);
            generated.set_rig_visible(view.visible);
            generated.set_near(view.near);
            generated.set_far(view.far);
            generated.set_fov(view.fov);
            generated.set_view_width(Length(view.width));
            generated.set_shadows(view.shadows);
            for (name, value) in [
                ("active", Value::String(view.camera.into())),
                ("rig-x", Value::Float(view.x)),
                ("rig-yaw", Value::Float(view.yaw)),
                ("target-x", Value::Float(view.target_x)),
                ("target-visible", Value::Bool(view.target_visible)),
                ("rig-visible", Value::Bool(view.visible)),
                ("near", Value::Float(view.near)),
                ("far", Value::Float(view.far)),
                ("fov", Value::Float(view.fov)),
                ("view-width", Value::Length(Length(view.width))),
                ("shadows", Value::Bool(view.shadows)),
            ] {
                dynamic.set(name, value)?;
            }
            assert_eq!(generated.get_center_hit(), center);
            assert_eq!(generated.get_edge_hit(), edge);
            assert_eq!(dynamic.get("center-hit")?, Value::String(center.into()));
            assert_eq!(dynamic.get("edge-hit")?, Value::String(edge.into()));
            let hit = generated.get_camera_contact();
            assert_eq!(hit.object_id, center);
            assert_eq!(hit.valid, !center.is_empty());
            assert_eq!(dynamic.get("camera-contact")?, Value::Hit3D(hit));
            let ray = generated.get_ray_contact();
            assert!(ray.valid);
            assert_eq!(ray.object_id, "front");
            assert!((ray.distance - 7.9).abs() < 1e-5);
            assert!(ray.normal.z > 0.99);
            assert_eq!(dynamic.get("ray-contact")?, Value::Hit3D(ray));
            let projected = generated.get_projected();
            let restored = generated.get_restored();
            assert_eq!(
                dynamic.get("projected")?,
                Value::ProjectedPoint3D(projected)
            );
            assert_eq!(dynamic.get("restored")?, Value::Point3D(restored));
            assert_eq!(generated.get_screen_x(), projected.point.x);
            assert_eq!(dynamic.get("screen-x")?, Value::Length(projected.point.x));
            let orbit = generated.get_orbit_project();
            assert_eq!(
                dynamic.get("orbit-project")?,
                Value::ProjectedPoint3D(orbit)
            );
            assert_eq!(
                dynamic.get("orbit-unproject")?,
                Value::Point3D(generated.get_orbit_unproject())
            );
            assert_world(generated.get_orbit_unproject());

            if !view.visible || view.camera == "gone" || view.near >= view.far {
                assert_eq!(projected, ProjectedPoint3D::default());
                assert_eq!(restored, Point3D::new(-7.0, -11.0, -13.0));
            } else {
                assert!(projected.valid, "{projected:?}");
                assert_world(restored);
            }
            if view.near == 9.0 {
                assert!(
                    !projected.inside && projected.valid,
                    "behind near plane: {projected:?}"
                );
            }

            let image = aot.render(renderer)?.to_vec();
            assert!(
                image == interpreted.render(renderer)?,
                "camera AOT/interpreter mismatch"
            );
            let aot_node = aot.inspect_frame().ok_or("missing AOT camera frame")?.0;
            let interpreter_node = interpreted
                .inspect_frame()
                .ok_or("missing interpreter camera frame")?
                .0;
            if let Some((width, old_aot, old_interpreter)) = previous.as_ref()
                && *width == view.width
            {
                assert!(aot_node.same_frame_inputs(old_aot));
                assert!(interpreter_node.same_frame_inputs(old_interpreter));
            }
            previous = Some((view.width, aot_node.clone(), interpreter_node.clone()));
            Ok((
                xrack_assets::decode_png(&image)?,
                renderer.scene_instance_uploads(),
            ))
        };
    let (perspective, uploads) = frame(defaults, ["front", "front"])?;
    assert!(scene_pixel(&perspective, [124, 100])[0] > 180);
    let base = weak
        .upgrade()
        .ok_or("missing generated camera scene")?
        .get_projected();
    assert!(base.valid && base.inside);
    assert_eq!(base.depth, 8.0);
    let focal = 100.0 / (22.5_f64.to_radians().tan() * 8.0);
    assert!((base.point.x.0 - (100.0 + focal * 0.65)).abs() < 0.0001);
    assert!((base.point.y.0 - (100.0 - focal * 0.35)).abs() < 0.0001);
    assert!(
        scene_pixel(
            &perspective,
            [base.point.x.0 as usize, base.point.y.0 as usize]
        )[0] > 180
    );
    let (ortho, reused) = frame(
        View {
            camera: "map",
            ..defaults
        },
        ["front", ""],
    )?;
    assert_eq!(reused, uploads);
    assert_eq!(scene_pixel(&ortho, [124, 100]), [8, 9, 10, 255]);
    let (wide_fov, _) = frame(
        View {
            fov: 60.0,
            ..defaults
        },
        ["front", ""],
    )?;
    assert_eq!(scene_pixel(&wide_fov, [124, 100]), [8, 9, 10, 255]);
    let (clipped_near, _) = frame(
        View {
            near: 9.0,
            ..defaults
        },
        ["rear", ""],
    )?;
    assert!(scene_pixel(&clipped_near, [100, 100])[2] > 180);
    let (shadowed, _) = frame(
        View {
            camera: "map",
            near: 9.0,
            shadows: true,
            ..defaults
        },
        ["rear", ""],
    )?;
    assert!(
        (60..140).contains(&scene_pixel(&shadowed, [100, 100])[2]),
        "orthographic cascade must retain the camera-clipped caster"
    );
    let (clipped_both, _) = frame(
        View {
            near: 9.0,
            far: 11.0,
            ..defaults
        },
        ["", ""],
    )?;
    assert_eq!(scene_pixel(&clipped_both, [100, 100]), [8, 9, 10, 255]);

    let (moved, reuse_after_motion) = frame(View { x: 2.5, ..defaults }, ["side", ""])?;
    assert_eq!(reuse_after_motion, uploads);
    assert!(scene_pixel(&moved, [100, 100])[1] > 180);
    let (turned, _) = frame(
        View {
            yaw: 90.0,
            ..defaults
        },
        ["side", ""],
    )?;
    assert!(scene_pixel(&turned, [100, 100])[1] > 70);
    let (angled, _) = frame(
        View {
            camera: "angled",
            ..defaults
        },
        ["front", ""],
    )?;
    assert!(
        scene_pixel(&angled, [100, 100])[0] > 180,
        "camera basis must ignore inherited scaling"
    );
    let (wide, _) = frame(
        View {
            width: 300.0,
            ..defaults
        },
        ["front", ""],
    )?;
    assert_eq!(wide.size, [300, 200]);
    assert_eq!(scene_pixel(&wide, [124, 100]), [8, 9, 10, 255]);

    for view in [
        View {
            visible: false,
            ..defaults
        },
        View {
            camera: "gone",
            ..defaults
        },
        View {
            near: 3.0,
            far: 2.0,
            ..defaults
        },
    ] {
        let (blank, after) = frame(view, ["", ""])?;
        assert_eq!(after, uploads);
        assert_eq!(scene_pixel(&blank, [100, 100]), [8, 9, 10, 255]);
    }
    let (tracked, after_tracking) = frame(
        View {
            camera: "follow",
            target_x: 2.5,
            ..defaults
        },
        ["side", ""],
    )?;
    assert_eq!(after_tracking, uploads);
    assert!(scene_pixel(&tracked, [100, 100])[1] > 180);
    let (missing, _) = frame(
        View {
            camera: "follow",
            target_x: 2.5,
            target_visible: false,
            ..defaults
        },
        ["front", "front"],
    )?;
    assert_eq!(missing.rgba, perspective.rgba);
    let (pole, _) = frame(
        View {
            camera: "pole",
            ..defaults
        },
        ["front", ""],
    )?;
    assert!(
        scene_pixel(&pole, [100, 100])[0] > 60,
        "vertical look-at must have a valid basis"
    );
    Ok(())
}

fn exercise_mounted_lights(
    renderer: &mut Renderer,
    fixture: &xrack_interpreter::Program,
) -> TestResult {
    use scene3d_model_ui::MountedLightScene;
    use xrack_runtime::scene3d::SceneLightSource;

    #[derive(Clone, Copy)]
    struct Frame<'a> {
        mode: i64,
        x: f64,
        yaw: f64,
        parent: &'a str,
        root_visible: bool,
        visible: bool,
        shadows: bool,
    }
    let defaults = Frame {
        mode: 0,
        x: 0.0,
        yaw: 0.0,
        parent: "joint",
        root_visible: true,
        visible: true,
        shadows: false,
    };
    let generated = MountedLightScene::new();
    let weak = generated.as_weak();
    let dynamic = fixture.create("MountedLightScene")?;
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut previous = None;
    let mut frame =
        |state: Frame<'_>| -> TestResult<(xrack_assets::Raster, Vec<SceneLightSource>, u64, u64)> {
            let mut generated = weak.upgrade().ok_or("missing mounted light scene")?;
            generated.set_mode(state.mode);
            generated.set_mount_x(state.x);
            generated.set_mount_yaw(state.yaw);
            generated.set_parent_id(state.parent.into());
            generated.set_root_visible(state.root_visible);
            generated.set_light_visible(state.visible);
            generated.set_shadows(state.shadows);
            for (name, value) in [
                ("mode", Value::Int(state.mode)),
                ("mount-x", Value::Float(state.x)),
                ("mount-yaw", Value::Float(state.yaw)),
                ("parent-id", Value::String(state.parent.into())),
                ("root-visible", Value::Bool(state.root_visible)),
                ("light-visible", Value::Bool(state.visible)),
                ("shadows", Value::Bool(state.shadows)),
            ] {
                dynamic.set(name, value)?;
            }
            let image = aot.render(renderer)?.to_vec();
            assert!(
                image == interpreted.render(renderer)?,
                "mounted light AOT/interpreter pixels differ"
            );
            let node = aot.inspect_frame().ok_or("missing mounted viewport")?.0;
            if let Some(old) = &previous {
                assert!(node.same_frame_inputs(old));
            }
            previous = Some(node.clone());
            let (node, _) = inspect(&interpreted)?;
            let (
                Some(xrack_runtime::PropertyRef::SceneObjects(model)),
                Some(xrack_runtime::PropertyRef::SceneLights(lights)),
            ) = (node.properties.get("model"), node.properties.get("lights"))
            else {
                return Err("missing prepared scene".into());
            };
            let sources = lights
                .resolve(Some(model))
                .iter()
                .map(|light| light.source)
                .collect();
            Ok((
                xrack_assets::decode_png(&image)?,
                sources,
                renderer.scene_shadow_passes(),
                renderer.scene_instance_uploads(),
            ))
        };

    let center = [100, 100];
    let left = [70, 100];
    let right = [130, 100];
    let (directional, _, _, initial_uploads) = frame(defaults)?;
    assert!(scene_pixel(&directional, center)[0] > 180);
    let (turned, lights, _, _) = frame(Frame {
        yaw: 45.0,
        ..defaults
    })?;
    assert!(scene_pixel(&turned, center)[0] > 160);
    let [SceneLightSource::Directional { toward_light }] = lights.as_slice() else {
        return Err("missing mounted direction".into());
    };
    assert!((toward_light[0] - 0.5_f32.sqrt()).abs() < 0.0001);
    assert!((toward_light[2] - 0.5_f32.sqrt()).abs() < 0.0001);
    let (backward, _, _, _) = frame(Frame {
        yaw: 180.0,
        ..defaults
    })?;
    assert_eq!(scene_pixel(&backward, center)[0], 0);

    let (point, sources, _, _) = frame(Frame {
        mode: 1,
        ..defaults
    })?;
    assert!(scene_pixel(&point, left)[1] > scene_pixel(&point, right)[1].saturating_add(40));
    let [
        SceneLightSource::Point {
            position,
            inverse_range_squared,
        },
    ] = sources.as_slice()
    else {
        return Err("missing mounted point light".into());
    };
    assert_eq!(*position, [-1.0, 0.0, 2.0]);
    assert!((*inverse_range_squared - 1.0 / 9.0).abs() < 0.0001);
    let (moved_point, _, _, _) = frame(Frame {
        mode: 1,
        x: 2.0,
        ..defaults
    })?;
    assert!(
        scene_pixel(&moved_point, right)[1] > scene_pixel(&moved_point, left)[1].saturating_add(40)
    );

    let (spot, _, _, _) = frame(Frame {
        mode: 2,
        ..defaults
    })?;
    assert!(scene_pixel(&spot, right)[2] > 160);
    assert_eq!(scene_pixel(&spot, left)[2], 0);
    let (moved_spot, _, _, _) = frame(Frame {
        mode: 2,
        x: -2.0,
        ..defaults
    })?;
    assert!(scene_pixel(&moved_spot, left)[2] > 160);
    assert_eq!(scene_pixel(&moved_spot, right)[2], 0);
    for config in [
        Frame {
            root_visible: false,
            ..defaults
        },
        Frame {
            parent: "unresolved",
            ..defaults
        },
        Frame {
            visible: false,
            ..defaults
        },
    ] {
        let (unlit, lights, _, _) = frame(config)?;
        assert!(lights.is_empty());
        assert_eq!(scene_pixel(&unlit, center), [0, 0, 0, 255]);
    }
    let (_, _, before, _) = frame(Frame {
        mode: 3,
        ..defaults
    })?;
    let (shadowed, _, baked, _) = frame(Frame {
        mode: 3,
        shadows: true,
        ..defaults
    })?;
    assert_eq!(baked, before + 2);
    let (moved, _, updated, uploads) = frame(Frame {
        mode: 3,
        shadows: true,
        x: -2.0,
        ..defaults
    })?;
    assert_eq!(
        updated,
        baked + 1,
        "the unchanged directional shadow stays resident"
    );
    assert_eq!(
        uploads, initial_uploads,
        "unrendered mount motion must not upload geometry"
    );
    assert_ne!(moved.rgba, shadowed.rgba);
    Ok(())
}

fn exercise_gltf_animation(
    renderer: &mut Renderer,
    fixture: &xrack_interpreter::Program,
) -> TestResult {
    use scene3d_model_ui::AnimatedScene;
    struct Frame {
        image: xrack_assets::Raster,
        rows: [[f32; 4]; 3],
        mesh_uploads: u64,
        shadow_passes: u64,
    }

    let initial_uploads = renderer.scene_mesh_uploads();
    let initial_shadow_passes = renderer.scene_shadow_passes();
    let app = AnimatedScene::new();
    let weak = app.as_weak();
    let dynamic = fixture.create("AnimatedScene")?;
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut previous = None;
    let mut frame = |clip: &str, time, looping, orbit, hit: &str| -> TestResult<Frame> {
        let mut app = weak.upgrade().ok_or("missing animated scene")?;
        app.set_clip(clip.into());
        app.set_time(time);
        app.set_loop(looping);
        app.set_orbit(orbit);
        dynamic.set("clip", Value::String(clip.into()))?;
        dynamic.set("time", Value::Float(time))?;
        dynamic.set("loop", Value::Bool(looping))?;
        dynamic.set("orbit", Value::Float(orbit))?;
        assert_eq!(app.get_hit(), hit, "AOT {clip} at {time}");
        assert_eq!(
            dynamic.get("hit")?,
            Value::String(hit.into()),
            "{clip} at {time}"
        );
        let image = aot.render(renderer)?.to_vec();
        assert!(
            image == interpreted.render(renderer)?,
            "{clip} at {time}: AOT/interpreter pose differs"
        );
        let root = interpreted.inspect_frame().ok_or("missing scene root")?.0;
        if let Some(old) = &previous {
            assert!(
                root.same_frame_inputs(old),
                "clip and pose updates preserve layout"
            );
        }
        previous = Some(root.clone());
        let (viewport, _) = inspect(&interpreted)?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(model)) =
            viewport.properties.get("model")
        else {
            return Err("missing animated model".into());
        };
        assert_eq!(model.len(), 3);
        assert_eq!(model[0].id, "mover");
        assert_eq!(model[1].id, "mover");
        Ok(Frame {
            image: xrack_assets::decode_png(&image)?,
            rows: model[0].transform_rows(),
            mesh_uploads: renderer.scene_mesh_uploads(),
            shadow_passes: renderer.scene_shadow_passes(),
        })
    };

    let rest = frame("", 0.0, false, 0.0, "mover")?;
    assert_eq!(
        rest.mesh_uploads,
        initial_uploads + 2,
        "two glTF nodes share one mesh per backend"
    );
    assert!(rest.shadow_passes > initial_shadow_passes);
    let midpoint = frame("Slide", 0.5, false, 0.0, "wall")?;
    assert_eq!(midpoint.rows[0][3], 1.0);
    let end = frame("Slide", 4.0, false, 0.0, "wall")?;
    assert_eq!(end.rows[0][3], 2.0);
    for animated in [&midpoint, &end] {
        assert_eq!(
            animated.mesh_uploads, rest.mesh_uploads,
            "poses reuse resident vertex data"
        );
    }
    assert!(end.shadow_passes > rest.shadow_passes);
    let shadow = [127, 100];
    let blocked = scene_pixel(&rest.image, shadow)[2];
    let lit = scene_pixel(&end.image, shadow)[2];
    assert!(
        lit > blocked.saturating_add(55),
        "animated occluder: {blocked} → {lit}"
    );

    let orbit = frame("Slide", 0.5, false, 15.0, "wall")?;
    assert_eq!(orbit.mesh_uploads, rest.mesh_uploads);
    let looped = frame("Slide", 1.5, true, 0.0, "wall")?;
    assert_eq!(looped.image.rgba, midpoint.image.rgba);
    assert_eq!(
        frame("#0", 0.5, false, 0.0, "wall")?.image.rgba,
        midpoint.image.rgba
    );
    assert_eq!(
        frame("missing", 3.0, false, 0.0, "mover")?.image.rgba,
        rest.image.rgba
    );

    let stepped = frame("Step", 0.75, false, 0.0, "mover")?;
    assert_eq!(stepped.rows[0][3], 0.0);
    assert_eq!(stepped.image.rgba, rest.image.rgba);
    let curve = frame("Curve", 1.0, false, 0.0, "mover")?;
    assert!(
        (curve.rows[0][0] - 2.0).abs() < 0.0001,
        "Hermite tangents use seconds"
    );
    let turned = frame("Turn", 0.5, false, 0.0, "mover")?;
    assert!((turned.rows[0][0] - 0.5_f32.sqrt()).abs() < 0.0001);
    assert!(
        (turned.rows[1][0] - 0.5_f32.sqrt()).abs() < 0.0001,
        "shortest quaternion path"
    );
    assert_eq!(turned.mesh_uploads, rest.mesh_uploads);

    let mirrored = frame("Mirror", 0.0, false, 0.0, "mover")?;
    assert!(
        scene_pixel(&mirrored.image, [100, 100])[0] > 220,
        "mirrored single-sided mesh stays visible"
    );
    assert_eq!(
        mirrored.mesh_uploads, rest.mesh_uploads,
        "negative scale animation shares resident mesh buffers"
    );
    assert_eq!(
        frame("Mirror", 0.5, false, 0.0, "mover")?.mesh_uploads,
        mirrored.mesh_uploads
    );
    Ok(())
}

fn exercise_skinning(renderer: &mut Renderer, fixture: &xrack_interpreter::Program) -> TestResult {
    use scene3d_model_ui::SkinnedScene;
    struct Frame {
        image: xrack_assets::Raster,
        mesh_uploads: u64,
        palette_uploads: u64,
        instance_uploads: u64,
        shadow_passes: u64,
    }
    let initial_meshes = renderer.scene_mesh_uploads();
    let initial_palettes = renderer.scene_skin_uploads();
    let app = SkinnedScene::new();
    let weak = app.as_weak();
    let dynamic = fixture.create("SkinnedScene")?;
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut frame = |time, orbit, center: &str, side: &str| -> TestResult<Frame> {
        let mut app = weak.upgrade().ok_or("missing skinned scene")?;
        app.set_time(time);
        app.set_orbit(orbit);
        dynamic.set("time", Value::Float(time))?;
        dynamic.set("orbit", Value::Float(orbit))?;
        assert_eq!(app.get_center_hit(), center, "AOT skinned center at {time}");
        assert_eq!(app.get_side_hit(), side, "AOT skinned side at {time}");
        assert_eq!(dynamic.get("center-hit")?, Value::String(center.into()));
        assert_eq!(dynamic.get("side-hit")?, Value::String(side.into()));
        let image = aot.render(renderer)?.to_vec();
        assert!(
            image == interpreted.render(renderer)?,
            "skin AOT and interpreter pixels differ"
        );
        let (viewport, _) = inspect(&interpreted)?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(objects)) =
            viewport.properties.get("model")
        else {
            return Err("missing posed skin".into());
        };
        assert_eq!(objects.len(), 3);
        let palette = objects[0].skin_palette().ok_or("missing joint palette")?;
        assert_eq!(palette.len(), 2);
        assert_eq!(
            objects[0].transform_rows()[0][3],
            0.0,
            "glTF skin mesh node offset must not apply"
        );
        assert!((palette[1][0][3] - (time.min(1.0) * 2.0) as f32).abs() < 0.0001);
        assert!(
            objects[1].skin_palette().is_none(),
            "rigid attachment stays a rigid draw"
        );
        assert!(
            !objects[0].mesh.tangents().is_empty(),
            "exercise the skinned normal map path"
        );
        Ok(Frame {
            image: xrack_assets::decode_png(&image)?,
            mesh_uploads: renderer.scene_mesh_uploads(),
            palette_uploads: renderer.scene_skin_uploads(),
            instance_uploads: renderer.scene_instance_uploads(),
            shadow_passes: renderer.scene_shadow_passes(),
        })
    };

    let rest = frame(0.0, 0.0, "skin", "wall")?;
    assert_eq!(rest.mesh_uploads, initial_meshes + 4);
    assert_eq!(
        rest.palette_uploads,
        initial_palettes + 1,
        "shared palette for both passes and backends"
    );
    assert!(scene_pixel(&rest.image, [100, 100])[0] > 100);
    let posed = frame(1.0, 0.0, "wall", "skin")?;
    assert_eq!(posed.mesh_uploads, rest.mesh_uploads);
    assert_eq!(posed.instance_uploads, rest.instance_uploads);
    assert_eq!(posed.palette_uploads, rest.palette_uploads + 1);
    assert!(posed.shadow_passes > rest.shadow_passes);
    assert!(scene_pixel(&posed.image, [130, 100])[0] > 100);
    let old_shadow = scene_pixel(&rest.image, [72, 100])[2];
    let new_light = scene_pixel(&posed.image, [72, 100])[2];
    assert!(
        new_light > old_shadow.saturating_add(55),
        "skinned shadow moved: {old_shadow} → {new_light}"
    );
    let orbited = frame(1.0, 12.0, "wall", "skin")?;
    assert_eq!(
        orbited.palette_uploads, posed.palette_uploads,
        "camera-only motion reuses skin uniforms"
    );
    assert_eq!(orbited.mesh_uploads, posed.mesh_uploads);
    Ok(())
}

fn exercise_morph_targets(
    renderer: &mut Renderer,
    fixture: &xrack_interpreter::Program,
) -> TestResult {
    use scene3d_model_ui::MorphScene;
    struct Frame {
        image: xrack_assets::Raster,
        hits: [String; 3],
        weights: [Vec<f32>; 2],
        mesh_uploads: u64,
        palette_uploads: u64,
        morph_uploads: u64,
        instance_uploads: u64,
        shadow_passes: u64,
    }

    let initial_meshes = renderer.scene_mesh_uploads();
    let initial_morphs = renderer.scene_morph_uploads();
    let app = MorphScene::new();
    let weak = app.as_weak();
    let dynamic = fixture.create("MorphScene")?;
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut frame = |clip: &str, time, orbit| -> TestResult<Frame> {
        let mut app = weak.upgrade().ok_or("missing morph scene")?;
        app.set_clip(clip.into());
        app.set_time(time);
        app.set_orbit(orbit);
        dynamic.set("clip", Value::String(clip.into()))?;
        dynamic.set("time", Value::Float(time))?;
        dynamic.set("orbit", Value::Float(orbit))?;
        let hits = [
            app.get_center_hit(),
            app.get_side_hit(),
            app.get_upper_hit(),
        ]
        .map(|hit| hit.to_string());
        for (property, expected) in ["center-hit", "side-hit", "upper-hit"]
            .into_iter()
            .zip(&hits)
        {
            assert_eq!(
                dynamic.get(property)?,
                Value::String(expected.as_str().into())
            );
        }
        let image = aot.render(renderer)?.to_vec();
        assert_eq!(
            image.as_slice(),
            interpreted.render(renderer)?,
            "morph AOT/interpreter raster mismatch for {clip} at {time}"
        );
        let (viewport, _) = inspect(&interpreted)?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(objects)) =
            viewport.properties.get("model")
        else {
            return Err("missing morph model".into());
        };
        assert_eq!(objects.len(), 3);
        assert!(objects[0].skin_palette().is_some());
        assert!(objects[1].skin_palette().is_none());
        let weights = std::array::from_fn(|index| {
            let object = &objects[index];
            assert!(object.mesh.morph_geometry().is_some());
            assert!(!object.mesh.tangents().is_empty());
            object
                .morph_weights()
                .map_or_else(Vec::new, |weights| weights.to_vec())
        });
        Ok(Frame {
            image: xrack_assets::decode_png(&image)?,
            hits,
            weights,
            mesh_uploads: renderer.scene_mesh_uploads(),
            palette_uploads: renderer.scene_skin_uploads(),
            morph_uploads: renderer.scene_morph_uploads(),
            instance_uploads: renderer.scene_instance_uploads(),
            shadow_passes: renderer.scene_shadow_passes(),
        })
    };
    let rest = frame("", 0.0, 0.0)?;
    assert_eq!(rest.weights, [vec![0.25, 0.0], vec![]]);
    assert_eq!(rest.hits, ["panel", "wall", "wall"]);
    assert_eq!(rest.mesh_uploads, initial_meshes + 4);
    assert_eq!(rest.morph_uploads, initial_morphs + 1);
    assert!(scene_pixel(&rest.image, [100, 100])[0] > 100);

    let posed = frame("Morph", 0.5, 0.0)?;
    assert_eq!(posed.weights, [vec![0.625, 0.25], vec![0.625, 0.5]]);
    assert_eq!(
        posed.hits,
        ["wall", "panel", "panel"],
        "morph precedes skin"
    );
    assert_eq!(posed.mesh_uploads, rest.mesh_uploads);
    assert_eq!(posed.instance_uploads, rest.instance_uploads);
    assert_eq!(posed.palette_uploads, rest.palette_uploads);
    assert_eq!(posed.morph_uploads, rest.morph_uploads + 2);
    assert!(posed.shadow_passes > rest.shadow_passes);
    assert!(scene_pixel(&posed.image, [175, 100])[0] > 100);
    assert!(scene_pixel(&posed.image, [122, 58])[0] > 100);
    let blocked = scene_pixel(&rest.image, [79, 100])[2];
    let lit = scene_pixel(&posed.image, [79, 100])[2];
    assert!(
        lit > blocked.saturating_add(55),
        "morph shadow moved: {blocked} → {lit}"
    );

    let orbit = frame("Morph", 0.5, 12.0)?;
    assert_eq!(orbit.morph_uploads, posed.morph_uploads);
    assert_eq!(orbit.mesh_uploads, posed.mesh_uploads);
    let before_step = frame("StepMorph", 0.75, 0.0)?;
    assert_eq!(before_step.image.rgba, rest.image.rgba);
    let after_step = frame("StepMorph", 1.0, 0.0)?;
    assert_eq!(after_step.weights, [vec![0.25, 0.0], vec![1.0, 0.0]]);
    assert_eq!(after_step.mesh_uploads, rest.mesh_uploads);
    Ok(())
}

fn exercise_morph_overrides(
    renderer: &mut Renderer,
    fixture: &xrack_interpreter::Program,
) -> TestResult {
    use scene3d_model_ui::MorphControlScene;

    let generated = MorphControlScene::new();
    let weak = generated.as_weak();
    let dynamic = fixture.create("MorphControlScene")?;
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut uploads = None;
    let mut frame = |extension, time, weights: [[f32; 2]; 2], hits: [&str; 3]| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing scene")?;
        app.set_extension(extension);
        app.set_time(time);
        dynamic.set("extension", Value::Float(extension))?;
        dynamic.set("time", Value::Float(time))?;
        assert_eq!(
            [
                app.get_center_hit(),
                app.get_side_hit(),
                app.get_upper_hit()
            ],
            hits
        );
        for (name, expected) in ["center-hit", "side-hit", "upper-hit"]
            .into_iter()
            .zip(hits)
        {
            assert_eq!(dynamic.get(name)?, Value::String(expected.into()));
        }
        let contact = app.get_driven_contact();
        assert_eq!(
            dynamic.get("driven-contact")?,
            Value::Hit3D(contact.clone())
        );
        assert!(contact.valid);
        if extension == 0.75 {
            assert_eq!(contact.object_id, "panel");
            assert!((contact.position.z - 0.0).abs() < 1e-5);
            assert!((contact.local_position.x - 2.45).abs() < 1e-5);
            assert!(contact.normal.z > 0.99);
        } else {
            assert_eq!(contact.object_id, "wall");
        }
        assert_eq!(app.get_twin_hit(), "twin");
        assert_eq!(dynamic.get("twin-hit")?, Value::String("twin".into()));
        let pixels = aot.render(renderer)?.to_vec();
        assert_eq!(pixels.as_slice(), interpreted.render(renderer)?);
        let (view, _) = inspect(&interpreted)?;
        let Some(xrack_runtime::PropertyRef::SceneObjects(objects)) = view.properties.get("model")
        else {
            return Err("missing scene for morph override".into());
        };
        assert_eq!(objects.len(), 5);
        assert!(
            objects[0].mesh == objects[2].mesh,
            "instances share one mesh"
        );
        assert_eq!(
            objects[2].morph_weights().map(|weights| weights.as_ref()),
            Some(&[0.2, 0.0][..]),
            "the twin has its own weights",
        );
        for (object, expected) in objects.iter().zip(weights) {
            let target_weights = object.morph_weights().ok_or("missing driven weights")?;
            assert_eq!(target_weights.as_ref(), &expected);
        }
        let counts = [
            renderer.scene_mesh_uploads(),
            renderer.scene_instance_uploads(),
            renderer.scene_skin_uploads(),
        ];
        if let Some(previous) = uploads {
            assert_eq!(
                counts, previous,
                "reuse unchanged geometry and instance data"
            );
        }
        uploads = Some(counts);
        Ok((
            xrack_assets::decode_png(&pixels)?,
            renderer.scene_shadow_passes(),
        ))
    };
    let (low, shadows_at_low) = frame(
        0.0,
        0.5,
        [[0.0, 0.25], [0.125, 0.0]],
        ["panel", "wall", "wall"],
    )?;
    let (high, shadows_at_high) = frame(
        0.75,
        0.5,
        [[0.75, 0.25], [0.125, 0.75]],
        ["wall", "panel", "panel"],
    )?;
    assert_ne!(low.rgba, high.rgba);
    assert!(shadows_at_high > shadows_at_low);
    assert!(scene_pixel(&high, [175, 100])[0] > 100);
    assert!(scene_pixel(&high, [84, 58])[0] > 100);
    let twin = scene_pixel(&high, [55, 142]);
    assert!(twin[1] > twin[0] && twin[1] > twin[2]);
    assert_eq!(
        twin,
        scene_pixel(&low, [55, 142]),
        "twin's pose stays fixed"
    );
    frame(
        0.75,
        1.0,
        [[0.75, 0.5], [0.125, 0.75]],
        ["wall", "panel", "panel"],
    )?;
    frame(
        f64::INFINITY,
        0.5,
        [[0.125, 0.25], [0.125, 0.5]],
        ["panel", "wall", "panel"],
    )?;
    Ok(())
}

fn exercise_hit_lists(renderer: &mut Renderer, fixture: &xrack_interpreter::Program) -> TestResult {
    use scene3d_model_ui::HitListScene;
    use xrack_runtime::Hit3D;

    let mut generated = HitListScene::new();
    let dynamic = fixture.create("HitListScene")?;
    let dynamic_hits = |name| -> TestResult<Vec<Hit3D>> {
        let Value::Hit3DList(rows) = dynamic.get(name)? else {
            return Err("expected a typed hit list".into());
        };
        Ok(rows.into_snapshot())
    };
    let hits = generated.get_hits();
    assert_eq!(hits, dynamic_hits("hits")?);
    assert_eq!(hits.len(), 5);
    assert_eq!(
        hits.iter().map(|hit| hit.row_index).collect::<Vec<_>>(),
        [1, 5, 2, 3, 6],
        "original rows survive invalid, anonymous, and duplicate-ID objects",
    );
    assert_eq!(
        hits.iter()
            .map(|hit| hit.object_id.as_str())
            .collect::<Vec<_>>(),
        ["front", "", "rig", "rear", "front"],
    );
    assert!(hits.iter().all(|hit| hit.valid));
    assert_eq!(
        hits.iter().map(|hit| hit.distance).collect::<Vec<_>>(),
        [5.5, 6.5, 8.0, 9.5, 11.5],
        "only the nearest of the glTF row's two mesh placements is returned",
    );
    assert_eq!(generated.get_count(), 5);
    assert_eq!(generated.get_selected_row(), 1);
    assert_eq!(generated.get_selected(), hits[0]);
    assert_eq!(dynamic.get("selected-row")?, Value::Int(1));
    assert!(!generated.get_out_of_range().valid);
    let clipped = generated.get_clipped();
    assert_eq!(dynamic_hits("clipped")?, clipped);
    assert_eq!(clipped.len(), 4);
    assert_eq!(clipped[0].row_index, 5);
    assert_eq!(
        clipped[0].distance, 7.5,
        "the near plane clips this box's front face"
    );
    assert_eq!(clipped[1..], hits[2..]);
    assert_eq!(generated.get_from_world(), hits);
    assert_eq!(dynamic_hits("from-world")?, hits);
    assert!(generated.get_no_short_hits());
    assert!(generated.get_invalid_camera().is_empty());
    assert!(dynamic_hits("invalid-camera")?.is_empty());

    generated.invoke_collect();
    dynamic.invoke("collect", &[])?;
    assert_eq!(generated.get_visited(), "1 5 2 3 6 ");
    assert_eq!(dynamic.get("visited")?, Value::String("1 5 2 3 6 ".into()));
    assert_eq!(generated.get_edited(), [hits[1].clone()]);
    assert_eq!(dynamic_hits("edited")?, [hits[1].clone()]);
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    assert_eq!(
        aot.render(renderer)?.to_vec(),
        interpreted.render(renderer)?
    );
    fn labels(node: &Node, layout: &LayoutNode, rows: &mut Vec<String>) {
        if let Some(text) = node.text("text").filter(|text| text.starts_with("row ")) {
            rows.push(text.to_owned());
        }
        for (_, node, layout) in layout.children_in_paint_order(node) {
            labels(node, layout, rows);
        }
    }
    let (node, layout, _) = interpreted.inspect_frame().ok_or("missing repeated hits")?;
    let mut rows = Vec::new();
    labels(node, layout, &mut rows);
    assert_eq!(
        rows,
        [
            "row 1 front",
            "row 5 ",
            "row 2 rig",
            "row 3 rear",
            "row 6 front"
        ]
    );
    Ok(())
}

fn camera_record(row: &scene3d_model_ui::CameraRow) -> xrack_runtime::RecordValue {
    use xrack_runtime::RecordValue;
    RecordValue::new(
        "CameraRow",
        [
            ("id", Value::String(row.id.clone())),
            ("mesh", Value::String(row.mesh.clone())),
            ("parent", Value::String(row.parent.clone())),
            ("visible", Value::Bool(row.visible)),
            ("x", Value::Float(row.x)),
            ("y", Value::Float(row.y)),
            ("z", Value::Float(row.z)),
            ("scale-x", Value::Float(row.scale_x)),
            ("scale-y", Value::Float(row.scale_y)),
            ("scale-z", Value::Float(row.scale_z)),
            ("yaw", Value::Float(row.yaw)),
            ("pitch", Value::Float(row.pitch)),
            ("roll", Value::Float(row.roll)),
            ("color", Value::Color(row.color)),
            ("camera-kind", Value::String(row.camera_kind.clone())),
            ("camera-fov", Value::Float(row.camera_fov)),
            ("camera-height", Value::Float(row.camera_height)),
            ("camera-near", Value::Float(row.camera_near)),
            ("camera-far", Value::Float(row.camera_far)),
            ("camera-look-at", Value::String(row.camera_look_at.clone())),
        ]
        .into_iter()
        .map(|(name, value)| (name.into(), value))
        .collect(),
    )
}

fn exercise_frustum_culling(
    renderer: &mut Renderer,
    fixture: &xrack_interpreter::Program,
) -> TestResult {
    use scene3d_model_ui::{CameraRow, CullScene};
    use xrack_runtime::{Color, RecordList};

    let camera = |x: f64| CameraRow {
        id: "view".into(),
        mesh: String::new(),
        x,
        z: 8.0,
        scale_x: 1.0,
        scale_y: 1.0,
        scale_z: 1.0,
        visible: true,
        camera_kind: "orthographic".into(),
        camera_fov: 45.0,
        camera_height: 8.0,
        camera_near: 0.1,
        camera_far: 40.0,
        ..Default::default()
    };
    let cuboid = |x, y, z| CameraRow {
        mesh: "primitive:box".into(),
        visible: true,
        x,
        y,
        z,
        scale_x: 0.42,
        scale_y: 0.42,
        scale_z: 0.42,
        color: Color(0xff7020ff),
        ..Default::default()
    };
    let record = camera_record;
    let mut scene = vec![camera(0.0)];
    for index in 0..512 {
        if index % 8 == 0 {
            scene.push(cuboid(
                (index / 8 % 8) as f64 * 0.75 - 2.625,
                (index / 64) as f64 * 0.75 - 2.625,
                0.0,
            ));
        } else {
            scene.push(cuboid(40.0 + (index % 16) as f64, 0.0, 0.0));
        }
    }
    scene.push(cuboid(4.05, 0.0, 0.0)); // intersects the camera's right plane
    scene.push(cuboid(0.0, 0.0, -50.0)); // beyond the far plane
    scene.push(cuboid(0.0, 0.0, 10.0)); // behind the camera
    let object_count = (scene.len() - 1) as u64;
    let records = RecordList::new("CameraRow", scene.iter().map(record).collect());
    let generated_rows = VecModel::from(scene);
    let mut generated = CullScene::new();
    generated.bind_model_actors(generated_rows.clone());
    let weak = generated.as_weak();
    let dynamic = fixture.create("CullScene")?;
    dynamic.set("actors", Value::RecordList(records.clone()))?;
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut frame = |cull, camera_x| -> TestResult<_> {
        weak.upgrade()
            .ok_or("missing AOT cull scene")?
            .set_cull(cull);
        dynamic.set("cull", Value::Bool(cull))?;
        generated_rows.set_row(0, camera(camera_x));
        records.model().set_row(0, record(&camera(camera_x)));
        let before = renderer.scene_draw_stats();
        let pixels = aot.render(renderer)?.to_vec();
        let after = renderer.scene_draw_stats();
        assert_eq!(pixels.as_slice(), interpreted.render(renderer)?);
        Ok((
            pixels,
            [
                after.color_draws - before.color_draws,
                after.color_instances - before.color_instances,
                after.culled_instances - before.culled_instances,
            ],
            after.color_compaction_uploads,
            renderer.scene_instance_uploads(),
            after,
        ))
    };

    let (baseline, draws, compactions, instances, _) = frame(false, 0.0)?;
    assert_eq!(draws, [1, object_count, 0]);
    let (culled, draws, packed, reused_instances, _) = frame(true, 0.0)?;
    assert_eq!(culled, baseline);
    assert_eq!(draws, [1, 65, object_count - 65]);
    assert_eq!(packed, compactions + 1);
    assert_eq!(reused_instances, instances);
    let (moved, draws, after_move, reused_instances, _) = frame(true, 0.05)?;
    assert_ne!(moved, culled);
    assert_eq!(draws, [1, 65, object_count - 65]);
    assert_eq!(
        after_move, packed,
        "movement that keeps the same visible mask reuses the compact buffer"
    );
    assert_eq!(reused_instances, instances);
    let (empty, draws, _, _, _) = frame(true, -80.0)?;
    assert_eq!(draws, [0, 0, object_count]);
    assert_eq!(
        scene_pixel(&xrack_assets::decode_png(&empty)?, [100, 100]),
        [8, 9, 10, 255]
    );
    // A fragmented batch still has one draw, but its compacted buffer
    // contains only visible rows. Check both buffers against single-row edits.
    let (original, _, _, _, before) = frame(true, 0.0)?;
    let render_node = || {
        weak.upgrade()
            .ok_or("missing AOT cull scene")
            .map(|app| app.render())
    };
    let before_edit = render_node()?;
    let tint = |index: usize, color| -> TestResult {
        let mut row = generated_rows.row(index).ok_or("missing edited cube")?;
        row.color = color;
        generated_rows.set_row(index, row.clone());
        records.model().set_row(index, record(&row));
        Ok(())
    };
    tint(1, Color(0x38df8cff))?;
    let (edited, _, _, _, tinted) = frame(true, 0.0)?;
    let after_edit = render_node()?;
    assert_ne!(edited, original);
    assert_eq!(
        tinted.instance_upload_bytes - before.instance_upload_bytes,
        2 * INSTANCE_BYTES
    );
    assert_eq!(
        tinted.partial_instance_uploads - before.partial_instance_uploads,
        2
    );
    assert_eq!(
        tinted.instance_buffer_allocations,
        before.instance_buffer_allocations
    );

    tint(2, Color(0x9ab1ffff))?;
    let (hidden_edit, _, _, _, hidden) = frame(true, 0.0)?;
    assert_eq!(hidden_edit, edited);
    assert_eq!(
        hidden.instance_upload_bytes - tinted.instance_upload_bytes,
        INSTANCE_BYTES
    );
    assert_eq!(
        hidden.partial_instance_uploads - tinted.partial_instance_uploads,
        1
    );
    assert_eq!(
        hidden.instance_buffer_allocations,
        tinted.instance_buffer_allocations
    );

    for index in 1..=300 {
        tint(index, Color(0x5568fcff))?;
    }
    let (_, _, _, _, dense) = frame(true, 0.0)?;
    let staged_uploads = renderer
        .device
        .features()
        .contains(wgpu::Features::MAPPABLE_PRIMARY_BUFFERS);
    assert_eq!(
        dense.instance_buffer_allocations - hidden.instance_buffer_allocations,
        if staged_uploads { 0 } else { 2 }
    );
    assert_eq!(
        dense.partial_instance_uploads,
        hidden.partial_instance_uploads
    );
    assert_eq!(
        dense.instance_upload_bytes - hidden.instance_upload_bytes,
        (object_count + 65) * INSTANCE_BYTES
    );

    // wgpu queue writes run before the whole submission. Two views of
    // different model snapshots in that submission must keep separate data.
    let mut guarded = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let input = xrack_layout::Interaction::default();
    let old = guarded.snapshot(&before_edit, 200, 200, 1.0, &input)?;
    let changed = renderer.snapshot(&after_edit, 200, 200, 1.0, &input)?;
    assert_ne!(old.rgba, changed.rgba);
    let mut paired = Node::new("Window", None);
    let view_of = |root: &Node| {
        root.children
            .iter()
            .find(|node| node.kind == ItemKind::SceneView3D)
            .cloned()
    };
    paired.push_child(view_of(&before_edit).ok_or("missing original viewport")?);
    let mut right = view_of(&after_edit).ok_or("missing edited viewport")?;
    right.write_input("x", xrack_runtime::Length(200.0));
    paired.push_child(right);
    let before = guarded.scene_draw_stats();
    let combined = guarded.snapshot(&paired, 400, 200, 1.0, &input)?;
    let after = guarded.scene_draw_stats();
    assert_eq!(
        after.partial_instance_uploads,
        before.partial_instance_uploads
    );
    assert_eq!(
        after.instance_buffer_allocations - before.instance_buffer_allocations,
        2
    );
    for (y, row) in combined.rgba.chunks_exact(400 * 4).enumerate() {
        let source = y * 200 * 4..(y + 1) * 200 * 4;
        assert_eq!(&row[..200 * 4], &old.rgba[source.clone()]);
        assert_eq!(&row[200 * 4..], &changed.rgba[source]);
    }
    Ok(())
}

fn exercise_posed_culling(
    renderer: &mut Renderer,
    fixture: &xrack_interpreter::Program,
) -> TestResult {
    use scene3d_model_ui::CullPoseScene;
    let generated = CullPoseScene::new();
    let weak = generated.as_weak();
    let dynamic = fixture.create("CullPoseScene")?;
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut frame = |cull, morph, time| -> TestResult<_> {
        let mut generated = weak.upgrade().ok_or("missing posed scene")?;
        generated.set_cull(cull);
        generated.set_morph(morph);
        generated.set_time(time);
        dynamic.set("cull", Value::Bool(cull))?;
        dynamic.set("morph", Value::Bool(morph))?;
        dynamic.set("time", Value::Float(time))?;
        let before = renderer.scene_draw_stats();
        let mesh_uploads = renderer.scene_mesh_uploads();
        let image = aot.render(renderer)?.to_vec();
        let after = renderer.scene_draw_stats();
        let uploaded = renderer.scene_mesh_uploads() - mesh_uploads;
        assert_eq!(image.as_slice(), interpreted.render(renderer)?);
        Ok((
            image,
            [
                after.color_instances - before.color_instances,
                after.culled_instances - before.culled_instances,
                uploaded,
            ],
        ))
    };

    for morph in [false, true] {
        let (rest, submitted) = frame(true, morph, 0.0)?;
        assert_eq!(
            submitted,
            [0, 2, 0],
            "offscreen deformation skips color work and upload"
        );
        let (moved, submitted) = frame(true, morph, 1.0)?;
        assert_ne!(moved, rest);
        assert_eq!(
            submitted[..2],
            [1, 1],
            "animated bounds move into the frustum"
        );
        assert_eq!(frame(false, morph, 1.0)?.0, moved);
    }
    Ok(())
}

fn exercise_lod(renderer: &mut Renderer) -> TestResult {
    use lod_ui::LodDemo;
    const NAME: &str = "examples/puzzle3d/lod.xr";
    let source = std::fs::read_to_string(NAME)?;
    let mut preview = xrack_compiler::prepare_preview(&source, NAME, Default::default())?;
    let translations = preview.take_translation_catalog();
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &preview.module,
        NAME,
        translations,
    )?;

    #[derive(Clone, Copy)]
    struct View {
        distance: f64,
        orthographic: bool,
        full_detail: bool,
        bias: f64,
        factor: f64,
        instanced: bool,
        animated: bool,
        automatic: bool,
        time: f64,
        shadows: bool,
    }
    let base = View {
        distance: 4.0,
        orthographic: false,
        full_detail: false,
        bias: 1.0,
        factor: -1.0,
        instanced: false,
        animated: false,
        automatic: false,
        time: 0.0,
        shadows: false,
    };
    let generated = LodDemo::new();
    let weak = generated.as_weak();
    let dynamic = program.create("LodDemo")?;
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut frame = |view: View,
                     expected_view_z: Option<f64>,
                     expected_orbit_z: Option<f64>|
     -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing LOD scene")?;
        app.set_distance(view.distance);
        app.set_orthographic(view.orthographic);
        app.set_full_detail(view.full_detail);
        app.set_object_bias(view.bias);
        app.set_lod_factor(view.factor);
        app.set_instanced(view.instanced);
        app.set_animated(view.animated);
        app.set_automatic(view.automatic);
        app.set_time(view.time);
        app.set_shadows(view.shadows);
        for (name, value) in [
            ("distance", Value::Float(view.distance)),
            ("orthographic", Value::Bool(view.orthographic)),
            ("full-detail", Value::Bool(view.full_detail)),
            ("object-bias", Value::Float(view.bias)),
            ("lod-factor", Value::Float(view.factor)),
            ("instanced", Value::Bool(view.instanced)),
            ("animated", Value::Bool(view.animated)),
            ("automatic", Value::Bool(view.automatic)),
            ("time", Value::Float(view.time)),
            ("shadows", Value::Bool(view.shadows)),
        ] {
            dynamic.set(name, value)?;
        }

        for (name, hit, expected) in [
            ("camera-hit", app.get_camera_hit(), expected_view_z),
            ("orbit-hit", app.get_orbit_hit(), expected_orbit_z),
            (
                "world-hit",
                app.get_world_hit(),
                (!(view.automatic && view.animated && view.time == 1.0)).then_some(1.0),
            ),
        ] {
            assert_eq!(dynamic.get(name)?, Value::Hit3D(hit.clone()));
            assert_eq!(hit.valid, expected.is_some(), "{name} d={}", view.distance);
            if let Some(z) = expected {
                assert_eq!(hit.object_id, "target");
                assert_eq!(hit.row_index, 1, "replacement keeps the primary row");
                if view.automatic && !view.full_detail && name != "world-hit" {
                    assert!((0.82..=1.01).contains(&hit.position.z), "{name}: {hit:?}");
                    assert!((0.0..=1.0).contains(&hit.u) && (0.0..=1.0).contains(&hit.v));
                } else {
                    assert!((hit.position.z - z).abs() < 0.0001, "{name}: {hit:?}");
                }
            }
        }
        let expected: Vec<_> = expected_view_z
            .into_iter()
            .map(|_| app.get_camera_hit())
            .collect();
        assert_eq!(app.get_camera_hits(), expected);
        let Value::Hit3DList(actual) = dynamic.get("camera-hits")? else {
            return Err("missing typed view hits".into());
        };
        assert_eq!(actual.into_snapshot(), expected);

        let before = renderer.scene_draw_stats();
        let shadows = renderer.scene_shadow_passes();
        let uploads = renderer.scene_mesh_uploads();
        let image = aot.render(renderer)?.to_vec();
        let after = renderer.scene_draw_stats();
        assert_eq!(image.as_slice(), interpreted.render(renderer)?);
        if view.animated && !view.automatic && expected_view_z == Some(0.0) {
            let hit = app.get_camera_hit();
            assert!(
                hit.mesh_node_index >= 0,
                "the named camera chose the animated replacement"
            );
            let (node, _) = inspect(&aot)?;
            let Some(xrack_runtime::PropertyRef::SceneObjects(model)) =
                node.properties.get("model")
            else {
                return Err("missing LOD scene model".into());
            };
            let address = [hit.row_index, hit.mesh_node_index, hit.instance_index];
            let viewport = xrack_runtime::Point2D::new(
                xrack_runtime::Length(280.0),
                xrack_runtime::Length(252.0),
            );
            let selected = model.instance_camera("view", viewport, address);
            assert!(selected.valid);
            assert_eq!(&*selected.object_id, "target");
            assert!(
                !model.instance(address).valid,
                "the primitive primary has no imported nodes"
            );
        }
        if view.factor >= 0.0 && !view.full_detail {
            let (node, _) = inspect(&aot)?;
            let Some(xrack_runtime::PropertyRef::SceneObjects(model)) =
                node.properties.get("model")
            else {
                return Err("missing LOD scene model".into());
            };
            let camera = model
                .camera("view", [280.0, 252.0])
                .ok_or("missing view camera")?;
            let other = SceneCamera::new(0.0, 0.0, view.distance + 4.0, [320.0, 200.0])
                .ok_or("missing comparison camera")?;
            let selected = model.geometry(&camera);
            assert!(std::sync::Arc::ptr_eq(&selected, &model.geometry(&other)));
            if view.instanced && view.automatic && !view.animated {
                let addresses = selected
                    .iter()
                    .map(|object| object.imported_placement())
                    .collect::<Vec<_>>();
                assert_eq!(addresses, [Some((0, Some(0))), Some((0, Some(1)))]);
                assert_eq!(app.get_camera_hit().instance_index, 0);
                assert_eq!(app.get_world_hit().instance_index, 0);
            }
        }
        Ok([
            after.color_vertices - before.color_vertices,
            after.lod_objects - before.lod_objects,
            renderer.scene_shadow_passes() - shadows,
            renderer.scene_mesh_uploads() - uploads,
            after.color_draws - before.color_draws,
        ])
    };

    let sphere = Mesh3D::Sphere.vertices().len() as u64;
    let close = frame(base, Some(1.0), Some(1.0))?;
    assert_eq!(close[..2], [sphere, 0]);
    let middle = frame(
        View {
            distance: 12.0,
            ..base
        },
        Some(1.0),
        Some(1.0),
    )?;
    assert_eq!(
        middle[..2],
        [96, 1],
        "the authored middle mesh has 32 triangles"
    );
    let middle_move = frame(
        View {
            distance: 13.0,
            ..base
        },
        Some(1.0),
        Some(1.0),
    )?;
    assert_eq!(
        middle_move,
        [96, 1, 0, 0, 1],
        "same LOD retains its GPU mesh across camera motion"
    );
    let far = frame(
        View {
            distance: 40.0,
            ..base
        },
        Some(0.5),
        Some(0.5),
    )?;
    assert_eq!(far[..2], [36, 1]);
    let ortho = frame(
        View {
            distance: 40.0,
            orthographic: true,
            ..base
        },
        Some(1.0),
        Some(0.5),
    )?;
    assert_eq!(ortho[..2], [96, 1]);
    let named_full = frame(
        View {
            distance: 40.0,
            full_detail: true,
            ..base
        },
        Some(1.0),
        Some(0.5),
    )?;
    assert_eq!(
        named_full[..2],
        [sphere, 0],
        "bias zero disables this camera's LOD"
    );
    let object_full = frame(
        View {
            distance: 40.0,
            bias: 0.0,
            ..base
        },
        Some(1.0),
        Some(1.0),
    )?;
    assert_eq!(object_full[..2], [sphere, 0]);

    let manual = View {
        factor: 0.5,
        instanced: true,
        ..base
    };
    let middle_manual = frame(manual, Some(1.0), Some(1.0))?;
    assert_eq!(middle_manual[..2], [96, 1]);
    let same_level = frame(
        View {
            distance: 15.0,
            factor: 0.65,
            ..manual
        },
        Some(1.0),
        Some(1.0),
    )?;
    assert_eq!(same_level, [96, 1, 0, 0, 1]);
    let lowest_manual = frame(
        View {
            factor: 1.0,
            ..manual
        },
        Some(0.5),
        Some(0.5),
    )?;
    assert_eq!(lowest_manual[..2], [36, 1]);
    let primary_manual = frame(
        View {
            distance: 40.0,
            factor: 0.0,
            ..manual
        },
        Some(1.0),
        Some(1.0),
    )?;
    assert_eq!(primary_manual[..2], [sphere, 0]);
    let full_override = frame(
        View {
            full_detail: true,
            ..manual
        },
        Some(1.0),
        Some(1.0),
    )?;
    assert_eq!(full_override[..2], [sphere, 0]);

    let animated = View {
        distance: 12.0,
        animated: true,
        ..base
    };
    assert_eq!(frame(animated, Some(0.0), Some(0.0))?[1], 1);
    assert_eq!(
        frame(
            View {
                time: 1.0,
                ..animated
            },
            None,
            None
        )?[1],
        1
    );

    let low_shadow = frame(
        View {
            distance: 30.0,
            shadows: true,
            ..base
        },
        Some(0.5),
        Some(0.5),
    )?;
    let high_shadow = frame(
        View {
            distance: 30.0,
            shadows: true,
            full_detail: true,
            ..base
        },
        Some(1.0),
        Some(0.5),
    )?;
    assert_eq!(low_shadow[..2], [72, 1]);
    assert_eq!(high_shadow[..2], [sphere + 36, 0]);
    assert!(
        low_shadow[2] > 0 && high_shadow[2] > 0,
        "LOD changes invalidate the shadow caster"
    );
    let generated = View {
        distance: 40.0,
        automatic: true,
        bias: 4.0,
        ..base
    };
    let full = frame(
        View {
            full_detail: true,
            ..generated
        },
        Some(1.0),
        Some(1.0),
    )?;
    assert_eq!([full[0], full[4]], [6624, 2]);
    let reduced = frame(generated, Some(1.0), Some(1.0))?;
    assert_eq!(
        [reduced[1], reduced[4]],
        [1, 2],
        "material sections remain separate"
    );
    assert!(reduced[0] * 2 < full[0], "full={full:?}, auto={reduced:?}");
    let reused = frame(
        View {
            distance: 42.0,
            ..generated
        },
        Some(1.0),
        Some(1.0),
    )?;
    assert_eq!(reused, [reduced[0], 1, 0, 0, 2]);
    let instanced = View {
        distance: 7.0,
        factor: 0.0,
        instanced: true,
        ..generated
    };
    let full_instanced = frame(instanced, Some(1.0), Some(1.0))?;
    assert_eq!([full_instanced[0], full_instanced[4]], [13248, 2]);
    let fixed = View {
        factor: 1.0,
        ..instanced
    };
    let fixed_generated = frame(fixed, Some(1.0), Some(1.0))?;
    assert_eq!([fixed_generated[1], fixed_generated[4]], [1, 2]);
    assert!(
        fixed_generated[0] * 2 < full_instanced[0],
        "{fixed_generated:?}"
    );
    let same_fixed = frame(
        View {
            distance: 8.0,
            ..fixed
        },
        Some(1.0),
        Some(1.0),
    )?;
    assert_eq!(same_fixed, [fixed_generated[0], 1, 0, 0, 2]);
    eprintln!(
        "Fixed LOD color vertex submissions: {} → {}",
        full_instanced[0], fixed_generated[0]
    );
    let animated_generated = View {
        animated: true,
        ..generated
    };
    assert_eq!(
        frame(animated_generated, Some(1.0), Some(1.0))?[0],
        reduced[0]
    );
    let moved = frame(
        View {
            time: 1.0,
            ..animated_generated
        },
        None,
        None,
    )?;
    assert_eq!(
        moved[..2],
        [reduced[0], 1],
        "the rigid rig keeps its animated transform"
    );
    eprintln!(
        "Automatic LOD color vertex submissions: {} → {}",
        full[0], reduced[0]
    );

    let mut deform_frame = |morph_only, full_detail, time| -> TestResult<_> {
        let mut app = weak.upgrade().ok_or("missing deformed LOD scene")?;
        app.set_deformation(true);
        app.set_automatic(true);
        app.set_animated(false);
        app.set_morph_only(morph_only);
        app.set_full_detail(full_detail);
        app.set_distance(40.0);
        app.set_object_bias(8.0);
        app.set_time(time);
        for (name, value) in [
            ("deformation", Value::Bool(true)),
            ("automatic", Value::Bool(true)),
            ("animated", Value::Bool(false)),
            ("morph-only", Value::Bool(morph_only)),
            ("full-detail", Value::Bool(full_detail)),
            ("distance", Value::Float(40.0)),
            ("object-bias", Value::Float(8.0)),
            ("time", Value::Float(time)),
        ] {
            dynamic.set(name, value)?;
        }
        let hit = app.get_camera_hit();
        let primary = app.get_world_hit();
        assert_eq!(dynamic.get("camera-hit")?, Value::Hit3D(hit.clone()));
        assert_eq!(dynamic.get("world-hit")?, Value::Hit3D(primary.clone()));
        assert_eq!(hit.object_id, "target");
        assert_eq!(hit.row_index, 1);
        assert!(hit.valid && primary.valid);
        let before = renderer.scene_draw_stats();
        let image = aot.render(renderer)?.to_vec();
        let after = renderer.scene_draw_stats();
        assert_eq!(image.as_slice(), interpreted.render(renderer)?);
        if full_detail {
            let (viewport, _) = inspect(&aot)?;
            let Some(xrack_runtime::PropertyRef::SceneObjects(objects)) =
                viewport.properties.get("model")
            else {
                return Err("missing deformed LOD models".into());
            };
            let mesh = &objects
                .iter()
                .find(|object| object.id == "target")
                .ok_or("missing deformed LOD target")?
                .mesh;
            let direct_bytes = (mesh.vertices().len() * xrack_runtime::scene3d::MeshVertex::STRIDE
                + size_of_val(mesh.tangents())
                + mesh.influences().map_or(0, size_of_val)
                + mesh
                    .morph_geometry()
                    .map_or(0, |morph| morph.packed_words().count() * size_of::<u32>()))
                as u64;
            let uploaded = after.mesh_vertex_bytes_uploaded - before.mesh_vertex_bytes_uploaded
                + after.mesh_index_bytes_uploaded
                - before.mesh_index_bytes_uploaded
                + after.mesh_deformation_bytes_uploaded
                - before.mesh_deformation_bytes_uploaded;
            assert_eq!(after.indexed_mesh_uploads - before.indexed_mesh_uploads, 1);
            assert!(
                uploaded > 0 && uploaded * 2 < direct_bytes,
                "{uploaded} vs {direct_bytes}"
            );
            eprintln!(
                "Imported LOD GPU geometry (morph only={morph_only}): {uploaded} bytes indexed vs {direct_bytes} bytes expanded"
            );
        } else if time == 0.0 {
            assert_eq!(after.indexed_mesh_uploads - before.indexed_mesh_uploads, 1);
        } else {
            assert_eq!(
                after.mesh_deformation_bytes_uploaded,
                before.mesh_deformation_bytes_uploaded
            );
        }
        Ok((
            hit,
            primary,
            image,
            after.color_vertices - before.color_vertices,
            after.lod_objects - before.lod_objects,
        ))
    };

    for morph_only in [true, false] {
        let (rest, _, rest_pixels, _, selected) = deform_frame(morph_only, false, 0.0)?;
        assert_eq!(selected, 1);
        let (full_hit, world, _, full, _) = deform_frame(morph_only, true, 1.0)?;
        let (reduced_hit, same_world, moved, reduced, selected) =
            deform_frame(morph_only, false, 1.0)?;
        assert_eq!(selected, 1);
        assert_eq!(full, 4608);
        assert!(reduced * 2 < full, "full={full}, reduced={reduced}");
        assert_ne!(rest_pixels, moved);
        assert!(full_hit.position.z > rest.position.z + 0.27);
        assert!((full_hit.position.z - reduced_hit.position.z).abs() < 0.15);
        assert_eq!(
            world, same_world,
            "world queries retain the high-detail deformed mesh"
        );
        eprintln!(
            "Deformed LOD (morph only={morph_only}) color vertex submissions: {full} → {reduced}"
        );
    }

    let error = xrack_compiler::prepare_preview(
        &source.replace(", auto-lod", ", unsupported-mode"),
        NAME,
        Default::default(),
    )
    .err()
    .ok_or("unknown mesh URL option was accepted")?;
    assert!(error.to_string().contains("expected `auto-lod`"), "{error}");
    Ok(())
}

fn loader_center(png: &[u8]) -> TestResult<[u8; 4]> {
    let image = xrack_assets::decode_png(png)?;
    let offset = (93 * image.size[0] as usize + 160) * 4;
    Ok(image.rgba[offset..offset + 4].try_into()?)
}

// Each loader has its own time budget. Stop drawing a completed viewport
// while the other is still loading. Compare the first mounted images, then
// let the caller advance both backends together on subsequent frames.
fn first_mounted_pair(
    (native, gpu): (&mut PreviewScene, &mut Renderer),
    (preview, live): (&mut PreviewScene, &mut Renderer),
    native_ready: impl Fn() -> bool,
    native_hit: impl Fn() -> bool,
    dynamic: &xrack_interpreter::Instance,
    local_placeholder: Option<[u8; 4]>,
) -> TestResult<Vec<u8>> {
    use std::time::{Duration, Instant};
    let budget = Duration::from_secs(5);
    let mut deadline = Instant::now() + budget;
    let (mut left, mut right) = (None, None);
    loop {
        let waiting_for_both = left.is_none() && right.is_none();
        if left.is_none() {
            let image = native.render_animated(gpu)?;
            let loaded = if local_placeholder.is_some() {
                native_ready()
            } else {
                native_hit()
            };
            if loaded {
                left = Some(image.to_vec());
            } else if let Some(empty) = local_placeholder {
                assert_eq!(loader_center(image)?, empty);
                assert!(!native_hit());
            }
        }
        if right.is_none() {
            let image = preview.render_animated(live)?;
            let loaded = if local_placeholder.is_some() {
                dynamic.get("state")? == Value::String("ready".into())
            } else {
                dynamic.get("hit")? == Value::Bool(true)
            };
            if loaded {
                right = Some(image.to_vec());
            } else if let Some(empty) = local_placeholder {
                assert_eq!(loader_center(image)?, empty);
                assert_eq!(dynamic.get("hit")?, Value::Bool(false));
            }
        }
        if let Some(b) = &right
            && let Some(a) = left.take()
        {
            assert!(&a == b, "first mounted frames differ");
            return Ok(a);
        }
        // Compiling the first mounted scene's PSOs can take longer than
        // the other loader's entire budget. Give that loader its own
        // interval after the first image arrives. This can happen once.
        if waiting_for_both && (left.is_some() || right.is_some()) {
            deadline = Instant::now() + budget;
        }
        assert!(
            Instant::now() < deadline,
            "subscene never mounted (AOT ready {}, interpreter ready {})",
            left.is_some(),
            right.is_some()
        );
        if local_placeholder.is_none() {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

#[test]
fn loader_subscene_follows_component_lifetime_and_input_bindings() -> TestResult {
    use loader_subscene_ui::LoaderSubsceneDemo;
    use xrack_renderer_wgpu::RenderDevice;

    const SOURCE: &str = "examples/puzzle3d/loader_subscene.xr";
    let source = std::fs::read_to_string(SOURCE)?;
    let prepared = xrack_compiler::prepare_preview(&source, SOURCE, Default::default())?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        SOURCE,
        None,
    )?;
    let dynamic = program.create("LoaderSubsceneDemo")?;
    let app = LoaderSubsceneDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut app = weak.upgrade().ok_or("missing loader demo")?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let empty = {
        let left = aot.render_animated(&mut gpu)?;
        let right = interpreted.render_animated(&mut preview_gpu)?;
        assert!(left == right, "initial pending loader frames differ");
        assert_eq!(app.get_state(), "loading");
        assert_eq!(dynamic.get("state")?, Value::String("loading".into()));
        assert!(!app.get_hit());
        assert_eq!(dynamic.get("hit")?, Value::Bool(false));
        loader_center(left)?
    };
    let mounted_image = first_mounted_pair(
        (&mut aot, &mut gpu),
        (&mut interpreted, &mut preview_gpu),
        || app.get_state() == "ready",
        || app.get_hit(),
        &dynamic,
        Some(empty),
    )?;
    let mounted = loader_center(&mounted_image)?;
    assert_ne!(mounted, empty);
    assert!(app.get_hit());
    assert_eq!(dynamic.get("hit")?, Value::Bool(true));
    assert_eq!(app.get_loads(), 1);
    assert_eq!(dynamic.get("loads")?, Value::Int(1));
    {
        let mut draw = |app: &LoaderSubsceneDemo| -> TestResult<_> {
            let left = aot.render_animated(&mut gpu)?;
            let right = interpreted.render_animated(&mut preview_gpu)?;
            assert!(left == right, "AOT and interpreter loader frames differ");
            assert_eq!(dynamic.get("state")?, Value::String(app.get_state().into()));
            assert_eq!(dynamic.get("hit")?, Value::Bool(app.get_hit()));
            assert_eq!(dynamic.get("loads")?, Value::Int(app.get_loads()));
            loader_center(left)
        };

        app.set_offset(4.0);
        dynamic.set("offset", Value::Float(4.0))?;
        assert_eq!(draw(&app)?, empty);
        assert!(!app.get_hit());
        assert_eq!(app.get_loads(), 1);
        app.set_offset(0.0);
        dynamic.set("offset", Value::Float(0.0))?;
        assert_eq!(draw(&app)?, mounted);

        app.set_selected_chunk("sphere".into());
        dynamic.set("selected-chunk", Value::String("sphere".into()))?;
        assert_eq!(draw(&app)?, empty);
        assert!(
            !app.get_hit(),
            "a new pending source must not return the outgoing scene"
        );
        app.set_enabled_scene(false);
        dynamic.set("enabled-scene", Value::Bool(false))?;
        for _ in 0..3 {
            assert_eq!(draw(&app)?, empty);
        }
        assert_eq!(app.get_state(), "null");
        assert_eq!(app.get_loads(), 1);

        app.set_deferred(false);
        dynamic.set("deferred", Value::Bool(false))?;
        app.set_selected_chunk("private-source".into());
        dynamic.set("selected-chunk", Value::String("private-source".into()))?;
        app.set_enabled_scene(true);
        dynamic.set("enabled-scene", Value::Bool(true))?;
        assert_eq!(draw(&app)?, empty);
        assert_eq!(app.get_state(), "ready");
        assert!(!app.get_hit(), "private scene properties are not exported");
    }
    xrack_interpreter::install_external_loader();
    let url = format!("{}#SceneDepot", std::fs::canonicalize(SOURCE)?.display());
    app.set_external_url(url.clone().into());
    dynamic.set("external-url", Value::String(url))?;
    first_mounted_pair(
        (&mut aot, &mut gpu),
        (&mut interpreted, &mut preview_gpu),
        || app.get_state() == "ready",
        || app.get_hit(),
        &dynamic,
        None,
    )?;
    // Verify the second temporal sample as well as the first.
    let left = aot.render_animated(&mut gpu)?;
    assert!(left == interpreted.render_animated(&mut preview_gpu)?);
    assert_eq!(app.get_state(), "ready");
    app.set_enabled_scene(false);
    dynamic.set("enabled-scene", Value::Bool(false))?;
    assert!(aot.render_animated(&mut gpu)? == interpreted.render_animated(&mut preview_gpu)?);
    assert!(!app.get_hit());
    assert_eq!(dynamic.get("hit")?, Value::Bool(false));
    Ok(())
}

#[test]
fn loader3d_mounts_scene_sources_without_rendering_candidate_controls() -> TestResult {
    use loader3d_ui::Loader3DDemo;
    use std::time::{Duration, Instant};
    use xrack_renderer_wgpu::RenderDevice;

    const SOURCE: &str = "examples/puzzle3d/loader3d.xr";
    let source = std::fs::read_to_string(SOURCE)?;
    let prepared = xrack_compiler::prepare_preview(&source, SOURCE, Default::default())?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        SOURCE,
        None,
    )?;
    let dynamic = program.create("Loader3DDemo")?;
    let app = Loader3DDemo::new();
    let weak = app.as_weak();
    let mut aot = PreviewScene::new(Box::new(app));
    let mut interpreted = PreviewScene::new(Box::new(dynamic.clone()));
    let mut app = weak.upgrade().ok_or("missing Loader3D demo")?;
    let authored = app.render();
    assert!(
        !authored
            .children
            .iter()
            .any(|node| node.kind.name() == "Loader3D")
    );
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut gpu = Renderer::with_device(device.clone())?;
    let mut preview_gpu = Renderer::with_device(device)?;
    let empty = {
        let left = aot.render_animated(&mut gpu)?;
        let right = interpreted.render_animated(&mut preview_gpu)?;
        assert!(left == right, "initial pending loader frames differ");
        assert_eq!(app.get_state(), "loading");
        assert_eq!(dynamic.get("state")?, Value::String("loading".into()));
        assert!(!app.get_hit());
        assert_eq!(dynamic.get("hit")?, Value::Bool(false));
        assert!(!app.get_item_ready());
        assert_eq!(dynamic.get("item-ready")?, Value::Bool(false));
        assert_eq!(app.get_progress(), 0.0);
        assert_eq!(dynamic.get("progress")?, Value::Float(0.0));
        loader_center(left)?
    };
    let mounted_image = first_mounted_pair(
        (&mut aot, &mut gpu),
        (&mut interpreted, &mut preview_gpu),
        || app.get_state() == "ready",
        || app.get_hit(),
        &dynamic,
        Some(empty),
    )?;
    let mounted = loader_center(&mounted_image)?;
    let image = xrack_assets::decode_png(&mounted_image)?;
    assert!(
        !image
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| *pixel == [255, 0, 255, 255])
    );
    assert_ne!(mounted, empty);
    assert_eq!(app.get_progress(), 1.0);
    assert_eq!(dynamic.get("progress")?, Value::Float(1.0));
    assert!(app.get_hit());
    assert_eq!(dynamic.get("hit")?, Value::Bool(true));
    assert_eq!(app.get_loads(), 1);
    assert_eq!(dynamic.get("loads")?, Value::Int(1));
    {
        let mut draw = |app: &Loader3DDemo| -> TestResult<_> {
            let left = aot.render_animated(&mut gpu)?;
            let right = interpreted.render_animated(&mut preview_gpu)?;
            assert!(left == right, "AOT and interpreter loader frames differ");
            assert_eq!(dynamic.get("state")?, Value::String(app.get_state().into()));
            assert_eq!(dynamic.get("hit")?, Value::Bool(app.get_hit()));
            assert_eq!(dynamic.get("loads")?, Value::Int(app.get_loads()));
            loader_center(left)
        };

        assert!(app.get_item_ready());
        assert_eq!(dynamic.get("item-ready")?, Value::Bool(true));
        app.invoke_remember();
        dynamic.invoke("remember", &[])?;
        assert!(app.get_remembered_mounted());
        assert_eq!(dynamic.get("remembered-mounted")?, Value::Bool(true));
        app.invoke_adjust(4.0);
        dynamic.invoke("adjust", &[Value::Float(4.0)])?;
        assert!(app.get_wrote());
        assert_eq!(dynamic.get("wrote")?, Value::Bool(true));
        assert_eq!(app.get_remembered_shift(), 4.0);
        assert_eq!(dynamic.get("remembered-shift")?, Value::Float(4.0));
        assert_eq!(app.get_shift_result(), 4.0);
        assert_eq!(dynamic.get("shift-result")?, Value::Float(4.0));
        assert_eq!(draw(&app)?, empty);
        assert_eq!(app.get_loads(), 1);
        app.invoke_adjust(0.0);
        dynamic.invoke("adjust", &[Value::Float(0.0)])?;
        assert_eq!(draw(&app)?, mounted);

        app.set_capture_selection(true);
        dynamic.set("capture-selection", Value::Bool(true))?;
        let empty_selection = draw(&app)?;
        let original_node = app.get_current_node();
        let Value::String(original_dynamic_node) = dynamic.get("current-node")? else {
            return Err("missing interpreted loader node reference".into());
        };
        assert!(!original_node.is_empty() && !original_dynamic_node.is_empty());
        app.set_selected_node(original_node.clone());
        dynamic.set(
            "selected-node",
            Value::String(original_dynamic_node.clone()),
        )?;
        assert_ne!(draw(&app)?, empty_selection);
        app.set_capture_selection(false);
        dynamic.set("capture-selection", Value::Bool(false))?;

        app.set_offset(4.0);
        dynamic.set("offset", Value::Float(4.0))?;
        assert_eq!(draw(&app)?, empty);
        assert!(!app.get_hit());
        assert_eq!(app.get_loads(), 1);
        app.set_offset(0.0);
        dynamic.set("offset", Value::Float(0.0))?;
        assert_eq!(draw(&app)?, mounted);

        app.set_placement_x(4.0);
        dynamic.set("placement-x", Value::Float(4.0))?;
        assert_eq!(draw(&app)?, empty);
        assert!(!app.get_hit());
        assert_eq!(app.get_loads(), 1);
        app.set_placement_x(0.0);
        dynamic.set("placement-x", Value::Float(0.0))?;
        assert_eq!(draw(&app)?, mounted);

        app.set_selected_chunk("sphere".into());
        dynamic.set("selected-chunk", Value::String("sphere".into()))?;
        assert!(!app.get_remembered_mounted());
        assert_eq!(dynamic.get("remembered-mounted")?, Value::Bool(false));
        assert_eq!(app.get_remembered_shift(), -1.0);
        assert_eq!(dynamic.get("remembered-shift")?, Value::Float(-1.0));
        assert_eq!(draw(&app)?, empty);
        assert!(
            !app.get_hit(),
            "a new pending source must not return the outgoing scene"
        );
        app.set_enabled_scene(false);
        dynamic.set("enabled-scene", Value::Bool(false))?;
        for _ in 0..3 {
            assert_eq!(draw(&app)?, empty);
        }
        assert_eq!(app.get_state(), "null");
        assert_eq!(app.get_loads(), 1);

        app.set_deferred(false);
        dynamic.set("deferred", Value::Bool(false))?;
        app.set_selected_chunk("missing".into());
        dynamic.set("selected-chunk", Value::String("missing".into()))?;
        app.set_enabled_scene(true);
        dynamic.set("enabled-scene", Value::Bool(true))?;
        assert_eq!(draw(&app)?, empty);
        assert_eq!(app.get_state(), "error");
        assert_eq!(app.get_loads(), 1);

        app.set_selected_chunk("sphere".into());
        dynamic.set("selected-chunk", Value::String("sphere".into()))?;
        assert_ne!(draw(&app)?, empty);
        assert_eq!(app.get_state(), "ready");
        assert_eq!(app.get_loads(), 2);
        assert!(app.get_item_ready());
        assert!(!app.get_remembered_mounted());
        app.invoke_adjust(900.0);
        dynamic.invoke("adjust", &[Value::Float(900.0)])?;
        assert!(!app.get_wrote());
        assert_eq!(dynamic.get("wrote")?, Value::Bool(false));
        assert_eq!(app.get_shift_result(), -1.0);
        assert_eq!(dynamic.get("shift-result")?, Value::Float(-1.0));
        assert!(app.get_hit());

        app.set_capture_selection(true);
        dynamic.set("capture-selection", Value::Bool(true))?;
        assert_eq!(
            draw(&app)?,
            empty_selection,
            "a replaced Loader3D mount invalidates the old selection"
        );
        let replacement = app.get_current_node();
        let Value::String(dynamic_replacement) = dynamic.get("current-node")? else {
            return Err("missing interpreted replacement node reference".into());
        };
        assert_ne!(replacement, original_node);
        assert_ne!(dynamic_replacement, original_dynamic_node);
        app.set_selected_node(replacement);
        dynamic.set("selected-node", Value::String(dynamic_replacement))?;
        assert_ne!(draw(&app)?, empty_selection);
        app.set_capture_selection(false);
        dynamic.set("capture-selection", Value::Bool(false))?;

        app.set_placement_x(4.0);
        dynamic.set("placement-x", Value::Float(4.0))?;
        assert_eq!(draw(&app)?, empty);
        assert!(!app.get_hit());
        assert_eq!(app.get_loads(), 2);
        app.set_placement_x(0.0);
        dynamic.set("placement-x", Value::Float(0.0))?;
        assert_ne!(draw(&app)?, empty);
    }
    xrack_interpreter::install_external_loader();
    let url = format!("{}#SceneDepot", std::fs::canonicalize(SOURCE)?.display());
    app.set_external_url(url.clone().into());
    dynamic.set("external-url", Value::String(url))?;
    first_mounted_pair(
        (&mut aot, &mut gpu),
        (&mut interpreted, &mut preview_gpu),
        || app.get_state() == "ready",
        || app.get_hit(),
        &dynamic,
        None,
    )?;
    // Verify the second temporal sample as well as the first.
    let left = aot.render_animated(&mut gpu)?;
    assert!(left == interpreted.render_animated(&mut preview_gpu)?);
    assert_eq!(app.get_state(), "ready");
    assert_eq!(app.get_loads(), 3);
    assert_eq!(dynamic.get("loads")?, Value::Int(3));
    assert_eq!(app.get_progress(), 1.0);
    assert_eq!(dynamic.get("progress")?, Value::Float(1.0));
    app.set_placement_x(4.0);
    dynamic.set("placement-x", Value::Float(4.0))?;
    let moved = aot.render_animated(&mut gpu)?;
    assert!(moved == interpreted.render_animated(&mut preview_gpu)?);
    assert_eq!(loader_center(moved)?, empty);
    assert!(!app.get_hit());
    assert_eq!(dynamic.get("hit")?, Value::Bool(false));
    assert_eq!(app.get_loads(), 3);
    app.set_placement_x(0.0);
    dynamic.set("placement-x", Value::Float(0.0))?;
    let invalid = format!("{}#NoSceneDepot", std::fs::canonicalize(SOURCE)?.display());
    app.set_external_url(invalid.clone());
    dynamic.set("external-url", Value::String(invalid))?;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        aot.render_animated(&mut gpu)?;
        interpreted.render_animated(&mut preview_gpu)?;
        if app.get_state() == "error" && dynamic.get("state")? == Value::String("error".into()) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "expected an error for a component without a scene"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!app.get_hit());
    assert_eq!(dynamic.get("hit")?, Value::Bool(false));
    assert_eq!(app.get_loads(), 3);
    app.set_enabled_scene(false);
    dynamic.set("enabled-scene", Value::Bool(false))?;
    assert!(aot.render_animated(&mut gpu)? == interpreted.render_animated(&mut preview_gpu)?);
    assert!(!app.get_hit());
    assert_eq!(dynamic.get("hit")?, Value::Bool(false));
    Ok(())
}

fn exercise_native_gpu_visibility(multiple: bool, short: bool) -> TestResult {
    use scene3d_model_ui::{CameraRow, CullScene};
    use xrack_runtime::{Color, RecordList};
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    // The last tie and the unaligned final run must survive the historical
    // 4096-node boundary in both the CPU reference and the GPU projection.
    let count = if short {
        3137
    } else if multiple {
        8191u32
    } else {
        4095
    };
    let flags = renderer.adapter.get_downlevel_capabilities().flags;
    let limits = renderer.device.limits();
    let supported = flags
        .contains(wgpu::DownlevelFlags::INDIRECT_EXECUTION | wgpu::DownlevelFlags::COMPUTE_SHADERS)
        && limits.max_storage_buffer_binding_size >= u64::from(count) * INSTANCE_BYTES
        && limits.max_storage_buffers_per_shader_stage >= 3
        && limits.max_compute_invocations_per_workgroup >= 32
        && limits.max_compute_workgroup_size_x >= 32
        && limits.max_compute_workgroups_per_dimension >= count.div_ceil(32) + 5;
    let preview = xrack_compiler::prepare_preview(
        include_str!("scene3d_model.xr"),
        "tests/scene3d/scene3d_model.xr",
        Default::default(),
    )?;
    let (fixture, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &preview.module,
        "tests/scene3d/scene3d_model.xr",
        None,
    )?;
    let camera = |x: f64| CameraRow {
        id: "view".into(),
        x,
        z: 8.,
        visible: true,
        scale_x: 1.,
        scale_y: 1.,
        scale_z: 1.,
        camera_kind: "orthographic".into(),
        camera_height: 8.,
        camera_near: 0.1,
        camera_far: 40.,
        camera_fov: 45.,
        ..Default::default()
    };
    let mut generated = CullScene::new();
    let dynamic = fixture.create("CullScene")?;
    let material = generated.get_pbr_mesh();
    let Value::String(live_material) = dynamic.get("pbr-mesh")? else {
        return Err("missing PBR fixture".into());
    };
    let mut rows = vec![camera(0.)];
    for i in 0..count {
        rows.push(CameraRow {
            // Three non-aligned splits. The same PBR mesh occurs in two
            // separate runs with an intervening sphere. The tail ties row 0.
            mesh: match i {
                _ if short && i / 31 % 2 == 1 => "primitive:sphere".into(),
                101..=148 | 2047..=2051 if multiple => material.clone(),
                149..=2046 if multiple => "primitive:sphere".into(),
                _ => "primitive:box".into(),
            },
            visible: true,
            x: match i {
                i if i == 0 || i == count - 1 => 0.,
                1 => 4.03,
                _ if i % 3 == 1 => 40.,
                _ => (i % 50) as f64 * 0.13 - 3.1,
            },
            y: if i == 0 || i == count - 1 {
                0.
            } else {
                (i / 50) as f64 * 0.08 - 3.
            },
            z: match i {
                i if i == 0 || i == count - 1 => 1.,
                2 => -50.,
                3 => 10.,
                _ => 0.,
            },
            scale_x: 0.13,
            scale_y: 0.13,
            scale_z: 0.13,
            yaw: (i % 11) as f64 * 4.,
            color: if i % 4 == 0 {
                Color(0xee4422ff)
            } else {
                Color(0x33eeaaff)
            },
            ..Default::default()
        });
    }
    let records = RecordList::new(
        "CameraRow",
        rows.iter()
            .map(|row| {
                if multiple && row.mesh == material {
                    camera_record(&CameraRow {
                        mesh: live_material.clone(),
                        ..row.clone()
                    })
                } else {
                    camera_record(row)
                }
            })
            .collect(),
    );
    let model = VecModel::from(rows);
    generated.bind_model_actors(model.clone());
    let weak = generated.as_weak();
    dynamic.set("actors", Value::RecordList(records.clone()))?;
    let mut aot = PreviewScene::new(Box::new(generated));
    let mut interpreter = PreviewScene::new(Box::new(dynamic.clone()));
    let mut last = None;
    for x in [0., 40., 100., 0.] {
        model.set_row(0, camera(x));
        records.model().set_row(0, camera_record(&camera(x)));
        let mut reference = None;
        let mut direct_parts = 0;
        for enabled in [false, true] {
            weak.upgrade().ok_or("scene dropped")?.set_cull(enabled);
            dynamic.set("cull", Value::Bool(enabled))?;
            let before = renderer.scene_draw_stats();
            let image = aot.render(&mut renderer)?.to_vec();
            let after = renderer.scene_draw_stats();
            assert!(
                image == interpreter.render(&mut renderer)?,
                "backend mismatch at {x}"
            );
            if enabled && supported {
                assert_eq!(
                    after.gpu_frustum_dispatches - before.gpu_frustum_dispatches,
                    1,
                    "{after:?}"
                );
                assert_eq!(
                    after.gpu_frustum_candidates - before.gpu_frustum_candidates,
                    u64::from(count)
                );
                assert_eq!(
                    after.gpu_fused_frustum_dispatches - before.gpu_fused_frustum_dispatches,
                    u64::from(short && limits.max_storage_buffers_per_shader_stage >= 4)
                );
                let runs = if short {
                    u64::from(count.div_ceil(31))
                } else if multiple {
                    5
                } else {
                    1
                };
                assert_eq!(after.gpu_frustum_batches - before.gpu_frustum_batches, runs);
                if multiple {
                    assert!(direct_parts > runs, "PBR parts missing: {direct_parts}");
                }
                assert_eq!(
                    after.gpu_indirect_draws - before.gpu_indirect_draws,
                    direct_parts
                );
                assert_eq!(
                    after.gpu_compaction_mask_bytes,
                    before.gpu_compaction_mask_bytes
                );
            } else {
                assert_eq!(before.gpu_indirect_draws, after.gpu_indirect_draws);
                direct_parts = after.color_draws - before.color_draws;
            }
            if let Some(original) = &reference {
                assert!(*original == image, "indirect mismatch at {x}");
            } else {
                assert!(last.as_ref() != Some(&image));
                last = Some(image.clone());
                reference = Some(image);
            }
        }
    }
    Ok(())
}
