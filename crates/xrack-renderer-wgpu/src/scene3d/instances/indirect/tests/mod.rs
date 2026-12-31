use super::*;
#[cfg(not(target_family = "wasm"))]
mod compiler;
#[cfg(not(target_family = "wasm"))]
mod dispatch;
#[cfg(not(target_family = "wasm"))]
mod frame_graph;
#[cfg(not(target_family = "wasm"))]
mod highlights;
#[cfg(all(xrg_live, not(target_family = "wasm")))]
mod mixed;
#[cfg(not(target_family = "wasm"))]
mod screen;
use crate::Renderer;
use std::time::Instant;
use xrack_layout::Interaction;
use xrack_runtime::{Length, Node, RecordList, RecordValue, Value, scene3d::record_objects};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn scene(count: usize, moved: bool) -> Node {
    with_data(count, moved, false)
}
fn with_data(count: usize, moved: bool, custom: bool) -> Node {
    with_moved_row(count, moved.then_some(7), custom)
}
fn with_moved_row(count: usize, moved: Option<usize>, custom: bool) -> Node {
    build_scene(count, moved, custom, false)
}
fn build_scene(count: usize, moved: Option<usize>, custom: bool, centered: bool) -> Node {
    let records = (0..count)
        .map(|i| {
            // Different geometry and mirrored winding create both short and
            // long material ranges. Alternating visibility makes many CPU runs.
            let sphere = (31..48).contains(&i) || (600..616).contains(&i);
            let far = !centered && i % 3 == 0;
            let x = if centered {
                0.
            } else if far {
                32.
            } else {
                (i % 67) as f64 * 0.118 - 3.8
            };
            let x = if moved == Some(i) { x + 0.6 } else { x };
            let tint = if i % 5 == 0 {
                Color(0xff3355ff)
            } else {
                Color(0x44ffccff)
            };
            RecordValue::new(
                "Row",
                [
                    ("id", Value::String(format!("unit-{i}"))),
                    (
                        "mesh",
                        Value::String(
                            if sphere {
                                "primitive:sphere"
                            } else {
                                "primitive:box"
                            }
                            .into(),
                        ),
                    ),
                    ("x", Value::Float(x)),
                    (
                        "y",
                        Value::Float(if centered {
                            0.
                        } else {
                            (i / 67) as f64 * 0.132 - 1.85
                        }),
                    ),
                    ("z", Value::Float((i % 7) as f64 * 0.018)),
                    ("yaw", Value::Float(0.)),
                    ("pitch", Value::Float(0.)),
                    ("roll", Value::Float(0.)),
                    ("scale-x", Value::Float(if i < 32 { -0.09 } else { 0.09 })),
                    ("scale-y", Value::Float(0.09)),
                    ("scale-z", Value::Float(0.09)),
                    ("color", Value::Color(tint)),
                ]
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .chain((custom && i == 41).then(|| {
                    (
                        "instance-data".to_string(),
                        Value::Record(RecordValue::new(
                            "Data",
                            [("x".to_string(), Value::Float(3.))].into_iter().collect(),
                        )),
                    )
                }))
                .collect(),
            )
        })
        .collect();
    let model = record_objects(&RecordList::new("Row", records), |_| None, |_| None);
    let mut view = Node::new("SceneView3D", None);
    view.properties.insert("width", Length(640.).into());
    view.properties.insert("height", Length(360.).into());
    view.properties.insert("camera-distance", Value::Float(9.));
    view.properties.insert("camera-pitch", Value::Float(2.));
    view.properties.insert("model", Value::SceneObjects(model));
    let mut window = Node::new("Window", None);
    window.children.push(view);
    window
}
fn setup() -> Result<Renderer> {
    Ok(pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?)
}
fn camera(node: &mut Node, yaw: f64, cull: bool) {
    let properties = &mut node.children[0].properties;
    properties.insert("frustum-culling", Value::Bool(cull));
    properties.insert("camera-yaw", Value::Float(yaw));
}

fn table_scene(
    table: &xrack_runtime::InstanceTable3D,
    x: f64,
    yaw: f64,
    sx: f64,
    tint: Color,
) -> Node {
    let record = RecordValue::new(
        "Group",
        [
            ("id", Value::String("group".to_owned())),
            ("mesh", Value::String("primitive:box".to_owned())),
            ("instance-table", Value::InstanceTable3D(table.clone())),
            ("x", Value::Float(x)),
            ("y", Value::Float(0.)),
            ("z", Value::Float(0.)),
            ("yaw", Value::Float(yaw)),
            ("pitch", Value::Float(0.)),
            ("roll", Value::Float(0.)),
            ("scale-x", Value::Float(sx)),
            ("scale-y", Value::Float(1.)),
            ("scale-z", Value::Float(1.)),
            ("color", Value::Color(tint)),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect(),
    );
    let model = record_objects(&RecordList::new("Group", vec![record]), |_| None, |_| None);
    let mut window = scene(1, false);
    window.children[0]
        .properties
        .insert("model", Value::SceneObjects(model));
    window
}

#[test]
fn parent_transform_composition_matches_cold_rows_and_resets_after_rotation() -> Result<()> {
    use xrack_runtime::InstanceTable3D;
    let table = InstanceTable3D::from_rows((0..1024).map(|i| {
        [
            [0.08, 0., 0., (i % 32) as f32 * 0.13 - 2.],
            [0., 0.08, 0., (i / 32) as f32 * 0.09 - 1.4],
            [0., 0., 0.08, 0.],
            [1., 0.4, 0.3, 1.],
            [0.; 4],
        ]
    }))
    .unwrap();
    let scene_at = |x, yaw, sx, tint| table_scene(&table, x, yaw, sx, tint);
    let mut renderer = setup()?;
    if !super::super::super::instance_compact::eligible(&renderer.device, 1024 * INSTANCE_STRIDE)
        || !renderer
            .adapter
            .get_downlevel_capabilities()
            .flags
            .contains(wgpu::DownlevelFlags::COMPUTE_SHADERS)
    {
        return Ok(());
    }
    let white = Color(0xffffffff);
    let input = Interaction::default();
    let mut prior = None;
    for (i, (x, angle, scale, color)) in [
        (0., 0., 1., white),
        (0.5, 0., 1., white),
        (-0.3, 32., 1.25, white),
        (-0.2, 0., 1., white),
        (0.1, 0., 1., Color(0x0099ffff)),
    ]
    .into_iter()
    .enumerate()
    {
        let node = scene_at(x, angle, scale, color);
        let before = renderer.scene_draw_stats();
        let actual = renderer.snapshot(&node, 640, 360, 1., &input)?.rgba;
        let after = renderer.scene_draw_stats();
        let Some(Value::SceneObjects(model)) = node.children[0].properties.get("model") else {
            panic!("scene")
        };
        let objects = model.objects();
        let rows = objects[511].transform_rows();
        for (dx, layers) in [(0., None), (100., None), (0., Some(0))] {
            use xrack_runtime::{Point3D, Vector3D, scene3d::ray_hit};
            let origin = Point3D::new(f64::from(rows[0][3]) + dx, rows[1][3].into(), 5.);
            let direction = Vector3D::new(0., 0., -1.);
            let cpu = ray_hit(objects, origin, direction, 100., layers);
            assert_eq!(cpu.valid, dx == 0. && layers.is_none());
            let mut pick = renderer.pick_instances(objects, origin, direction, 100., layers);
            assert!(
                pick.uses_gpu(),
                "missing resident instance stream on frame {i}"
            );
            renderer.device.poll(wgpu::PollType::wait_indefinitely())?;
            assert_eq!(pick.poll(), std::task::Poll::Ready(cpu));
            assert!(pick.candidate_count().unwrap() < 8);
        }
        let expected = setup()?.snapshot(&node, 640, 360, 1., &input)?.rgba;
        assert_eq!(
            after.gpu_parent_dispatches - before.gpu_parent_dispatches,
            u64::from((1..4).contains(&i)),
            "frame {i}"
        );
        if i == 1 {
            assert_eq!(
                after.gpu_local_transform_bytes - before.gpu_local_transform_bytes,
                1024 * 48
            );
        }
        if i == 2 || i == 3 {
            assert_eq!(
                after.gpu_local_transform_bytes,
                before.gpu_local_transform_bytes
            );
        }
        assert!(
            prior.as_ref() != Some(&actual),
            "pose not updated on frame {i}"
        );
        if angle == 0. {
            assert!(expected == actual, "frame {i}");
        } else {
            // Metal can fuse multiply-adds at a triangle edge.
            let changed = actual
                .chunks_exact(4)
                .zip(expected.chunks_exact(4))
                .filter(|(a, b)| a != b)
                .count();
            assert!(
                changed < 64,
                "{changed} differing pixels after affine composition"
            );
        }
        prior = Some(actual);
    }
    Ok(())
}

#[test]
fn single_bounce_msaa_matches_general_composite_across_layouts() -> Result<()> {
    use crate::scene3d::multisampling::SampleCount;
    let mut renderer = setup()?;
    if !renderer
        .scene3d
        .sample_support
        .compact_diffuse(SampleCount::X4)
    {
        return Ok(());
    }
    renderer.set_render_quality(crate::RenderQuality::Native);
    let mut window = scene(360, false);
    let view = &mut window.children[0];
    view.set_property("screen-space-global-illumination", Value::Bool(true));
    view.set_property("multisampling", Value::Bool(true));
    view.set_property("ray-tracing", Value::Bool(false));
    view.set_property("ssgi-simulated-bounce-enabled", Value::Bool(false));
    view.set_property("scene-background", Value::Color(Color(0x172b44ff)));
    let input = Interaction::default();
    for compact in [true, false] {
        if !compact {
            renderer.scene3d.sample_support.disable_compact_diffuse();
        }
        for yaw in [0., 21.] {
            camera(&mut window, yaw, true);
            let before = renderer.scene_draw_stats();
            renderer.scene3d.screen_lighting.force_general_composite = true;
            let expected = renderer.snapshot(&window, 640, 360, 1., &input)?.rgba;
            renderer.scene3d.screen_lighting.force_general_composite = false;
            let actual = renderer.snapshot(&window, 640, 360, 1., &input)?.rgba;
            let after = renderer.scene_draw_stats();
            assert_eq!(after.last_sample_count, 4);
            assert_eq!(
                after.screen_indirect_resolves - before.screen_indirect_resolves,
                2
            );
            assert_eq!(
                after.screen_indirect_bounce_passes,
                before.screen_indirect_bounce_passes
            );
            assert!(
                actual == expected,
                "single bounce mismatch at {yaw}, compact={compact}"
            );
        }
    }
    Ok(())
}

#[test]
fn compact_diffuse_msaa_matches_full_metadata() -> Result<()> {
    use crate::scene3d::multisampling::SampleCount;
    let mut renderer = setup()?;
    if !renderer
        .scene3d
        .sample_support
        .compact_diffuse(SampleCount::X4)
    {
        return Ok(());
    }
    let mut window = scene(360, false);
    let view = &mut window.children[0];
    view.set_property("screen-space-global-illumination", Value::Bool(true));
    view.set_property("ssgi-simulated-bounce-enabled", Value::Bool(true));
    view.set_property("multisampling", Value::Bool(true));
    view.set_property("scene-background", Value::Color(Color(0x172b44ff)));
    renderer.set_render_quality(crate::RenderQuality::Native);
    let input = Interaction::default();
    let render = |renderer: &mut Renderer| -> Result<Vec<u8>> {
        let before = renderer.scene_draw_stats().screen_indirect_resolves;
        let pixels = renderer.snapshot(&window, 640, 360, 1., &input)?.rgba;
        let stats = renderer.scene_draw_stats();
        assert_eq!(stats.last_sample_count, 4);
        assert!(stats.screen_indirect_resolves > before);
        Ok(pixels)
    };
    // Native ray queries can contribute temporally accumulated lighting
    // even to a static view. Compare matching frames with separate histories.
    let mut full = setup()?;
    full.set_render_quality(crate::RenderQuality::Native);
    full.scene3d.sample_support.disable_compact_diffuse();
    for frame in 0..2 {
        let compact = render(&mut renderer)?;
        let reference = render(&mut full)?;
        assert!(reference.chunks_exact(4).any(|p| p != &reference[..4]));
        assert!(
            compact == reference,
            "diffuse packing changed frame {frame}"
        );
    }
    // Exercise a live switch on the same device with a deterministic raster view.
    window.children[0].set_property("ray-tracing", Value::Bool(false));
    camera(&mut window, 6., true);
    let compact = renderer.snapshot(&window, 640, 360, 1., &input)?.rgba;
    renderer.scene3d.sample_support.disable_compact_diffuse();
    let reference = renderer.snapshot(&window, 640, 360, 1., &input)?.rgba;
    assert!(
        compact == reference,
        "diffuse layout switch changed the MSAA output"
    );
    Ok(())
}

#[test]
fn fused_supersampling_preserves_half_float_rounding_and_skips_effects() -> Result<()> {
    let mut renderer = setup()?;
    if renderer.device.adapter_info().backend != wgpu::Backend::Metal {
        return Ok(());
    }
    let mut window = scene(160, false);
    let properties = &mut window.children[0].properties;
    properties.insert("width", Length(768.).into());
    properties.insert("height", Length(432.).into());
    properties.insert("scene-background", Value::Color(Color(0x182432ff)));
    properties.insert(
        "scene-tone-map",
        Value::SceneToneMap(xrack_runtime::SceneToneMap::None),
    );
    let input = Interaction::default();
    renderer.set_render_quality(crate::RenderQuality::Native);
    for (scale, brightness) in [(2., 1.), (1.55, 1.), (2., 0.7)] {
        let properties = &mut window.children[0].properties;
        properties.insert("supersampling", Value::Float(scale));
        properties.insert("scene-brightness", Value::Float(brightness));
        renderer.scene3d.postprocess.area_override = Some(false);
        let baseline = renderer.snapshot(&window, 768, 432, 1., &input)?.rgba;
        let stable = renderer.snapshot(&window, 768, 432, 1., &input)?.rgba;
        let before = renderer.scene_draw_stats();
        renderer.scene3d.postprocess.area_override = Some(true);
        let actual = renderer.snapshot(&window, 768, 432, 1., &input)?.rgba;
        let after = renderer.scene_draw_stats();
        assert_eq!(
            after.fused_display_resolves - before.fused_display_resolves,
            u64::from(brightness == 1.)
        );
        assert!(
            baseline == stable,
            "reference output changed between identical renders"
        );
        assert!(
            stable == actual,
            "different display pixels at {scale}/{brightness}"
        );
    }
    Ok(())
}

#[test]
fn reconstruction_preserves_hdr_bloom_and_focus_on_explicit_requests() -> Result<()> {
    let mut renderer = setup()?;
    let mut window = scene(256, false);
    let props = &mut window.children[0].properties;
    props.insert("width", Length(1280.).into());
    props.insert("height", Length(720.).into());
    props.insert("scene-hdr", Value::Bool(true));
    props.insert("scene-background", Value::Color(Color(0x283344ff)));
    props.insert("ray-tracing", Value::Bool(false));
    props.insert("scene-exposure", Value::Float(1.25));
    props.insert("bloom", Value::Bool(true));
    props.insert("depth-of-field", Value::Bool(true));
    let requested = matches!(
        std::env::var("XRACK_UPSCALER").as_deref(),
        Ok("dlss" | "temporal")
    );
    renderer.set_render_quality(crate::RenderQuality::Quality);
    for msaa in [false, true] {
        window.children[0].set_property("multisampling", Value::Bool(msaa));
        camera(&mut window, if msaa { 4. } else { 0. }, true);
        let before = renderer.scene_draw_stats();
        let shot = renderer.snapshot(&window, 1280, 720, 1., &Interaction::default())?;
        let after = renderer.scene_draw_stats();
        assert_eq!(shot.rgba.len(), 1280 * 720 * 4);
        assert!(shot.rgba.chunks_exact(4).any(|p| p != &shot.rgba[..4]));
        assert_eq!(
            after.reconstructed_frames - before.reconstructed_frames,
            u64::from(requested)
        );
        assert_eq!(after.last_raster_size != [1280, 720], requested);
        assert!(after.depth_of_field_passes > before.depth_of_field_passes);
        assert!(after.bloom_passes > before.bloom_passes);
        assert!(after.display_resolves > before.display_resolves);
    }
    Ok(())
}

#[test]
#[ignore = "requires a graphics adapter for simultaneous viewport reconstruction"]
fn render_feature_reconstruction_keeps_view_histories_independent() -> Result<()> {
    use crate::{RenderFeature, RenderQuality, register_render_feature};
    let mut renderer = setup()?;
    renderer.set_render_quality(RenderQuality::Native);
    let _top = register_render_feature(
        "quality/top",
        RenderFeature::temporal_reconstruction(RenderQuality::Balanced),
    )?;
    let _bottom = register_render_feature(
        "quality/bottom",
        RenderFeature::temporal_reconstruction(RenderQuality::Quality),
    )?;
    let mut root = scene(256, false);
    let top = &mut root.children[0];
    top.set_property("width", Length(1280.).into());
    top.set_property("height", Length(720.).into());
    top.set_property(
        "scene-tone-map",
        Value::SceneToneMap(xrack_runtime::SceneToneMap::None),
    );
    top.set_property("ray-tracing", Value::Bool(false));
    top.set_property(
        "render-extensions",
        Value::StringList(vec!["quality/top".into()]),
    );
    let mut bottom = top.clone();
    bottom.set_property("y", Length(720.).into());
    bottom.set_property("camera-yaw", Value::Float(36.));
    bottom.set_property("scene-background", Value::Color(Color(0x481a59ff)));
    bottom.set_property(
        "render-extensions",
        Value::StringList(vec!["quality/bottom".into()]),
    );
    root.children.push(bottom);
    let input = Interaction::default();
    let draw = |renderer: &mut Renderer, root: &Node, count, reused| -> Result<()> {
        let before = renderer.scene_draw_stats();
        let image = renderer.snapshot(root, 1280, 1440, 1., &input)?;
        let after = renderer.scene_draw_stats();
        assert_eq!(
            after.reconstructed_frames - before.reconstructed_frames,
            count
        );
        assert_eq!(after.history_frames - before.history_frames, reused);
        assert_eq!(
            after.motion_reconstruction_frames - before.motion_reconstruction_frames,
            reused
        );
        let (first, second) = image.rgba.split_at(1280 * 720 * 4);
        assert_ne!(&first[..4], &second[..4]);
        Ok(())
    };
    draw(&mut renderer, &root, 2, 0)?;
    draw(&mut renderer, &root, 2, 2)?;
    let both = renderer.scene3d.reconstruction.history_bytes();
    assert!(both >= (960 * 540 + 1088 * 612) * 16);
    assert!(renderer.frame_cache_usage().viewport_bytes >= both);
    let trimmed = renderer.scene3d.reconstruction.trim_history(both - 1);
    assert!(trimmed > 0 && trimmed < both);
    draw(&mut renderer, &root, 2, 1)?;
    root.children[0].set_property("camera-yaw", Value::Float(64.));
    draw(&mut renderer, &root, 2, 1)?;
    root.children[1].set_property("scene-effect-history-revision", Value::Int(7));
    draw(&mut renderer, &root, 2, 1)?;
    root.children[0].set_property("visible", Value::Bool(false));
    draw(&mut renderer, &root, 1, 1)?;
    assert!(renderer.scene3d.reconstruction.history_bytes() < both);
    root.children[0].set_property("visible", Value::Bool(true));
    draw(&mut renderer, &root, 2, 1)?;
    renderer.scene3d.reconstruction.finish(false);
    assert_eq!(renderer.scene3d.reconstruction.history_bytes(), 0);
    draw(&mut renderer, &root, 2, 0)?;
    if renderer
        .device
        .features()
        .contains(wgpu::Features::TIMESTAMP_QUERY)
    {
        renderer.set_render_quality(RenderQuality::Auto);
        for view in &mut root.children {
            view.set_property("render-extensions", Value::StringList(Vec::new()));
            view.set_property("cache-rendering", Value::Bool(false));
        }
        let before = renderer.scene_draw_stats().scale_samples;
        for _ in 0..6 {
            renderer.snapshot(&root, 1280, 1440, 1., &input)?;
            renderer.device.poll(wgpu::PollType::wait_indefinitely())?;
        }
        let received = renderer.scene_draw_stats().scale_samples - before;
        println!("two automatic viewports received {received} timestamp samples");
        assert!((2..=12).contains(&received));
    }
    Ok(())
}

#[test]
fn reconstruction_uses_motion_and_discards_old_depth_on_cuts_and_preset_changes() -> Result<()> {
    use crate::RenderQuality;
    let mut renderer = setup()?;
    let mut window = scene(256, false);
    let mut draw = |quality, moved, yaw| {
        let model = scene(256, moved);
        window.children[0] = model.children[0].clone();
        let props = &mut window.children[0].properties;
        props.insert("width", Length(1280.).into());
        props.insert("height", Length(720.).into());
        props.insert("scene-background", Value::Color(Color(0x131f26ff)));
        props.insert(
            "scene-tone-map",
            Value::SceneToneMap(xrack_runtime::SceneToneMap::None),
        );
        camera(&mut window, yaw, true);
        renderer.set_render_quality(quality);
        let before = renderer.scene_draw_stats();
        let rgba = renderer
            .snapshot(&window, 1280, 720, 1., &Interaction::default())?
            .rgba;
        let after = renderer.scene_draw_stats();
        assert!(rgba.chunks_exact(4).any(|px| px != &rgba[..4]));
        Ok::<_, Box<dyn std::error::Error>>((
            after.last_raster_size,
            after.motion_vector_draws - before.motion_vector_draws,
            after.motion_reconstruction_frames - before.motion_reconstruction_frames,
        ))
    };
    let first = draw(RenderQuality::Balanced, false, 1.)?;
    assert_eq!(first.0, [960, 540]);
    assert!(first.1 > 0);
    assert_eq!(first.2, 0);
    assert_eq!(draw(RenderQuality::Balanced, true, 1.)?.2, 1);
    assert_eq!(draw(RenderQuality::Balanced, true, 52.)?.2, 0);
    assert_eq!(draw(RenderQuality::Quality, true, 52.)?.0, [1088, 612]);
    assert_eq!(
        draw(RenderQuality::Performance, true, 52.)?,
        ([768, 432], 0, 0)
    );
    assert_eq!(draw(RenderQuality::Native, true, 52.)?, ([1280, 720], 0, 0));
    Ok(())
}

#[test]
fn split_visibility_handles_odd_runs_and_layout_changes() -> Result<()> {
    let mut renderer = setup()?;
    if !supported(&renderer.device, 2048 * INSTANCE_STRIDE) {
        return Ok(());
    }
    let mut previous = None;
    for (count, moved) in [(2048, false), (2048, true), (1579, true)] {
        let mut window = scene(count, moved);
        for yaw in [1., 11., -4.] {
            camera(&mut window, yaw, false);
            let reference = renderer
                .snapshot(&window, 640, 360, 1., &Interaction::default())?
                .rgba;
            camera(&mut window, yaw, true);
            let before = renderer.scene_draw_stats();
            let actual = renderer
                .snapshot(&window, 640, 360, 1., &Interaction::default())?
                .rgba;
            let after = renderer.scene_draw_stats();
            assert!(reference == actual, "different output at {count}, {yaw}");
            assert!(actual.chunks_exact(4).any(|p| p != &actual[..4]));
            assert!(previous.as_ref() != Some(&actual));
            previous = Some(actual);
            assert!(
                after.gpu_indirect_draws > before.gpu_indirect_draws,
                "{after:?}"
            );
            assert!(after.xrg_run_lengths[0] > before.xrg_run_lengths[0]);
            assert!(after.xrg_run_lengths[1] > before.xrg_run_lengths[1]);
            if yaw != 1. {
                assert_eq!(after.xrg_table_bytes, before.xrg_table_bytes);
                assert!(after.xrg_layout_hits > before.xrg_layout_hits);
            }
        }
    }
    Ok(())
}

#[test]
fn relighting_reuses_only_valid_visibility() -> Result<()> {
    let mut renderer = setup()?;
    if !supported(&renderer.device, 4096 * INSTANCE_STRIDE) {
        return Ok(());
    }
    // Ray-query adapters accumulate temporal history. Match sample indices
    // by advancing each renderer exactly once per edit.
    let mut uncull = setup()?;
    let replay = super::super::SceneUploads::supports_replay(&renderer.device);
    let input = Interaction::default();
    let mut window = scene(4096, false);
    for (i, (yaw, hit)) in [
        (4., false),
        (4., true),
        (7., false),
        (7., true),
        (7., false),
    ]
    .into_iter()
    .enumerate()
    {
        if i == 4 {
            window = scene(4096, true);
        }
        camera(&mut window, yaw, true);
        window.children[0]
            .properties
            .insert("ambient-intensity", Value::Float(0.3 + i as f64 * 0.09));
        let before = renderer.scene_draw_stats();
        let actual = renderer.snapshot(&window, 640, 360, 1., &input)?.rgba;
        let after = renderer.scene_draw_stats();
        assert!(after.gpu_indirect_draws > before.gpu_indirect_draws);
        assert_eq!(
            after.xrg_visibility_hits - before.xrg_visibility_hits,
            u64::from(hit),
            "redraw {i}"
        );
        assert_eq!(
            after.gpu_frustum_dispatches - before.gpu_frustum_dispatches,
            u64::from(!hit)
        );
        if replay && i > 0 {
            assert_eq!(
                after.light_header_updates,
                before.light_header_updates + 1,
                "redraw {i}"
            );
        }
        camera(&mut window, yaw, false);
        let reference = uncull.snapshot(&window, 640, 360, 1., &input)?.rgba;
        assert!(reference == actual, "stale draw after edit {i}");
    }
    if replay {
        assert!(renderer.scene_draw_stats().viewport_bundle_hits > 0);
    }
    Ok(())
}

#[test]
fn direct_color_coalesces_adjacent_material_parts_without_changing_pixels() -> Result<()> {
    fn capture(combine: bool) -> Result<(Vec<u8>, u64, u64)> {
        let mut renderer = setup()?;
        let input = Interaction::default();
        renderer.snapshot(&scene(4, false), 640, 360, 1., &input)?;
        let parts = &mut renderer
            .scene3d
            .scene
            .as_mut()
            .unwrap()
            .meshes
            .box_mesh
            .parts;
        let full = parts[0].clone();
        let mid = full.vertices.start + 3;
        assert!(mid < full.vertices.end);
        parts[0].vertices.end = mid;
        parts.push(full);
        parts[1].vertices.start = mid;
        if combine {
            crate::scene3d::mark_material_batches(parts);
        }
        let before = renderer.scene_draw_stats();
        let image = renderer.snapshot(&build_scene(1, None, false, true), 640, 360, 1., &input)?;
        let after = renderer.scene_draw_stats();
        Ok((
            image.rgba,
            after.color_draws - before.color_draws,
            after.gpu_material_ranges_saved - before.gpu_material_ranges_saved,
        ))
    }
    if !crate::scene3d::instances::batch_materials() {
        return Ok(());
    }
    let (reference, before, _) = capture(false)?;
    let (actual, after, saved) = capture(true)?;
    assert!(
        reference
            .chunks_exact(4)
            .any(|pixel| pixel != &reference[..4])
    );
    assert!(actual == reference);
    assert_eq!(saved, 1);
    assert_eq!(after + 1, before);
    Ok(())
}

#[test]
fn indirect_material_runs_preserve_order_offsets_and_boundaries() -> Result<()> {
    let mut renderer = setup()?;
    let window = scene(4, false);
    renderer.snapshot(&window, 640, 360, 1., &Interaction::default())?;
    let base = renderer
        .scene3d
        .scene
        .as_ref()
        .unwrap()
        .meshes
        .box_mesh
        .parts[0]
        .clone();
    let mut parts = vec![base; 5];
    for (i, part) in parts.iter_mut().enumerate() {
        let start = i as u32 * 3;
        part.vertices = start..start + 3;
    }
    parts[2].material_slot += 1;
    parts[4].visible = false;
    crate::scene3d::mark_material_batches(&mut parts);
    let mut bytes = Vec::new();
    DrawTable::append_parts(&mut bytes, &parts);
    let counts: Vec<_> = bytes
        .as_chunks::<20>()
        .0
        .iter()
        .map(|cmd| u32::from_ne_bytes(cmd[0..4].try_into().unwrap()))
        .collect();
    assert_eq!(counts, [6, 0, 3, 3, 3]);
    use crate::scene3d::direct_material_run;
    assert_eq!(direct_material_run(&parts, 0), Some(0..6));
    assert_eq!(direct_material_run(&parts, 1), None);
    assert_eq!(direct_material_run(&parts, 2), Some(6..9));
    assert_eq!(direct_material_run(&parts, 3), Some(9..12));
    assert_eq!(bytes.len(), 100);
    parts[1].vertices = 6..9;
    crate::scene3d::mark_material_batches(&mut parts);
    assert!(!parts[1].joined, "must not cover a gap");
    assert_eq!(direct_material_run(&parts, 0), Some(0..3));
    Ok(())
}

#[test]
fn native_indirect_reuses_commands_across_camera_changes() -> Result<()> {
    let mut renderer = setup()?;
    if !supported(&renderer.device, 4096 * INSTANCE_STRIDE)
        || !super::super::SceneUploads::supports_replay(&renderer.device)
    {
        return Ok(());
    }
    let mut reference = setup()?;
    let mut view = scene(4096, false);
    let input = Interaction::default();
    let mut total = 0;
    for yaw in [2., 5., -2., 7., 12.] {
        camera(&mut view, yaw, true);
        let before = renderer.scene_draw_stats();
        let image = renderer.snapshot(&view, 640, 360, 1., &input)?.rgba;
        let after = renderer.scene_draw_stats();
        assert!(after.gpu_indirect_draws > before.gpu_indirect_draws);
        total += after.viewport_bundle_hits - before.viewport_bundle_hits;
        if yaw != 2. {
            assert_eq!(
                after.visibility_camera_allocations,
                before.visibility_camera_allocations
            );
            assert!(after.visibility_camera_updates > before.visibility_camera_updates);
            assert!(after.gpu_visibility_binding_hits >= before.gpu_visibility_binding_hits + 3);
            assert!(after.resident_batch_hits > before.resident_batch_hits);
            assert!(after.xrg_reused_tables >= before.xrg_reused_tables + 2);
            assert_eq!(after.xrg_table_bytes, before.xrg_table_bytes);
        } else {
            // Boxes and spheres have one part each. Only 48-byte run
            // descriptors and the end sentinel go over the bus.
            let runs = after.gpu_frustum_batches - before.gpu_frustum_batches;
            assert_eq!(
                after.xrg_table_bytes - before.xrg_table_bytes,
                (runs + 1) * 48
            );
        }
        camera(&mut view, yaw, false);
        assert!(
            image == reference.snapshot(&view, 640, 360, 1., &input)?.rgba,
            "stale commands at {yaw}"
        );
    }
    assert!(
        total > 0,
        "a moving camera must not recreate its draw arguments"
    );
    Ok(())
}

// The Windows runners' inbox WARP can time out or lose the device during
// the first AO frame. Load the verified SDK driver before creating D3D
// resources, in a fresh test process with no previous DXGI adapters.
#[test]
fn camera_depth_and_shadow_preserve_off_camera_casters() -> Result<()> {
    #[cfg(windows)]
    if !crate::scene3d::windows_test::warp_worker(
        "scene3d::instances::indirect::tests::camera_depth_and_shadow_preserve_off_camera_casters",
    )? {
        return Ok(());
    }
    let mut gpu = setup()?;
    #[cfg(windows)]
    if option_env!("XRACK_TEST_WARP_DLL").is_some() {
        assert!(supported(&gpu.device, 4096 * INSTANCE_STRIDE));
    }
    if !supported(&gpu.device, 4096 * INSTANCE_STRIDE) {
        return Ok(());
    }
    let mut direct = setup()?;
    let info = gpu.device.adapter_info();
    let warp = info.backend == wgpu::Backend::Dx12 && info.device_type == wgpu::DeviceType::Cpu;
    if !warp {
        compare_depth_and_shadows(&mut gpu, &mut direct, 640, 360, 1024)?;
    }
    compare_depth_and_shadows(&mut gpu, &mut direct, 160, 90, 128)?;
    Ok(())
}

fn compare_depth_and_shadows(
    gpu: &mut Renderer,
    direct: &mut Renderer,
    width: u32,
    height: u32,
    atlas: i64,
) -> Result<()> {
    let adapter = gpu.device.adapter_info();
    eprintln!(
        "Depth and shadow comparison on {:?} {} ({}) at {width}x{height}, atlas {atlas}",
        adapter.backend, adapter.name, adapter.driver
    );
    let mut window = scene(4096, false);
    let properties = &mut window.children[0].properties;
    properties.insert("width", Length(f64::from(width)).into());
    properties.insert("height", Length(f64::from(height)).into());
    properties.insert("shadow-map-size", Value::Int(atlas));
    let input = Interaction::default();
    for (yaw, shadows, ao) in [
        (3., false, false),
        (3., false, true),
        (3., true, true),
        (12., true, true),
        (-9., false, true),
    ] {
        camera(&mut window, yaw, true);
        let values = &mut window.children[0].properties;
        values.insert("depth-prepass", Value::Bool(true));
        values.insert("ambient-occlusion", Value::Bool(ao));
        values.insert("shadows", Value::Bool(shadows));
        let before = gpu.scene_draw_stats();
        eprintln!("Culled frame yaw={yaw} shadows={shadows} ao={ao}");
        let actual = gpu.snapshot(&window, width, height, 1., &input)?.rgba;
        let after = gpu.scene_draw_stats();
        assert!(after.shared_depth_draws > before.shared_depth_draws);
        if shadows {
            assert!(gpu.scene_shadow_passes() > 0);
        }
        camera(&mut window, yaw, false);
        eprintln!("Direct frame yaw={yaw} shadows={shadows} ao={ao}");
        let expected = direct.snapshot(&window, width, height, 1., &input)?.rgba;
        assert!(actual.chunks_exact(4).any(|p| p != &actual[..4]));
        assert!(
            actual == expected,
            "caster or depth changed for {yaw} {shadows}"
        );
    }
    Ok(())
}

#[test]
fn changed_visibility_rows_cover_only_the_dirty_interval() {
    let original = [0; 48 * 6];
    let mut next = original;
    next[49] = 1;
    assert_eq!(super::changed_span(&original, &next), (48, 96));
    next[48 * 4 + 47] = 2;
    assert_eq!(super::changed_span(&original, &next), (48, 48 * 5));
}

#[test]
fn mixed_visibility_only_recomputes_dirty_runs() -> Result<()> {
    let mut renderer = setup()?;
    if !supported(&renderer.device, 4096 * INSTANCE_STRIDE) {
        return Ok(());
    }
    let mut direct = setup()?;
    let input = Interaction::default();
    // Row 41 forces one CPU lane. Moving row 7 only affects the first GPU run.
    let mut window = with_data(4096, false, true);
    for (step, yaw) in [4., 4., 4., 4., 7., 7., 7., 8.].into_iter().enumerate() {
        if step == 2 {
            window = with_data(4096, true, true);
        }
        if step == 5 {
            // Moving a later run overwrites the resident prefix. Recheck both
            // the following cache hit and the next full camera dispatch.
            window = with_moved_row(4096, Some(3001), true);
        }
        window.children[0]
            .properties
            .insert("ambient-intensity", Value::Float(0.3 + step as f64 * 0.09));
        camera(&mut window, yaw, true);
        let before = renderer.scene_draw_stats();
        let actual = renderer.snapshot(&window, 640, 360, 1., &input)?.rgba;
        let after = renderer.scene_draw_stats();
        let candidates = after.gpu_frustum_candidates - before.gpu_frustum_candidates;
        assert!(after.gpu_indirect_draws > before.gpu_indirect_draws);
        if step == 0 {
            assert!(after.visibility_run_allocations > 0);
        } else {
            assert_eq!(
                after.visibility_run_allocations,
                before.visibility_run_allocations
            );
        }
        match step {
            5 => {
                assert!((1..3072).contains(&candidates));
                assert!(after.visibility_run_updates > before.visibility_run_updates);
            }
            1 | 3 | 6 => {
                assert_eq!(candidates, 0);
                assert!(after.xrg_visibility_hits > before.xrg_visibility_hits);
            }
            2 => assert!((1..=32).contains(&candidates), "tested {candidates}"),
            _ => assert!(candidates >= 3072),
        }
        camera(&mut window, yaw, false);
        let reference = direct.snapshot(&window, 640, 360, 1., &input)?.rgba;
        assert!(reference == actual, "mixed visibility at step {step}");
    }
    Ok(())
}

#[test]
fn two_views_never_alias_mixed_color_outputs() -> Result<()> {
    let mut renderer = setup()?;
    if !supported(&renderer.device, 4096 * INSTANCE_STRIDE) {
        return Ok(());
    }
    // Advance the two-camera reference and culled scenes in lockstep.
    // A second draw on the same renderer advances the ray sample sequence.
    let mut reference = setup()?;
    let input = Interaction::default();
    let mut window = with_data(4096, false, true);
    let mut second = window.children[0].clone();
    second.properties.insert("y", Length(360.).into());
    window.children.push(second);
    for angle in [12., -7.] {
        let mut expected = None;
        for enabled in [false, true] {
            camera(&mut window, angle, enabled);
            window.children[1]
                .properties
                .insert("camera-yaw", Value::Float(angle + 48.));
            window.children[1]
                .properties
                .insert("frustum-culling", Value::Bool(enabled));
            let renderer = if enabled {
                &mut renderer
            } else {
                &mut reference
            };
            let before = renderer.scene_draw_stats();
            let image = renderer.snapshot(&window, 640, 720, 1., &input)?.rgba;
            let after = renderer.scene_draw_stats();
            let (top, bottom) = image.split_at(640 * 360 * 4);
            assert!(top != bottom);
            if let Some(ref pixels) = expected {
                assert!(
                    *pixels == image,
                    "second camera overwrote a first-view buffer"
                );
                let candidates = after.gpu_frustum_candidates - before.gpu_frustum_candidates;
                assert!(
                    (6144..8192).contains(&candidates),
                    "{candidates} rigid candidates"
                );
                assert!(after.gpu_indirect_draws > before.gpu_indirect_draws);
                assert!(after.color_instances > before.color_instances);
            } else {
                expected = Some(image);
            }
        }
    }
    Ok(())
}

#[test]
fn reordered_views_never_patch_another_light_set() -> Result<()> {
    let mut renderer = setup()?;
    if !super::super::SceneUploads::supports_replay(&renderer.device)
        || !supported(&renderer.device, 4096 * INSTANCE_STRIDE)
    {
        return Ok(());
    }
    let mut window = scene(4096, false);
    camera(&mut window, 4., true);
    window.children[0].set_property("ray-tracing", Value::Bool(false));
    let mut bottom = window.children[0].clone();
    bottom.set_property("y", Length(360.).into());
    window.children.push(bottom);
    let input = Interaction::default();
    let mut last = None;
    for (i, yaws) in [[35., -65.], [-65., 35.], [35., -65.]]
        .into_iter()
        .enumerate()
    {
        // The last light set of frame N has the same direction as the first
        // set of N+1, but the ordinal's resident buffer has a different one.
        for (index, yaw) in yaws.into_iter().enumerate() {
            let node = &mut window.children[index];
            node.set_property("light-yaw", Value::Float(yaw));
            node.set_property(
                "ambient-intensity",
                Value::Float(0.25 + (i * 2 + index) as f64 * 0.08),
            );
        }
        let before = renderer.scene_draw_stats();
        let image = renderer.snapshot(&window, 640, 720, 1., &input)?.rgba;
        let after = renderer.scene_draw_stats();
        assert_eq!(after.light_header_updates, before.light_header_updates);
        assert!(after.light_buffer_uploads >= before.light_buffer_uploads + 2);
        let reference = setup()?.snapshot(&window, 640, 720, 1., &input)?.rgba;
        assert!(image == reference, "incorrect light buffer on frame {i}");
        assert!(last.as_ref() != Some(&image));
        last = Some(image);
    }
    Ok(())
}

#[test]
fn second_camera_keeps_its_indirect_commands_when_only_the_main_camera_turns() -> Result<()> {
    let mut gpu = setup()?;
    if !supported(&gpu.device, 4096 * INSTANCE_STRIDE) {
        return Ok(());
    }
    let mut reference = setup()?;
    let mut window = with_data(4096, false, true);
    let mut map = window.children[0].clone();
    map.set_property("y", Length(360.).into());
    map.set_property("camera-yaw", Value::Float(53.));
    map.set_property("frustum-culling", Value::Bool(true));
    window.children.push(map);
    for (i, angle) in [8., 13., -6.].into_iter().enumerate() {
        camera(&mut window, angle, true);
        window.children[1].set_property("ambient-intensity", Value::Float(0.25 + i as f64 * 0.2));
        let before = gpu.scene_draw_stats();
        let pixels = gpu
            .snapshot(&window, 640, 720, 1., &Interaction::default())?
            .rgba;
        let after = gpu.scene_draw_stats();
        let work = after.gpu_frustum_candidates - before.gpu_frustum_candidates;
        if i == 0 {
            assert!(work > 6144);
        } else {
            assert!((3072..=4096).contains(&work), "candidate count {work}");
            assert!(after.xrg_visibility_hits > before.xrg_visibility_hits);
            assert_eq!(
                after.visibility_run_allocations,
                before.visibility_run_allocations
            );
        }
        let mut direct = window.clone();
        for view in &mut direct.children {
            view.set_property("frustum-culling", Value::Bool(false));
        }
        assert!(
            pixels
                == reference
                    .snapshot(&direct, 640, 720, 1., &Interaction::default())?
                    .rgba
        );
    }
    Ok(())
}

#[test]
fn direct_visibility_does_not_shift_indirect_offsets() {
    let mut packet = Packet::default();
    packet.direct(0..8);
    packet.draws.push(ColorDraw {
        shared_skin: false,
        source: 8,
        instances: 8..13,
        compacted: true,
    });
    packet.offsets.push(40);
    let (_, offsets) = packet.visible(&SceneVisibility::none());
    assert_eq!(offsets, [40]);
    let (_, offsets) = packet.visible(&SceneVisibility::all(13));
    assert_eq!(offsets, [0, 40]);
}

#[test]
#[ignore = "Run with identical views in separate baseline and experimental processes"]
fn benchmark_native_batches() -> Result<()> {
    let mut renderer = setup()?;
    let target = renderer.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("XRG visibility benchmark"),
        size: wgpu::Extent3d {
            width: 640,
            height: 360,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (case, count) in [
        ("512", 512),
        ("2048", 2048),
        ("8192", 8192),
        ("32768", 32768),
        ("lights", 8192),
    ] {
        let mut window = scene(count, false);
        let input = Interaction::default();
        for frame in 0..80 {
            if case == "lights" {
                camera(&mut window, 1., true);
                window.children[0].properties.insert(
                    "ambient-intensity",
                    Value::Float(0.3 + frame as f64 * 0.005),
                );
            } else {
                camera(&mut window, frame as f64 * 0.16 - 6.0, true);
            }
            let before = renderer.scene_draw_stats();
            let start = Instant::now();
            let (_, image) = renderer.draw_offscreen(&window, &target, 1., &input)?;
            let queued = Instant::now();
            renderer.device.poll(wgpu::PollType::wait_indefinitely())?;
            let complete = Instant::now();
            drop(image);
            let after = renderer.scene_draw_stats();
            if frame >= 16 {
                println!(
                    "resident,{case},{frame},{},{},{},{}",
                    after.visibility_camera_allocations - before.visibility_camera_allocations,
                    after.visibility_camera_updates - before.visibility_camera_updates,
                    after.gpu_visibility_binding_hits - before.gpu_visibility_binding_hits,
                    after.resident_batch_hits - before.resident_batch_hits,
                );
                println!(
                    "batch,{case},{frame},{},{},{},{},{},{},{},{}",
                    (queued - start).as_nanos(),
                    (complete - start).as_nanos(),
                    after.color_draws - before.color_draws,
                    after.gpu_indirect_draws - before.gpu_indirect_draws,
                    after.xrg_material_reuses - before.xrg_material_reuses,
                    after.xrg_layout_hits - before.xrg_layout_hits,
                    after.xrg_table_bytes - before.xrg_table_bytes,
                    after.xrg_visibility_hits - before.xrg_visibility_hits
                );
            }
        }
    }
    Ok(())
}

#[test]
fn current_frame_occluder_keeps_edges_and_reveals_hidden_instances() -> Result<()> {
    let mut renderer = setup()?;
    if !super::super::super::instance_compact::eligible(&renderer.device, 3073 * INSTANCE_STRIDE)
        || !renderer
            .adapter
            .get_downlevel_capabilities()
            .flags
            .contains(
                wgpu::DownlevelFlags::COMPUTE_SHADERS | wgpu::DownlevelFlags::INDIRECT_EXECUTION,
            )
        || policy() == Policy::Off
    {
        return Ok(());
    }
    let mut reference = setup()?;
    let input = Interaction::default();
    let mut prior = None;
    for (x, roll, reverse, curved) in [
        (0., 0., false, false),
        (0., 42., true, false),
        (8., 0., false, false),
        (0., 0., true, false),
        (0., 0., false, true),
        (8., 0., true, true),
        (0., 0., true, true),
    ] {
        let records = (0..3073)
            .map(|i| {
                let side = if i == 0 && curved {
                    1.55
                } else if i == 0 {
                    3.0
                } else {
                    0.08
                };
                let center = if i == 0 {
                    x
                } else if i == 3072 {
                    3.4
                } else {
                    (i % 48) as f64 * 0.025 - 0.6
                };
                RecordValue::new(
                    "Row",
                    [
                        ("id", Value::String(format!("unit-{i}"))),
                        (
                            "mesh",
                            Value::String(
                                if curved && i == 0 {
                                    "primitive:sphere"
                                } else {
                                    "primitive:box"
                                }
                                .into(),
                            ),
                        ),
                        ("x", Value::Float(center)),
                        (
                            "y",
                            Value::Float(if i == 0 || i == 3072 {
                                0.
                            } else {
                                (i / 48) as f64 * 0.022 - 0.7
                            }),
                        ),
                        ("z", Value::Float(if i == 0 { 3. } else { 0. })),
                        ("yaw", Value::Float(0.)),
                        ("pitch", Value::Float(0.)),
                        ("roll", Value::Float(if i == 0 { roll } else { 0. })),
                        ("scale-x", Value::Float(side)),
                        ("scale-y", Value::Float(side)),
                        ("scale-z", Value::Float(0.2)),
                        (
                            "color",
                            Value::Color(if i == 0 {
                                Color(0x223344ff)
                            } else {
                                Color(0xea7000ff)
                            }),
                        ),
                    ]
                    .into_iter()
                    .map(|(k, v)| (k.to_owned(), v))
                    .collect(),
                )
            })
            .collect();
        let model = record_objects(&RecordList::new("Row", records), |_| None, |_| None);
        let mut root = scene(1, false);
        let props = &mut root.children[0].properties;
        props.insert("model", Value::SceneObjects(model));
        props.insert("camera-pitch", Value::Float(0.));
        props.insert("camera-reverse-depth", Value::Bool(reverse));
        props.insert("shadows", Value::Bool(false));
        if curved {
            props.insert("depth-prepass", true.into());
        }
        let before = renderer.scene_draw_stats();
        camera(&mut root, 0., true);
        let actual = renderer.snapshot(&root, 640, 360, 1., &input)?;
        camera(&mut root, 0., false);
        let expected = reference.snapshot(&root, 640, 360, 1., &input)?;
        assert!(
            actual.rgba == expected.rgba,
            "x={x},roll={roll},reverse={reverse}"
        );
        assert!(prior.as_ref() != Some(&actual.rgba));
        prior = Some(actual.rgba);
        if curved && renderer.device.adapter_info().backend == wgpu::Backend::Metal {
            assert_eq!(
                renderer.scene_draw_stats().instance_hiz_views - before.instance_hiz_views,
                1
            );
        }
        if x == 0.
            && (!curved
                || renderer.scene_draw_stats().instance_hiz_views > before.instance_hiz_views)
        {
            let copy = renderer
                .copy_material_commands()
                .ok_or("missing occlusion pass")?;
            let (tx, rx) = std::sync::mpsc::channel();
            copy.slice(..).map_async(wgpu::MapMode::Read, move |r| {
                let _ = tx.send(r);
            });
            renderer.device.poll(wgpu::PollType::wait_indefinitely())?;
            rx.recv_timeout(std::time::Duration::from_secs(10))??;
            let mapped = copy.slice(..).get_mapped_range()?;
            let count = u32::from_ne_bytes(mapped[4..8].try_into()?);
            if curved {
                let survivors = u32::from_ne_bytes(mapped[24..28].try_into()?);
                assert_eq!(count, 1, "the occluding sphere must not cull itself");
                assert!(
                    (1..3072).contains(&survivors),
                    "expected some rejected boxes and an exposed box, got {survivors}"
                );
            } else {
                assert_eq!(count, 2, "wall and exposed box must remain visible");
            }
        } else if !curved {
            assert!(renderer.copy_material_commands().is_none());
        }
    }
    Ok(())
}

#[test]
fn separated_rigid_actors_batch_in_orthographic_color_only() -> Result<()> {
    let records = (0..160)
        .map(|i| {
            RecordValue::new(
                "Actor",
                [
                    ("id".to_string(), Value::String(format!("actor-{i}"))),
                    (
                        "mesh".to_string(),
                        Value::String(
                            if i % 2 == 0 {
                                "primitive:box"
                            } else {
                                "primitive:sphere"
                            }
                            .into(),
                        ),
                    ),
                    ("x".to_string(), Value::Float((i % 16) as f64 - 7.5)),
                    ("y".to_string(), Value::Float((i / 16) as f64 - 4.5)),
                    ("z".to_string(), Value::Float(0.)),
                    ("yaw".to_string(), Value::Float(0.)),
                    ("pitch".to_string(), Value::Float(0.)),
                    ("roll".to_string(), Value::Float(0.)),
                    ("scale-x".to_string(), Value::Float(0.35)),
                    ("scale-y".to_string(), Value::Float(0.35)),
                    ("scale-z".to_string(), Value::Float(0.35)),
                    ("color".to_string(), Value::Color(Color(0x55cc88ff))),
                ]
                .into(),
            )
        })
        .collect();
    let model = record_objects(&RecordList::new("Actor", records), |_| None, |_| None);
    assert_eq!(model.objects().len(), 160);
    let mut window = scene(2, false);
    let view = &mut window.children[0];
    view.set_property("model", Value::SceneObjects(model));
    view.set_property("camera-orthographic-height", Value::Float(12.));
    view.set_property("camera-pitch", Value::Float(0.));
    let mut baseline = setup()?;
    baseline.use_reference_batches()?;
    let mut actual = setup()?;
    for yaw in [0., 90., 0.] {
        camera(&mut window, yaw, false);
        let input = Interaction::default();
        let a = actual.scene_draw_stats();
        let b = baseline.scene_draw_stats();
        let left = actual.snapshot(&window, 640, 360, 1., &input)?.rgba;
        let right = baseline.snapshot(&window, 640, 360, 1., &input)?.rgba;
        let merged = actual.scene_draw_stats().color_draws - a.color_draws;
        let original = baseline.scene_draw_stats().color_draws - b.color_draws;
        assert!(left == right, "view {yaw}, draws {merged} vs {original}");
        eprintln!("orthographic view {yaw} degrees: {original} draws, {merged} after batching");
        assert!(original > 0);
        if yaw == 0. && crate::scene3d::instances::batch_materials() {
            assert!(merged < original, "draws {merged} vs {original}");
        }
    }
    Ok(())
}

fn triangle_mesh(lit: bool) -> Result<Mesh3D> {
    use xrack_runtime::scene3d::{MeshAlphaMode, MeshMaterial, MeshPart, MeshVertex};
    let vertices =
        [[-0.32, -0.32, 0.], [0.32, -0.32, 0.], [0., 0.32, 0.]].map(|position| MeshVertex {
            position,
            normal: [0., 0., 1.],
            uv: [0.; 2],
            uv1: [0.; 2],
            color: [1.; 4],
        });
    let mesh = Mesh3D::imported(
        vertices.into(),
        vec![],
        vec![MeshPart {
            lighting: Default::default(),
            topology: MeshTopology::Triangles,
            vertices: 0..3,
            material: 0,
            volume_inverse: None,
        }],
        vec![MeshMaterial {
            point_size: 1.,
            line_width: 1.,
            opacity: 1.,
            opacity_texture: None,
            invert_opacity_map_value: false,
            shader: None,
            base_item: None,
            channels: Default::default(),
            vertex_colors: true,
            vertex_masks: Default::default(),
            cull_mode: Default::default(),
            depth_draw_mode: Default::default(),
            blend_mode: Default::default(),
            base_color: [1.; 4],
            base_texture: None,
            alpha_mode: MeshAlphaMode::Opaque,
            pbr: lit.then(|| xrack_runtime::scene3d::MeshPbr {
                scattering: None,
                workflow: Default::default(),
                anisotropy: None,
                fresnel: Default::default(),
                metallic: 0.,
                roughness: 0.5,
                emissive: [0.; 3],
                occlusion_strength: 1.,
                surface_texture: None,
                height_map: None,
                iridescence: None,
                sheen: None,
                diffuse_transmission: None,
                specular_reflection: None,
                light_probe: None,
                separate_surface_maps: None,
                emissive_texture: None,
                occlusion_texture: None,
                normal_map: None,
                clearcoat: None,
                dielectric: None,
                transmission: None,
            }),
        }],
    )?;
    Ok(mesh)
}

fn skinned_triangle() -> Result<Mesh3D> {
    use xrack_runtime::scene3d::MeshInfluence;
    let mesh = triangle_mesh(false)?;
    let mut influence = MeshInfluence {
        joints: Default::default(),
        weights: Default::default(),
    };
    influence.weights[0] = 1.;
    Ok(mesh
        .with_skin_weights(vec![influence; 3])
        .ok_or("missing weights")?)
}

#[test]
#[ignore = "requires a graphics adapter for native feature comparisons"]
fn render_feature_native_groups_match_authored_views() -> Result<()> {
    use crate::{RenderFeature, gpu_world::TrianglePath, register_render_feature};
    let mut renderer = setup()?;
    renderer.set_render_quality(crate::RenderQuality::Native);
    let input = Interaction::default();
    let mut base = scene(360, false);
    camera(&mut base, 3., true);
    base.children[0].set_properties([
        ("shadow-map-size", Value::Int(128)),
        ("ambient-intensity", Value::Float(0.6)),
        ("ao-softness", Value::Float(12.)),
        ("ssgi-simulated-bounce-enabled", Value::Bool(true)),
        ("ray-tracing", Value::Bool(false)),
    ]);
    let _shadow = register_render_feature("test/shadow", RenderFeature::shadows(true))?;
    let _ao = register_render_feature("test/ao", RenderFeature::ambient_occlusion(true))?;
    let _gi = register_render_feature("test/gi", RenderFeature::global_illumination(true))?;
    let _geometry = register_render_feature(
        "test/geometry",
        RenderFeature::geometry_group(TrianglePath::Auto, true),
    )?;
    let _no_gi = register_render_feature("test/no-gi", RenderFeature::global_illumination(false))?;
    let draw =
        |r: &mut Renderer, window: &Node| r.snapshot(window, 640, 360, 1., &input).map(|p| p.rgba);
    let mut registered = base.clone();
    registered.children[0].set_property("cache-rendering", Value::Bool(true));
    for (i, (gi, occlusion)) in [(false, 0.5), (true, 0.5), (true, 0.), (false, 0.)]
        .into_iter()
        .enumerate()
    {
        let mut names = vec!["test/shadow", "test/ao", "test/geometry"];
        if gi || i == 3 {
            names.push("test/gi");
        }
        if i == 3 {
            names.push("test/no-gi");
        }
        registered.children[0].set_properties([
            ("ssgi-occlusion", Value::Float(occlusion)),
            (
                "render-extensions",
                Value::StringList(names.into_iter().map(str::to_owned).collect()),
            ),
        ]);
        let before = renderer.scene_draw_stats();
        let pixels = draw(&mut renderer, &registered)?;
        let after = renderer.scene_draw_stats();
        assert!(pixels.chunks_exact(4).any(|p| p != &pixels[..4]));
        if i == 0 {
            assert!(renderer.scene_shadow_passes() > 0);
            assert!(after.occlusion_evaluations > before.occlusion_evaluations);
            assert!(after.occlusion_softening_passes > before.occlusion_softening_passes);
            assert!(
                after.shared_depth_draws > before.shared_depth_draws
                    || after.material_depth_prepass_draws > before.material_depth_prepass_draws
            );
        }
        assert_eq!(
            after.screen_indirect_resolves - before.screen_indirect_resolves,
            u64::from(gi)
        );
        assert_eq!(
            after.screen_indirect_bounce_passes - before.screen_indirect_bounce_passes,
            u64::from(gi)
        );
        if gi && occlusion > 0. {
            assert_eq!(after.occlusion_evaluations, before.occlusion_evaluations);
        }
        assert_eq!(draw(&mut renderer, &registered)?, pixels);
        assert_eq!(
            renderer.scene_draw_stats().screen_indirect_resolves,
            after.screen_indirect_resolves
        );
        assert!(!registered.children[0].boolean("shadows", false));
        let mut authored = base.clone();
        authored.children[0].set_properties([
            ("shadows", Value::Bool(true)),
            ("ambient-occlusion", Value::Bool(true)),
            ("depth-prepass", Value::Bool(true)),
            ("screen-space-global-illumination", Value::Bool(gi)),
            ("ssgi-occlusion", Value::Float(occlusion)),
        ]);
        let expected = draw(&mut renderer, &authored)?;
        assert!(pixels == expected, "native feature mismatch in case {i}");
    }
    drop(_gi);
    registered.children[0].set_property(
        "render-extensions",
        Value::StringList(vec!["test/gi".into()]),
    );
    let baseline = draw(&mut renderer, &registered)?;
    let live = register_render_feature("test/gi", RenderFeature::global_illumination(true))?;
    let before = renderer.scene_draw_stats().screen_indirect_resolves;
    draw(&mut renderer, &registered)?;
    assert_eq!(
        renderer.scene_draw_stats().screen_indirect_resolves,
        before + 1
    );
    drop(live);
    assert_eq!(draw(&mut renderer, &registered)?, baseline);
    Ok(())
}

#[test]
#[ignore = "requires a storage-capable graphics adapter"]
fn render_feature_geometry_path_is_view_local() -> Result<()> {
    use crate::{RenderFeature, gpu_world::TrianglePath, register_render_feature};
    let mut renderer = setup()?;
    renderer.set_triangle_path(TrianglePath::Hardware);
    let _hybrid = register_render_feature(
        "test/hybrid",
        RenderFeature::geometry_group(TrianglePath::Hybrid, false),
    )?;
    let mut window = scene(1, false);
    camera(&mut window, 0., false);
    window.children[0].set_property("model", single_triangle()?);
    check_geometry_path(renderer, window)
}

fn single_triangle() -> Result<Value> {
    use xrack_runtime::{
        VecModel,
        scene3d::{SceneGeometryInput, SceneNodeDefinition, model_nodes},
    };
    let mesh = triangle_mesh(true)?;
    let model = model_nodes(&VecModel::from(vec![0usize]), |_| {
        SceneNodeDefinition {
            id: "triangle".into(),
            visible: true,
            opacity: 1.,
            layers: u64::MAX,
            scale: [4.; 3],
            color: Color(0xf08020ff),
            instance_count_override: -1,
            lod_bias: 1.,
            camera_lod_bias: 1.,
            instancing_lod_range: [0., -1.],
            instancing_lod_factor: -1.,
            geometry: Some(SceneGeometryInput::Authored(Some(mesh.clone()))),
            ..Default::default()
        }
        .prepare(|_| None, true)
    });
    Ok(Value::SceneObjects(model))
}

fn check_geometry_path(mut renderer: Renderer, mut window: Node) -> Result<()> {
    let draw = |r: &mut Renderer, scene: &Node| {
        r.snapshot(scene, 640, 360, 1., &Interaction::default())
            .map(|p| p.rgba)
    };
    let expected = draw(&mut renderer, &window)?;
    assert!(expected.chunks_exact(4).any(|p| p != &expected[..4]));
    let mut hybrid = window.clone();
    hybrid.children[0].set_property(
        "render-extensions",
        Value::StringList(vec!["test/hybrid".into()]),
    );
    let before = renderer.scene_draw_stats().gpu_triangle_batches;
    assert!(draw(&mut renderer, &hybrid)? == expected);
    let after = renderer.scene_draw_stats().gpu_triangle_batches;
    assert!(after > before);
    assert!(draw(&mut renderer, &window)? == expected);
    assert_eq!(renderer.scene_draw_stats().gpu_triangle_batches, after);
    // The screen-lighting MRTs consume the same single-sample color indices.
    for scene in [&mut window, &mut hybrid] {
        scene.children[0].set_properties([
            ("screen-space-global-illumination", Value::Bool(true)),
            ("multisampling", Value::Bool(false)),
            ("ray-tracing", Value::Bool(false)),
        ]);
    }
    let baseline = draw(&mut renderer, &window)?;
    let before = renderer.scene_draw_stats();
    assert!(draw(&mut renderer, &hybrid)? == baseline);
    let stats = renderer.scene_draw_stats();
    assert!(stats.gpu_triangle_batches > before.gpu_triangle_batches);
    assert!(stats.screen_indirect_resolves > before.screen_indirect_resolves);
    Ok(())
}

#[test]
#[ignore = "requires a GPU for typed extension passes"]
fn feature_graph_executes_registered_views_and_scoped_native_callbacks() -> Result<()> {
    use crate::rdg::{Access as A, Grid, Kind, Pipe, ShaderInput};
    use crate::{
        FeatureResources, RenderFeatureGraph, RenderFeaturePlugin, SceneExtensionPrepare,
        SceneExtensionRender, register_render_plugin,
    };
    use std::{cell::RefCell, rc::Rc};
    struct Feature {
        events: Rc<RefCell<Vec<String>>>,
        read: wgpu::Buffer,
    }
    impl RenderFeaturePlugin for Feature {
        fn declare(&self, f: &mut RenderFeatureGraph) -> std::result::Result<(), String> {
            let g = f.passes();
            let tex = g.resource(
                "color mip",
                Kind::Image {
                    size: [4, 4],
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    mips: 2,
                    layers: 1,
                },
                false,
            );
            let numbers = g.resource("values", Kind::Buffer { bytes: 272 }, false);
            let copied = g.resource("public copy", Kind::Buffer { bytes: 16 }, false);
            let unused = g.resource("discardable", Kind::Buffer { bytes: 4096 }, false);
            g.upload_buffer("culled", unused, 0, vec![3; 4096])?;
            g.upload_image("seed", tex.plane(1, 0), [41, 25, 3, 255].repeat(4))?;
            g.dispatch_shader(
                "registered kernel",
                r#"
                @group(0) @binding(2) var input_image:texture_2d<f32>;
                @group(0) @binding(5) var<storage,read_write> result:array<vec4u>;
                @compute @workgroup_size(1) fn sample_mip() {
                    result[0]=vec4u(round(255.0*textureLoad(input_image,vec2i(0),0)));
                }"#,
                "sample_mip",
                &[
                    (0, 2, ShaderInput::Plane(tex.plane(1, 0))),
                    (0, 5, ShaderInput::Range(numbers, 256..272)),
                ],
                Grid::Direct([1; 3]),
            )?;
            g.copy_buffer("copy", numbers, 256..272, copied, 0)?;
            g.pass(
                "inspect",
                Pipe::Compute,
                [numbers.at(256..272, A::StorageRead)],
                true,
            );
            f.color_pass(
                "resolve",
                [tex.at(1..2, A::Sample), copied.all(A::CopySrc)],
                true,
            )?;
            f.color_pass("finish", [], false)?;
            f.scratch_limit(512);
            Ok(())
        }
        fn prepare(
            &self,
            pass: &str,
            _: &mut SceneExtensionPrepare<'_>,
            r: FeatureResources<'_>,
        ) -> std::result::Result<(), String> {
            assert_eq!(pass, "inspect");
            assert!(r.buffer("values").is_err());
            assert!(r.buffer("public copy").is_err());
            let view = r.storage_binding("values")?;
            assert_eq!((view.offset, view.size.map(|s| s.get())), (256, Some(16)));
            self.events.borrow_mut().push(pass.into());
            Ok(())
        }
        fn execute(
            &self,
            pass: &str,
            ctx: &mut SceneExtensionRender<'_>,
            r: FeatureResources<'_>,
        ) -> std::result::Result<(), String> {
            assert!(r.scratch_bytes() <= 512);
            if pass == "resolve" {
                assert!(ctx.depth.is_some());
                let view = r.texture_view("color mip", wgpu::TextureViewDimension::D2)?;
                assert_eq!(view.texture().width(), 4);
                ctx.encoder
                    .copy_buffer_to_buffer(r.buffer("public copy")?, 0, &self.read, 0, 16);
            } else {
                assert_eq!(pass, "finish");
                assert!(r.buffer("public copy").is_err());
                assert!(
                    r.texture_view("color mip", wgpu::TextureViewDimension::D2)
                        .is_err()
                );
            }
            self.events.borrow_mut().push(pass.into());
            Ok(())
        }
    }
    let mut r = setup()?;
    let read = r.device.create_buffer(&wgpu::BufferDescriptor {
        size: 16,
        label: None,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let events = Rc::new(RefCell::new(Vec::new()));
    let feature = Feature {
        events: events.clone(),
        read: read.clone(),
    };
    let mut declarations = RenderFeatureGraph::default();
    feature.declare(&mut declarations)?;
    let plan = declarations.plan()?;
    assert!(plan.culled.iter().any(|(_, name)| name == "culled"));
    assert_eq!(plan.passes.last().unwrap().name, "finish");
    let _reg = register_render_plugin("custom/typed", feature)?;
    let mut root = scene(3, false);
    root.children[0].set_property(
        "render-extensions",
        Value::StringList(vec!["custom/typed".into()]),
    );
    for i in 0..2 {
        events.borrow_mut().clear();
        camera(&mut root, i as f64, false);
        let (image, report) =
            crate::rdg::capture(|| r.snapshot(&root, 640, 360, 1., &Interaction::default()));
        image?;
        let failures = report
            .events
            .iter()
            .filter(|v| v["type"] == "feature_error")
            .collect::<Vec<_>>();
        assert!(failures.is_empty(), "feature failed {failures:?}");
        assert_eq!(
            *events.borrow(),
            ["inspect", "resolve", "finish"],
            "feature events {:?}",
            report
                .events
                .iter()
                .filter(|e| e["type"] == "feature_recording")
                .collect::<Vec<_>>()
        );
        assert!(
            report
                .graphs
                .iter()
                .any(|(s, p)| s == "feature/custom/typed" && p.allocated_bytes <= 512)
        );
        assert!(
            report
                .events
                .iter()
                .any(|e| e["type"] == "feature_recording" && e["cached"] == (i != 0))
        );
        let (tx, rx) = std::sync::mpsc::channel();
        read.slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = tx.send(result);
            });
        r.device.poll(wgpu::PollType::wait_indefinitely())?;
        rx.recv()??;
        let data = read.slice(..).get_mapped_range()?;
        let values = data
            .chunks_exact(4)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
            .collect::<Vec<_>>();
        assert_eq!(values, [41, 25, 3, 255]);
        drop(data);
        read.unmap();
        if i == 1 {
            report.save_test("registered-feature")?;
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires a GPU for native and plugin output comparisons"]
fn render_feature_native_plugin_and_view_quality() -> Result<()> {
    use crate::{
        FeatureResources, RenderFeature, RenderFeatureGraph, RenderFeaturePlugin, RenderQuality,
        SceneExtensionPrepare, SceneExtensionRender, register_render_feature,
        register_render_plugin,
    };
    use std::{cell::Cell, rc::Rc};
    struct Plugin(Rc<Cell<u8>>);
    impl RenderFeaturePlugin for Plugin {
        fn declare(&self, g: &mut RenderFeatureGraph) -> std::result::Result<(), String> {
            g.storage("seed", 16)?;
            g.storage("result", 16)?;
            g.prepare("seed", &[], &["seed"], 1)?;
            g.prepare("copy", &["seed"], &["result"], 2)?;
            g.color("overlay", &["result"], true)
        }
        fn prepare(
            &self,
            pass: &str,
            ctx: &mut SceneExtensionPrepare<'_>,
            r: FeatureResources<'_>,
        ) -> std::result::Result<(), String> {
            if pass == "seed" {
                assert!(r.buffer("result").is_err());
                self.0.set(1);
            } else {
                assert_eq!(self.0.get(), 1);
                ctx.encoder
                    .copy_buffer_to_buffer(r.buffer("seed")?, 0, r.buffer("result")?, 0, 16);
                self.0.set(2);
            }
            Ok(())
        }
        fn execute(
            &self,
            _: &str,
            ctx: &mut SceneExtensionRender<'_>,
            r: FeatureResources<'_>,
        ) -> std::result::Result<(), String> {
            assert_eq!(self.0.get(), 2);
            assert!(ctx.depth.is_some() && r.buffer("seed").is_err());
            assert_eq!(r.buffer("result")?.size(), 16);
            self.0.set(3);
            Ok(())
        }
    }
    let calls = Rc::new(Cell::new(0));
    let _plugin = register_render_plugin("test/plugin", Plugin(calls.clone()))?;
    let _bloom = register_render_feature("test/bloom", RenderFeature::bloom(true))?;
    let _ray = register_render_feature("test/ray-off", RenderFeature::ray_tracing(false))?;
    let _temporal = register_render_feature(
        "test/quality",
        RenderFeature::temporal_reconstruction(RenderQuality::Balanced),
    )?;
    let mut renderer = setup()?;
    renderer.set_render_quality(RenderQuality::Native);
    let mut root = scene(256, false);
    let view = &mut root.children[0];
    view.set_property("width", Length(1280.).into());
    view.set_property("height", Length(720.).into());
    view.set_property(
        "scene-tone-map",
        Value::SceneToneMap(xrack_runtime::SceneToneMap::None),
    );
    view.set_property("ray-tracing", Value::Bool(true));
    view.set_property(
        "render-extensions",
        Value::StringList(vec![
            "test/plugin".into(),
            "test/bloom".into(),
            "test/ray-off".into(),
        ]),
    );
    let input = Interaction::default();
    let (shot, report) =
        crate::measure_render_features(|| renderer.snapshot(&root, 1280, 720, 1., &input));
    let actual = shot?.rgba;
    assert_eq!(calls.get(), 3);
    assert!(report.samples.iter().any(|s| s.name == "copy"));
    assert!(report.samples.iter().any(|s| s.name == "bloom"));
    assert_eq!(renderer.scene_draw_stats().ray_frames, 0);
    assert!(renderer.scene_draw_stats().bloom_passes > 0);
    let mut plain = root.clone();
    plain.children[0].remove_property("render-extensions");
    plain.children[0].set_properties([
        ("ray-tracing", Value::Bool(false)),
        ("bloom", Value::Bool(true)),
    ]);
    assert!(renderer.snapshot(&plain, 1280, 720, 1., &input)?.rgba == actual);
    root.children[0].set_property(
        "render-extensions",
        Value::StringList(vec!["test/quality".into(), "test/ray-off".into()]),
    );
    let (shot, report) =
        crate::measure_render_features(|| renderer.snapshot(&root, 1280, 720, 1., &input));
    shot?;
    assert!(
        report
            .samples
            .iter()
            .any(|s| s.name == "temporal-reconstruction")
    );
    assert_eq!(renderer.scene_draw_stats().last_raster_size, [960, 540]);
    assert_eq!(renderer.render_quality(), RenderQuality::Native);
    renderer.snapshot(&plain, 1280, 720, 1., &input)?;
    assert_eq!(renderer.scene_draw_stats().last_raster_size, [1280, 720]);
    if !matches!(
        std::env::var("XRACK_RAY_TRACING").as_deref(),
        Ok("off" | "0")
    ) {
        let _ray = register_render_feature("test/ray-on", RenderFeature::ray_tracing(true))?;
        plain.children[0].set_property(
            "render-extensions",
            Value::StringList(vec!["test/ray-on".into()]),
        );
        let (shot, report) =
            crate::measure_render_features(|| renderer.snapshot(&plain, 1280, 720, 1., &input));
        shot?;
        assert!(report.samples.iter().any(|s| s.name == "ray-tracing"));
        assert!(renderer.scene_draw_stats().ray_frames > 0);
    }
    Ok(())
}

fn resident_test_batch() -> crate::gpu_world::Batch {
    use crate::gpu_world::{Batch, Joint, Skin, Vertex, VirtualTexture, Volume};
    Batch {
        capacity: 1,
        vertices: [[-1., -1., 0.], [1., -1., 0.], [0., 1., 0.]]
            .into_iter()
            .map(|position| Vertex {
                position,
                normal: [0., 0., 1.],
                uv: [0.5; 2],
                bones: [0; 8],
                weights: [1., 0., 0., 0., 0., 0., 0., 0.],
            })
            .collect(),
        skin: Skin::Baked {
            joints: 1,
            palette: vec![Joint::default()],
        },
        texture: VirtualTexture {
            edge: 8,
            side: 2,
            slots: 2,
            uploads_per_frame: 1,
            root: vec![255; 256],
        },
        volume: Volume {
            origin: [-4.; 3],
            spacing: 1.,
            size: [9; 3],
            bounces: 2,
            reflectance: 0.5,
        },
    }
}

#[test]
#[cfg(all(xrg_live, not(target_family = "wasm")))]
#[ignore = "requires meshlet and depth support"]
fn rdg_forward_world_depth_rebinds_when_the_viewport_resizes() -> Result<()> {
    use crate::gpu_world::{Actor, Frame, GpuScene, GpuWorld};
    use crate::rdg::{Access, Kind};
    use std::rc::Rc;
    use xrack_layout::{Size, StackTransitions};
    let world = GpuWorld::register_scene(
        "test/rdg-depth",
        resident_test_batch(),
        GpuScene {
            meshlets: true,
            occluders: vec![0],
            voxelize: false,
            ..Default::default()
        },
        |_| Ok(None),
    )?;
    let mut renderer = setup()?;
    renderer.set_render_thread(true)?;
    if !renderer.canvas.renderer().has_render_thread()
        || !renderer.supports_window_handoff()
        || crate::RenderOptimizer::configured() == crate::RenderOptimizer::Native
    {
        return Ok(());
    }
    let input = Interaction::default();
    for (i, (w, h)) in [(320, 180), (383, 211), (320, 180)].into_iter().enumerate() {
        world.submit(Frame {
            actors: vec![Actor::default()],
            ..Default::default()
        })?;
        let mut root = screen::lit_scene(w, h, false)?;
        root.children[0].set_properties([
            ("scene-hdr", Value::Bool(true)),
            ("multisampling", Value::Bool(false)),
            ("fxaa", Value::Bool(false)),
            ("bloom", Value::Bool(false)),
            (
                "render-extensions",
                Value::StringList(vec![world.name().into()]),
            ),
        ]);
        camera(&mut root, i as f64 * 3., true);
        let target = renderer.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("world view"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[wgpu::TextureFormat::Rgba8UnormSrgb],
        });
        let layout =
            Rc::new(renderer.layout_with_input(&root, Size::new(w as f32, h as f32), &input));
        renderer.arm_window_handoff();
        let mut submit = || {
            renderer.draw_window_prepared(
                &root,
                &layout,
                &target,
                1.,
                &input,
                &StackTransitions::default(),
            )
        };
        let worker = if i == 2 {
            let (draw, report) = crate::rdg::capture(&mut submit);
            draw?;
            assert!(
                report
                    .events
                    .iter()
                    .any(|e| e["type"] == "display_handoff" && e["tracked"] == true)
            );
            assert!(
                !report
                    .events
                    .iter()
                    .any(|e| e["type"] == "submission_error")
            );
            assert_eq!(report.pending_workers(), 1);
            Some(report)
        } else {
            submit()?;
            None
        };
        let stats = world.statistics();
        assert!(stats.last_error.is_none(), "{:?}", stats.last_error);
        let graph = renderer
            .pending_window_graph()
            .ok_or_else(|| format!("missing world window graph for {w}x{h}"))?;
        println!(
            "world viewport {w}x{h}, depths={} {:?}",
            stats.depth_builds,
            graph
                .passes
                .iter()
                .map(|p| p.name.as_str())
                .collect::<Vec<_>>()
        );
        let task = |name: &str| {
            graph
                .passes
                .iter()
                .find(|p| p.name.ends_with(name))
                .ok_or_else(|| format!("missing {name}"))
        };
        let pyramid = task("/DepthPyramid")?;
        let cull = task("/MeshletCull")?;
        let draw = task("/Forward")?;
        if crate::viewport_gpu_timing::deferred::available() {
            for name in [
                "/Classify",
                "/Compact",
                "/Occluders",
                "/DepthPyramid",
                "/MeshletCull",
                "/ClearDemand",
                "/Forward",
            ] {
                assert!(!task(name)?.recorded, "expected deferred {name}");
            }
        }
        assert!(pyramid.dependencies.contains(&task("/Occluders")?.index));
        assert!(cull.dependencies.contains(&pyramid.index));
        assert!(
            draw.dependencies.contains(&cull.index)
                || draw.dependencies.iter().any(|&id| graph
                    .passes
                    .iter()
                    .any(|p| p.index == id && p.dependencies.contains(&cull.index)))
        );
        assert!(
            graph
                .resources
                .iter()
                .flatten()
                .any(|l| l.name.ends_with("occluder depth")
                    && matches!(l.kind,Kind::Attachment{size,..} if size==[w,h]))
        );
        let mut extent = [w, h];
        let mut bytes = 0;
        while extent != [1, 1] {
            extent = extent.map(|n| n.div_ceil(2));
            bytes += u64::from(extent[0] * extent[1]) * 8;
        }
        assert!(
            cull.barriers
                .iter()
                .any(|t| t.to == Access::StorageRead && t.range == (0..bytes))
        );
        let (_, report) = crate::rdg::capture(|| crate::rdg::observe("planned submission", graph));
        if i == 1 {
            report.save_test("world-window")?;
        }
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        renderer.dispatch_window(move |_, _| {
            let _ = tx.send(());
        });
        rx.recv_timeout(std::time::Duration::from_secs(30))?;
        if let Some(report) = worker {
            assert_eq!(report.pending_workers(), 0);
            let json = report.json();
            let event = json["events"]
                .as_array()
                .and_then(|events| {
                    events
                        .iter()
                        .find(|v| v["thread"] == "window" && v["mode"] == "window stages")
                })
                .ok_or("missing worker completion")?;
            assert!(
                event["spans"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|v| v["name"] == "Scene")
            );
            if crate::viewport_gpu_timing::deferred::available() {
                let tasks = json["events"]
                    .as_array()
                    .and_then(|es| es.iter().find(|e| e["mode"] == "window scene"))
                    .ok_or("missing linked world spans")?;
                assert!(tasks["offset_ns"].is_u64());
                assert!(
                    tasks["spans"]
                        .as_array()
                        .is_some_and(|spans| spans.iter().any(|s| s["name"]
                            .as_str()
                            .is_some_and(|n| n.ends_with("/DepthPyramid"))))
                );
            }
            report.save_test("window-worker")?;
        }
        let pixels = crate::PixelReadback::begin(&renderer.device, &renderer.queue, &target)
            .wait(&renderer.device)?;
        assert!(pixels.chunks_exact(4).any(|p| p != &pixels[..4]));
    }
    Ok(())
}

#[test]
#[ignore = "requires a GPU for fog and resident GI"]
fn render_feature_fog_and_voxel_resume() -> Result<()> {
    use crate::{
        RenderFeature,
        gpu_world::{Actor, Frame, GpuScene, GpuWorld},
        register_render_feature,
    };
    use xrack_runtime::{
        Vector3D,
        scene3d::{Point3D, record_fog_volumes},
    };
    let _fog = register_render_feature("test/fog", RenderFeature::volumetric_fog(false))?;
    let _off = register_render_feature("test/off", RenderFeature::voxel_gi(false))?;
    let _on = register_render_feature("test/on", RenderFeature::voxel_gi(true))?;
    let mut renderer = setup()?;
    let mut root = scene(32, false);
    // Ray sampling changes between frames even with accumulation disabled.
    // Compare the two raster fog paths with the same deterministic lighting.
    root.children[0].set_property("ray-tracing", Value::Bool(false));
    let input = Interaction::default();
    let clean = renderer.snapshot(&root, 640, 360, 1., &input)?.rgba;
    let fog = RecordValue::new(
        "Fog",
        [
            ("position", Value::Point3D(Point3D::new(0., 0., 0.))),
            ("size", Value::Vector3D(Vector3D::new(20., 20., 20.))),
            ("density", Value::Float(0.4)),
            ("color", Value::Color(Color(0xff2211ff))),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect(),
    );
    root.children[0].set_property(
        "fog-volumes",
        Value::SceneFogVolumes(record_fog_volumes(&RecordList::new("Fog", vec![fog]))),
    );
    assert!(renderer.snapshot(&root, 640, 360, 1., &input)?.rgba != clean);
    root.children[0].set_property(
        "render-extensions",
        Value::StringList(vec!["test/fog".into()]),
    );
    let (off, report) =
        crate::measure_render_features(|| renderer.snapshot(&root, 640, 360, 1., &input));
    let off = off?.rgba;
    assert!(!report.samples.iter().any(|s| s.name == "volumetric-fog"));
    assert!(
        off == clean,
        "fog disabled: {} differing channels, first pixels {:?} and {:?}",
        off.iter().zip(&clean).filter(|(a, b)| a != b).count(),
        &off[..4],
        &clean[..4]
    );
    let batch = resident_test_batch();
    let world = GpuWorld::register_scene(
        "test/probes",
        batch,
        GpuScene {
            voxelize: true,
            ..Default::default()
        },
        |_| Ok(None),
    )?;
    world.submit(Frame {
        actors: vec![Actor::default()],
        indirect_gain: 1.,
        history: 0.7,
        ..Default::default()
    })?;
    root.children[0].remove_property("fog-volumes");
    for (i, name) in ["test/off", "test/on", "test/off", "test/on"]
        .into_iter()
        .enumerate()
    {
        root.children[0].set_property(
            "render-extensions",
            Value::StringList(vec![world.name().into(), name.into()]),
        );
        let before = world.statistics().probe_updates;
        let (shot, report) = crate::rdg::capture(|| renderer.snapshot(&root, 640, 360, 1., &input));
        shot?;
        if crate::RenderOptimizer::configured() != crate::RenderOptimizer::Native {
            let (_, plan) = report
                .graphs
                .iter()
                .find(|(name, _)| name == "forward dependencies")
                .ok_or_else(|| {
                    format!(
                        "missing world graph: {:?}",
                        report.graphs.iter().map(|(s, _)| s).collect::<Vec<_>>()
                    )
                })?;
            let draw = plan
                .passes
                .iter()
                .find(|p| p.name == "Forward")
                .ok_or("missing world draw")?;
            let linked = plan
                .passes
                .iter()
                .filter(|p| p.name.starts_with("world 1/"))
                .collect::<Vec<_>>();
            println!(
                "world forward graph {i} linked={} bindings={}",
                linked.len(),
                draw.uses.len()
            );
            assert!(!linked.is_empty());
            assert!(
                linked.iter().any(|p| draw.dependencies.contains(&p.index)),
                "missing world buffer producer"
            );
            assert!(
                draw.barriers
                    .iter()
                    .any(|b| b.to == crate::rdg::Access::Indirect)
            );
            if i == 1 {
                report.save_test("world-forward")?;
            }
        }
        let stats = world.statistics();
        assert!(stats.last_error.is_none(), "{:?}", stats.last_error);
        assert!(stats.voxel_updates > 0);
        assert_eq!(stats.probe_updates > before, i % 2 != 0);
    }
    Ok(())
}

#[test]
fn shared_skin_batches_recheck_live_poses_and_preserve_pixels() -> Result<()> {
    use xrack_runtime::{
        VecModel,
        scene3d::{SceneGeometryInput, SceneNodeDefinition, SceneSkinJoint, model_nodes},
    };
    let mesh = skinned_triangle()?;
    let mut window = scene(2, false);
    camera(&mut window, 0., false);
    window.children[0].set_property("camera-orthographic-height", Value::Float(12.));
    window.children[0].set_property("camera-pitch", Value::Float(0.));
    let mut actual = setup()?;
    let mut baseline = setup()?;
    baseline.use_reference_batches()?;
    let mut prior = None;
    // Positions, meshes and instance rows are stable. Only the joint
    // poses change between frames, including a split and a later rejoin.
    for split in [false, true, false] {
        let rows = VecModel::from((0..320).collect::<Vec<usize>>());
        let model = model_nodes(&rows, |row| {
            let i = row / 2;
            let joint = format!("joint-{i}");
            let mut spec = SceneNodeDefinition {
                id: format!("unit-{i}"),
                visible: true,
                opacity: 1.,
                layers: u64::MAX,
                position: [(i % 16) as f64 - 7.5, (i / 16) as f64 - 4.5, 0.],
                scale: [1.; 3],
                color: Color(0x55cc88ff),
                instance_count_override: -1,
                lod_bias: 1.,
                camera_lod_bias: 1.,
                instancing_lod_range: [0., -1.],
                instancing_lod_factor: -1.,
                ..Default::default()
            };
            if row % 2 == 0 {
                spec.geometry = Some(SceneGeometryInput::Authored(Some(mesh.clone())));
                spec.skin_joints = Some(Arc::from([SceneSkinJoint::new(&joint, None)?]));
                spec.instance_data = Some([i as f64, 0., 0., 1.]);
            } else {
                spec.id = joint;
                if split && i % 2 == 1 {
                    spec.position[0] += 0.25;
                }
            }
            spec.prepare(|_| None, true)
        });
        assert_eq!(model.objects().len(), 160);
        assert!(model.objects().iter().all(|o| o.skin_palette().is_some()));
        window.children[0].set_property("model", Value::SceneObjects(model));
        let input = Interaction::default();
        let a = actual.scene_draw_stats().color_draws;
        let b = baseline.scene_draw_stats().color_draws;
        let left = actual.snapshot(&window, 640, 360, 1., &input)?.rgba;
        let right = baseline.snapshot(&window, 640, 360, 1., &input)?.rgba;
        let merged = actual.scene_draw_stats().color_draws - a;
        let original = baseline.scene_draw_stats().color_draws - b;
        eprintln!("skin split={split}: {original} draws, {merged} after batching");
        assert!(left == right, "split={split}");
        if let Some(prior) = prior {
            assert!(left != prior, "pose change must be visible");
        }
        prior = Some(left);
        if crate::scene3d::instances::batch_materials() {
            assert!(merged > 0 && merged < original);
        }
    }
    Ok(())
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn game_window_handoff_preserves_hud_pixels_and_timing() -> Result<()> {
    use std::{rc::Rc, time::Duration};
    use xrack_layout::{Size, StackTransitions};
    let mut renderer = setup()?;
    let mut reference = setup()?;
    renderer.set_render_thread(true)?;
    if !renderer.canvas.renderer().has_render_thread()
        || renderer.canvas.renderer().submission_slicing().is_some()
        || std::env::var_os("XRACK_XRG_FRAME_BUDGET").is_some()
    {
        return Ok(());
    }
    assert!(
        renderer.supports_window_handoff(),
        "automatic frame tuning must allow worker submission"
    );
    let target = renderer.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Certified game window"),
        size: wgpu::Extent3d {
            width: 1280,
            height: 832,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[wgpu::TextureFormat::Rgba8UnormSrgb],
    });
    let mut root = scene(4096, false);
    let view = &mut root.children[0];
    view.set_property("width", Length(1280.).into());
    view.set_property("height", Length(832.).into());
    view.set_property("cache-rendering", Value::Bool(false));
    let mut hud = Node::new("Rectangle", None);
    hud.set_property("width", Length(64.).into());
    hud.set_property("height", Length(32.).into());
    hud.set_property("color", Value::Color(Color(0xe82d50ff)));
    root.children.push(hud);
    let input = Interaction::default();
    for yaw in [2., 5., -2., 7., 12.] {
        // Start with an untimed HDR frame. Its terminal transform belongs
        // to the worker. Later frames must preserve the timing path.
        let hdr = yaw == 2.;
        renderer.set_lod_timing_enabled(!hdr);
        root.children[0].set_property("scene-hdr", Value::Bool(hdr));
        root.children[0].set_property(
            "scene-brightness",
            Value::Float(if hdr { 0.86 } else { 1. }),
        );
        camera(&mut root, yaw, true);
        let layout = Rc::new(renderer.layout_with_input(&root, Size::new(1280., 832.), &input));
        let expected =
            reference.snapshot_prepared(&root, layout.as_ref().clone(), 1280, 832, 1., &input)?;
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        renderer.arm_window_handoff();
        renderer.arm_window_underlay(&target);
        renderer.draw_window_prepared(
            &root,
            &layout,
            &target,
            1.,
            &input,
            &StackTransitions::default(),
        )?;
        if hdr {
            assert!(
                renderer
                    .window_commands
                    .as_ref()
                    .is_some_and(|job| job.has_display())
            );
        }
        renderer.dispatch_window(move |_, _| tx.send(std::thread::current().id()).unwrap());
        assert_ne!(
            rx.recv_timeout(Duration::from_secs(15))?,
            std::thread::current().id()
        );
        let actual = crate::PixelReadback::begin(&renderer.device, &renderer.queue, &target)
            .wait(&renderer.device)?;
        assert!(actual == expected.rgba, "window mismatch at {yaw}");
        renderer.poll_viewport_gpu_timing();
    }
    let stats = renderer.scene_draw_stats();
    assert_eq!(stats.direct_underlays, 5);
    println!(
        "window handoff verified {} matching frames, live MLIR {}",
        stats.direct_underlays,
        crate::RenderOptimizer::live_available()
    );
    if renderer
        .device
        .features()
        .contains(wgpu::Features::TIMESTAMP_QUERY)
    {
        assert!(renderer.lod_gpu_span().is_some());
    }
    assert!(renderer.viewport_statistics().is_none());
    if supported(&renderer.device, 4096 * INSTANCE_STRIDE)
        && super::super::SceneUploads::supports_replay(&renderer.device)
    {
        assert!(stats.viewport_bundle_hits > 0);
    }
    renderer.set_lod_timing_enabled(false);
    assert!(renderer.lod_gpu_span().is_none());
    Ok(())
}

#[test]
fn standalone_sprites_keep_the_resident_table_and_match_cold_draws() -> Result<()> {
    use xrack_runtime::{InstanceTable3D, scene3d::ParticleEmitterDefinition};
    let mut renderer = setup()?;
    if !super::super::super::instance_compact::eligible(&renderer.device, 4096 * INSTANCE_STRIDE)
        || !super::super::batch_materials()
    {
        return Ok(());
    }
    let table = InstanceTable3D::from_rows((0..4096).map(|row| {
        [
            [0.04, 0., 0., (row % 64) as f32 * 0.25 - 8.],
            [0., 0.04, 0., (row / 64) as f32 * 0.1 - 3.2],
            [0., 0., 0.04, 0.],
            [1., 0.2, 0.6, 1.],
            [0.; 4],
        ]
    }))
    .unwrap();
    let mut window = table_scene(&table, 0., 0., 1., Color(0xffffffff));
    // Ray tracing consumes the full live geometry and deliberately opts out
    // of resident table replay, even on hardware where it is the default.
    window.children[0].set_property("ray-tracing", Value::Bool(false));
    let Some(Value::SceneObjects(model)) = window.children[0].properties.get("model") else {
        panic!("model");
    };
    assert!(model.table_projection().is_some(), "table did not project");
    let emitter = ParticleEmitterDefinition {
        rate: 24.,
        max_particles: 16,
        ..Default::default()
    }
    .prepare(|_, _| None, |_, _, _| None, |_| None)
    .unwrap();
    window.children[0].set_property(
        "particle-emitters",
        Value::SceneParticleEmitters(vec![emitter].into()),
    );
    let input = Interaction::default();
    assert!(!crate::scene3d::particles::needs_live_geometry(
        &window.children[0]
    ));
    for (yaw, time) in [(1., 0.25), (2., 0.5), (3., 0.6)] {
        camera(&mut window, yaw, true);
        window.children[0].set_property("particle-time", Value::Float(time));
        let actual = renderer.snapshot(&window, 640, 360, 1., &input)?.rgba;
        let expected = setup()?.snapshot(&window, 640, 360, 1., &input)?.rgba;
        assert!(actual == expected, "sprite and table mismatch at yaw {yaw}");
    }
    let stats = renderer.scene_draw_stats();
    assert!(stats.particle_instances > 0);
    assert!(stats.resident_table_views > 0);
    Ok(())
}

/// A paired scene and HUD workload. Keep both renderers on one device and
/// alternate order. Polling is outside the CPU submission interval.
#[test]
#[cfg(not(target_family = "wasm"))]
#[ignore = "requires timestamp queries and XRACK_RDG_BENCH_PACKAGE"]
fn benchmark_adaptive_scene() -> Result<()> {
    let package = std::fs::read_to_string(std::env::var("XRACK_RDG_BENCH_PACKAGE")?)?;
    let feature = crate::RenderFeature::from_compiled_effects(
        &package,
        &[[1.13, 0., 0.], [1., 0., 0.], [0., 1., 0.], [0.9, 1.1, 0.7]],
    )?;
    let _handle = crate::register_render_feature("bench/blur", feature)?;
    let baseline = std::env::var_os("XRACK_RDG_BASE_PACKAGE")
        .map(|path| -> Result<_> {
            let source = std::fs::read_to_string(path)?;
            let old = crate::RenderFeature::from_compiled_effects(
                &source,
                &[[1.13, 0., 0.], [1., 0., 0.], [0., 1., 0.], [0.9, 1.1, 0.7]],
            )?;
            Ok(crate::register_render_feature("bench/base", old)?)
        })
        .transpose()?;
    let names = [
        if baseline.is_some() {
            "bench/base"
        } else {
            "bench/blur"
        },
        "bench/blur",
    ];
    let rotation = std::env::var("XRACK_EFFECT_ROUND")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or_default();
    let gpu = pollster::block_on(crate::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut engines = [
        Renderer::with_device(gpu.clone())?,
        Renderer::with_device(gpu)?,
    ];
    println!(
        "device={} backend={:?}",
        engines[0].adapter.get_info().name,
        engines[0].device.adapter_info().backend
    );
    for (i, engine) in engines.iter_mut().enumerate() {
        engine.set_render_quality(crate::RenderQuality::Native);
        engine
            .scene3d
            .postprocess
            .effects
            .benchmark_adaptation(i == 1 || baseline.is_some());
        if i == 0 && baseline.is_some() && std::env::var_os("XRACK_RDG_PREVIOUS").is_some() {
            engine.scene3d.postprocess.effects.reference_selection();
        }
    }
    let mut window = scene(2048, false);
    let mut hud = Node::new("Rectangle", None);
    hud.properties.insert("width", Length(128.).into());
    hud.properties.insert("height", Length(32.).into());
    hud.properties
        .insert("color", Value::Color(Color(0xe82d50ff)));
    window.children.push(hud);
    let input = Interaction::default();
    for (width, height) in [(1920u32, 1080u32), (3840, 2160)] {
        let view = &mut window.children[0];
        view.set_property("width", Length(width as f64).into());
        view.set_property("height", Length(height as f64).into());
        view.set_property("cache-rendering", Value::Bool(false));
        view.set_property("ray-tracing", Value::Bool(false));
        view.set_property(
            "render-extensions",
            Value::StringList(vec!["bench/blur".into()]),
        );
        let target = engines[0].device.create_texture(&wgpu::TextureDescriptor {
            label: Some("RDG offscreen scene"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let captures = [
            crate::GpuPassCapture::default(),
            crate::GpuPassCapture::default(),
        ];
        let mut windows = [window.clone(), window.clone()];
        for (w, name) in windows.iter_mut().zip(names) {
            w.children[0].set_property("render-extensions", Value::StringList(vec![name.into()]));
        }
        let frames = std::env::var("XRACK_RDG_SCENE_FRAMES")
            .ok()
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(64)
            .clamp(64, 512);
        for round in 0..frames {
            for w in &mut windows {
                camera(w, (round % 64) as f64 * 0.16 - 6., true);
            }
            let order = if (round + rotation) % 2 == 0 {
                [0, 1]
            } else {
                [1, 0]
            };
            for i in order {
                let renderer = &mut engines[i];
                let id = round as u64 + 1;
                captures[i].sample(renderer, id, 1);
                let start = Instant::now();
                let (result, mut report) = crate::measure_render_features(|| {
                    renderer.draw_offscreen(&windows[i], &target, 1., &input)
                });
                let (_, image) = result?;
                let queued = Instant::now();
                renderer.device.poll(wgpu::PollType::wait_indefinitely())?;
                let completed = Instant::now();
                renderer.poll_viewport_gpu_timing();
                let rows = captures[i].intervals(id);
                let begin = rows.iter().map(|r| r.2).min().ok_or("no GPU sample")?;
                let end = rows.iter().map(|r| r.3).max().ok_or("no GPU sample")?;
                report.poll();
                let sample = report
                    .samples
                    .iter()
                    .find(|s| s.name == names[i])
                    .ok_or("missing scene effect")?;
                let route = sample.route;
                let stats = renderer.scene_draw_stats();
                assert!(stats.color_draws > 0);
                println!(
                    "scene,{width},{round},{i},{route},{},{},{},{},{}",
                    (queued - start).as_nanos(),
                    (completed - start).as_nanos(),
                    end - begin,
                    rows.len(),
                    sample.gpu_nanos.map(|n| n.to_string()).unwrap_or_default()
                );
                drop(image);
            }
        }
        for (i, engine) in engines.iter().enumerate() {
            for entry in engine
                .specialization_feedback()
                .iter()
                .filter(|e| e.family == crate::specialization::OFFLINE && e.size == [width, height])
            {
                println!(
                    "feedback,{width},{i},{},{},{},{},{},{},{},{},{},{},{},{}",
                    entry.program,
                    entry.settled,
                    entry.restored,
                    entry.kernel_ns.unwrap_or_default(),
                    entry.frame_ns.unwrap_or_default(),
                    entry.accepted,
                    entry.rejected,
                    entry.switches,
                    entry.vetoes,
                    entry.retests,
                    entry.deferred,
                    entry.warming
                );
            }
        }
        crate::scene3d::xrs_profile::drain();
        if width == 3840
            && let Some(dir) = std::env::var_os("XRACK_FEEDBACK_REPORT")
        {
            let (_, mut report) = crate::rdg::capture(|| ());
            report.attach_feedback(&engines[1]);
            let path = std::path::PathBuf::from(dir);
            std::fs::write(
                path.join("feedback.json"),
                serde_json::to_vec_pretty(&report.json())?,
            )?;
            std::fs::write(path.join("feedback.html"), report.html())?;
        }
        let a = engines[0]
            .snapshot(&windows[0], width, height, 1., &input)?
            .rgba;
        let b = engines[1]
            .snapshot(&windows[1], width, height, 1., &input)?
            .rgba;
        assert_eq!(a.len(), b.len());
        let delta = a
            .iter()
            .zip(&b)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap_or_default();
        let differing = a.iter().zip(&b).filter(|(a, b)| a != b).count();
        println!("scene_parity,{width},{delta},{differing},{}", a.len());
        assert!(delta <= 1, "display channel delta {delta}");
    }
    Ok(())
}

/// Exercise a public typed plugin and a native AO region in one real view.
/// Transparent draws preserve the target but exercise real GPU work.
#[cfg(not(target_family = "wasm"))]
#[test]
#[ignore = "requires a GPU with timestamp queries"]
fn specialization_unifies_ao_and_plugin_without_inspector() -> Result<()> {
    use crate::{
        FeatureResources, RenderFeatureGraph, RenderFeaturePlugin, SceneExtensionRender,
        register_render_plugin, specialization::Family,
    };
    use std::{cell::Cell, rc::Rc};
    #[derive(Clone, Copy)]
    enum Overlay {
        Single,
        Split,
    }
    struct Plugin(Rc<Cell<u8>>, std::cell::OnceCell<wgpu::RenderPipeline>);
    impl RenderFeaturePlugin for Plugin {
        fn declare(&self, g: &mut RenderFeatureGraph) -> std::result::Result<(), String> {
            g.color("overlay", &[], false)
        }
        fn execute(
            &self,
            _: &str,
            ctx: &mut SceneExtensionRender<'_>,
            _: FeatureResources<'_>,
        ) -> std::result::Result<(), String> {
            let pipeline = self.1.get_or_init(|| transparent_overlay(ctx));
            let path = Family::new(
                "test overlay",
                1,
                ("single", Overlay::Single),
                ("split", Overlay::Split),
            )
            .choose_frame(ctx.frame.size, ctx.color_format);
            let count = match path {
                Overlay::Single => 1,
                Overlay::Split => 2,
            };
            self.0.set(self.0.get() | count);
            for _ in 0..count {
                let mut pass = ctx.begin_color_pass();
                pass.set_pipeline(pipeline);
                pass.draw(0..3, 0..1);
            }
            Family::new("test segment", 3, ("one", 1), ("two", 2)).record_region(
                ctx.frame.size,
                ctx.color_format,
                |passes| {
                    for _ in 0..passes {
                        let mut pass = ctx.begin_color_pass();
                        pass.set_pipeline(pipeline);
                        pass.draw(0..3, 0..1);
                    }
                    Ok(())
                },
            )
        }
    }
    let mut renderer = setup()?;
    if !renderer
        .device
        .features()
        .contains(wgpu::Features::TIMESTAMP_QUERY)
        || !crate::rdg::adaptive()
    {
        return Ok(());
    }
    renderer.set_render_quality(crate::RenderQuality::Native);
    let seen = Rc::new(Cell::new(0));
    let _plugin = register_render_plugin("test/overlay", Plugin(seen.clone(), Default::default()))?;
    let input = Interaction::default();
    // AO runs at half resolution and requires at least 512² depth samples.
    let (w, h) = (1280, 864);
    let (mut root, models) = moving_ao_scene(w, h);
    root.children[0].set_property(
        "render-extensions",
        Value::StringList(vec!["test/overlay".into()]),
    );
    let mut issued = 0;
    for frame in 0..160 {
        root.children[0].set_property("model", models[frame % 2].clone());
        renderer.snapshot(&root, w, h, 1., &input)?;
        let observations = renderer.specialization_feedback();
        let total: u32 = observations.iter().map(|v| v.accepted).sum();
        let started = renderer.specializations.started();
        assert!(started <= 1, "two experiments in one frame");
        issued += started;
        assert!(total <= issued);
        if observations.len() >= 3 && observations.iter().all(|v| v.settled) {
            break;
        }
    }
    let feedback = renderer.specialization_feedback();
    println!("shared feedback {feedback:?}");
    assert_eq!(seen.get(), 3);
    assert!(feedback.iter().any(|v| v.family == "test segment"
        && v.settled
        && v.kernel_ns.is_some()
        && v.frame_ns.is_some()));
    assert!(feedback.iter().any(|v| v.family == "test overlay"
        && v.settled
        && v.frame_ns.is_some()
        && v.kernel_ns.is_none()));
    if std::env::var_os("XRACK_INCREMENTAL_AO").is_none() {
        assert!(feedback.iter().any(|v| v.family == "ambient occlusion"
            && v.settled
            && v.kernel_ns.is_some()
            && v.frame_ns.is_some()));
    }
    assert!(
        renderer
            .specialization_feedback()
            .iter()
            .all(|e| e.family != crate::specialization::OFFLINE)
    );
    let timeline = crate::GpuPassCapture::default();
    timeline.sample(&mut renderer, 1, 1);
    let (shot, mut report) = crate::rdg::capture(|| renderer.snapshot(&root, w, h, 1., &input));
    let pixels = shot?.rgba;
    renderer.device.poll(wgpu::PollType::wait_indefinitely())?;
    renderer.poll_viewport_gpu_timing();
    report.attach_gpu(&timeline, 1);
    report.attach_feedback(&renderer);
    assert!(report.html().contains("test overlay"));
    let mut reference = setup()?;
    reference.set_render_quality(crate::RenderQuality::Native);
    root.children[0].set_property("render-extensions", Value::StringList(vec![]));
    let original = reference.snapshot(&root, w, h, 1., &input)?.rgba;
    assert!(original == pixels, "adaptive output changed");
    if let Some(dir) = std::env::var_os("XRACK_SPECIALIZATION_REPORT") {
        let dir = std::path::PathBuf::from(dir);
        std::fs::write(dir.join("families.html"), report.html())?;
        std::fs::write(
            dir.join("families.json"),
            serde_json::to_vec_pretty(&report.json())?,
        )?;
    }
    Ok(())
}

#[cfg(not(target_family = "wasm"))]
fn transparent_overlay(ctx: &crate::SceneExtensionRender<'_>) -> wgpu::RenderPipeline {
    // DX12 may discard empty passes entirely. A transparent fullscreen
    // triangle exercises color blending while leaving every pixel intact.
    let shader = ctx
        .device
        .create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("test transparent draw"),
            source: wgpu::ShaderSource::Wgsl(
                r#"
            @vertex fn plane(@builtin(vertex_index) vertex:u32)->@builtin(position) vec4f{
                let uv=vec2f(f32((vertex<<1u)&2u),f32(vertex&2u));
                return vec4f(uv*2.-1.,0.,1.);
            }
            @fragment fn clear()->@location(0) vec4f { return vec4f(0.); }
        "#
                .into(),
            ),
        });
    ctx.device
        .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("test transparent draw"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("plane"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("clear"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: ctx.color_format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: ctx.depth.filter(|d| d.sample_count == 1).map(|d| {
                wgpu::DepthStencilState {
                    format: d.format,
                    depth_compare: Some(wgpu::CompareFunction::Always),
                    depth_write_enabled: Some(false),
                    stencil: Default::default(),
                    bias: Default::default(),
                }
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        })
}

#[cfg(not(target_family = "wasm"))]
fn moving_ao_scene(w: u32, h: u32) -> (Node, [Value; 2]) {
    let mut root = scene(360, false);
    root.children[0].set_properties([
        ("width", Length(w as f64).into()),
        ("height", Length(h as f64).into()),
        ("ambient-occlusion", Value::Bool(true)),
        ("ao-softness", Value::Float(0.)),
        ("ray-tracing", Value::Bool(false)),
        ("shadows", Value::Bool(false)),
        ("cache-rendering", Value::Bool(false)),
    ]);
    let models = [false, true].map(|moved| {
        scene(360, moved).children[0]
            .properties
            .get("model")
            .unwrap()
            .clone()
    });
    (root, models)
}

/// Compare the previous fixed incremental policy with the shared selector.
/// Alternate order, keep both histories warm, and present identical inputs.
#[cfg(not(target_family = "wasm"))]
#[test]
#[ignore = "paired AO benchmark requires a GPU, timestamp queries and default AO settings"]
fn benchmark_common_ao() -> Result<()> {
    let rotation = std::env::var("XRACK_EFFECT_ROUND")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or_default();
    let gpu = pollster::block_on(crate::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut engines = [
        Renderer::with_device(gpu.clone())?,
        Renderer::with_device(gpu)?,
    ];
    println!(
        "device={} backend={:?}",
        engines[0].adapter.get_info().name,
        engines[0].device.adapter_info().backend
    );
    let (width, height) = (1920, 1080);
    let (mut root, models) = moving_ao_scene(width, height);
    let input = Interaction::default();
    // Create both SceneGpu instances without enrolling either AO policy.
    root.children[0].set_property("ambient-occlusion", Value::Bool(false));
    for engine in &mut engines {
        engine.set_render_quality(crate::RenderQuality::Native);
        engine.snapshot(&root, width, height, 1., &input)?;
    }
    engines[0]
        .scene3d
        .scene
        .as_mut()
        .unwrap()
        .occlusion
        .fixed_incremental();
    root.children[0].set_property("ambient-occlusion", Value::Bool(true));
    let target = engines[0].device.create_texture(&wgpu::TextureDescriptor {
        label: Some("AO benchmark"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let captures = [
        crate::GpuPassCapture::default(),
        crate::GpuPassCapture::default(),
    ];
    for round in 0..128 {
        root.children[0].set_property("model", models[1 - round % 2].clone());
        let first = (round + rotation) % 2;
        for i in [first, 1 - first] {
            let renderer = &mut engines[i];
            let id = round as u64 + 1;
            captures[i].sample(renderer, id, 1);
            let start = Instant::now();
            let (_, image) = renderer.draw_offscreen(&root, &target, 1., &input)?;
            let queued = Instant::now();
            renderer.device.poll(wgpu::PollType::wait_indefinitely())?;
            let completed = Instant::now();
            renderer.poll_viewport_gpu_timing();
            let rows = captures[i].intervals(id);
            let span = |ao: bool| -> Result<u64> {
                let active = rows.iter().filter(|(_, name, _, _)| {
                    !ao || name.contains("AO ") || name.contains("screen-space ambient occlusion")
                });
                let begin = active
                    .clone()
                    .map(|r| r.2)
                    .min()
                    .ok_or("missing GPU interval")?;
                Ok(active.map(|r| r.3).max().unwrap() - begin)
            };
            let local = span(true)?;
            assert!(local > 0);
            println!(
                "family,{round},{i},{},{},{},{local}",
                (queued - start).as_nanos(),
                (completed - start).as_nanos(),
                span(false)?
            );
            drop(image);
        }
    }
    assert!(
        !engines[0]
            .specialization_feedback()
            .iter()
            .any(|v| v.family == "ambient occlusion")
    );
    let feedback = engines[1].specialization_feedback();
    println!("AO feedback {feedback:?}");
    assert!(
        feedback
            .iter()
            .any(|v| v.family == "ambient occlusion" && v.settled)
    );
    root.children[0].set_property("model", models[1].clone());
    let reference = engines[0].snapshot(&root, width, height, 1., &input)?.rgba;
    assert!(
        engines[1].snapshot(&root, width, height, 1., &input)?.rgba == reference,
        "AO differs"
    );
    Ok(())
}
