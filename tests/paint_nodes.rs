//! Offscreen workloads paired with paint_nodes/qt.cpp.
use super::{Harness, TestResult, gpu_readback};
use std::{
    rc::Rc,
    time::{Duration, Instant},
};
use xrack_layout::{Interaction, Point, Size, StackTransitions};
use xrack_renderer_wgpu::{RenderDevice, Renderer, WindowDamage};
use xrack_runtime::{
    Color, Component, CustomItem, GeometryHandle, ItemKind, Length, Node, PaintNode,
    PaintNodeContext, register_custom_item,
};
use xrack_testing::UiDriver;

fn device() -> TestResult<RenderDevice> {
    Ok(pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?)
}

fn place(node: &mut Node, x: f32, y: f32, w: f32, h: f32) {
    for (key, n) in [("x", x), ("y", y), ("width", w), ("height", h)] {
        node.properties.insert(key, Length(f64::from(n)).into());
    }
}

#[test]
fn builtin_nodes_track_local_content_across_moves_and_replacement() -> TestResult {
    let gpu = device()?;
    let mut harness = Harness {
        incremental: Renderer::with_device(gpu.clone())?,
        reference: Renderer::with_device(gpu)?,
        width: 160,
        height: 120,
        scale: 1.,
        format: wgpu::TextureFormat::Rgba8Unorm,
        sample: Default::default(),
    };
    harness.incremental.set_window_damage_forced(true);
    let mut scene = Node::new(ItemKind::Window, None);
    scene
        .properties
        .insert("background", Color(0xffffffff).into());
    let mut preview = Node::new(ItemKind::ColorPreview, None);
    place(&mut preview, 10., 10., 48., 32.);
    preview.properties.insert("color", Color(0xff0000ff).into());
    scene.children.push(preview);
    let input = Interaction::default();
    let pixel = |image: &[u8], x: usize| image[(20 * 160 + x) * 4..(20 * 160 + x) * 4 + 4].to_vec();
    let (_, initial) = harness.compare(&scene, &input, true)?;
    assert_eq!(pixel(&initial, 12), [255, 0, 0, 255]);
    let before = harness.reference.paint_node_stats();
    place(&mut scene.children[0], 20., 10., 48., 32.);
    let (work, moved) = harness.compare(&scene, &input, true)?;
    super::assert_small(work, [160, 120]);
    assert_eq!(pixel(&moved, 12), [255; 4]);
    assert_eq!(pixel(&moved, 24), [255, 0, 0, 255]);
    let after = harness.reference.paint_node_stats();
    assert_eq!(after.updates, before.updates);
    assert!(after.reuses > before.reuses);
    scene.children[0]
        .properties
        .insert("color", Color(0).into());
    let (_, clear) = harness.compare(&scene, &input, true)?;
    assert_ne!(pixel(&clear, 24), pixel(&clear, 28));
    place(&mut scene.children[0], 20., 10., 80., 32.);
    let (_, wide) = harness.compare(&scene, &input, true)?;
    assert_eq!(pixel(&wide, 24), pixel(&wide, 28));
    let mut line = Node::new(ItemKind::ToolSeparator, None);
    place(&mut line, 20., 10., 80., 32.);
    line.properties.insert("stroke-width", Length(4.).into());
    line.properties.insert("color", Color(0x112233ff).into());
    scene.children[0] = line;
    let (_, changed) = harness.compare(&scene, &input, true)?;
    assert_eq!(pixel(&changed, 24), [255; 4]);
    assert_eq!(pixel(&changed, 60), [0x11, 0x22, 0x33, 255]);
    Ok(())
}

struct Badge;
impl CustomItem for Badge {
    fn update_paint_node(&self, ctx: PaintNodeContext<'_>, node: &mut PaintNode) {
        let tint = if ctx.revision % 2 == 1 {
            Color(0xdc281eff)
        } else {
            Color(0x2378beff)
        };
        if !node.set_color(0, tint) {
            node.fill(ctx.bounds, tint);
        }
    }
}

fn tiles(clips: bool, handles: &[GeometryHandle]) -> Node {
    let mut scene = Node::new(ItemKind::Window, None);
    scene
        .properties
        .insert("background", Color(0xffffffff).into());
    for (i, handle) in handles.iter().enumerate() {
        let mut badge = Node::new(ItemKind::CustomItem, None);
        badge.set_geometry_handle(handle);
        badge
            .properties
            .insert("implementation", "bench-badge".to_owned().into());
        let x = (i % 16 * 32 + 2) as f32;
        let y = (i / 16 * 32 + 2) as f32;
        if clips {
            place(&mut badge, -4., -4., 28., 28.);
            for width in [20., 24., 28.] {
                let mut clip = Node::new(ItemKind::Rectangle, None);
                clip.properties.insert("clip", true.into());
                place(&mut clip, 2., 2., width, width);
                clip.children.push(badge);
                badge = clip;
            }
        }
        place(&mut badge, x, y, 28., 28.);
        scene.children.push(badge);
    }
    scene
}

#[test]
fn single_opaque_update_stays_inside_its_clips_and_respects_an_overlay() -> TestResult {
    let _registration = register_custom_item("bench-badge", Badge)?;
    let gpu = device()?;
    let mut harness = Harness {
        incremental: Renderer::with_device(gpu.clone())?,
        reference: Renderer::with_device(gpu)?,
        width: 512,
        height: 288,
        scale: 1.,
        format: wgpu::TextureFormat::Rgba8Unorm,
        sample: Default::default(),
    };
    harness.incremental.set_window_damage_forced(true);
    let handles: Vec<_> = (0..144).map(|_| GeometryHandle::default()).collect();
    let mut scene = tiles(true, &handles);
    let input = Interaction::default();
    for covered in [false, true] {
        if covered {
            let mut overlay = Node::new(ItemKind::Rectangle, None);
            place(&mut overlay, 7., 8., 8., 8.);
            overlay
                .properties
                .insert("background", Color(0x88ff0099).into());
            scene.children.push(overlay);
        }
        let layout = Rc::new(harness.incremental.layout_with_input(
            &scene,
            Size::new(512., 288.),
            &input,
        ));
        harness.compare_prepared(&scene, &layout, &input, true)?;
        // Adding an overlay changes topology and may invalidate the backing.
        // Establish its baseline before the isolated color change.
        harness.compare_prepared(&scene, &layout, &input, true)?;
        let before = harness.incremental.paint_node_stats().solid_patches;
        let mut badge = &mut scene.children[0];
        for _ in 0..3 {
            badge = &mut badge.children[0];
        }
        badge
            .properties
            .insert("revision", (if covered { 2_i64 } else { 1_i64 }).into());
        let (work, _) = harness.compare_prepared(&scene, &layout, &input, true)?;
        super::assert_small(work, [512, 288]);
        assert_eq!(
            harness.incremental.paint_node_stats().solid_patches - before,
            u64::from(!covered)
        );
    }
    Ok(())
}

#[test]
fn adjacent_fills_join_the_parent_batch_and_preserve_pixels() -> TestResult {
    let _registration = register_custom_item("bench-badge", Badge)?;
    let mut renderer = Renderer::with_device(device()?)?;
    let handles: Vec<_> = (0..144).map(|_| GeometryHandle::default()).collect();
    let mut scene = tiles(false, &handles);
    // The frontmost item overlaps another and cannot skip group opacity.
    place(&mut scene.children[143], 10., 10., 28., 28.);
    scene.children[143]
        .properties
        .insert("revision", 1_i64.into());
    scene.children[143]
        .properties
        .insert("opacity", 0.5_f64.into());
    let input = Interaction::default();
    let actual = renderer.snapshot(&scene, 512, 288, 1., &input)?;
    assert_eq!(renderer.paint_node_stats().collected_fills, 143);
    renderer.set_rectangle_optimization_enabled(false);
    let expected = renderer.snapshot(&scene, 512, 288, 1., &input)?;
    assert!(actual.rgba == expected.rgba, "batch pixels changed");
    assert_eq!(renderer.paint_node_stats().updates, 144);
    Ok(())
}

#[test]
fn translated_rows_reuse_moving_geometry_and_match_fresh_layout() -> TestResult {
    let compiled =
        xrack_compiler::compile(include_str!("window_damage.xr"), "tests/window_damage.xr")?;
    let interpreted = xrack_interpreter::load_mlir(&compiled.mlir)?.create("PaintListBench")?;
    interpreted.set("labels", true.into())?;
    let mut generated = window_damage_ui::PaintListBench::new();
    generated.set_labels(true);
    let gpu = device()?;
    let size = Size::new(512., 288.);
    let mut aot = UiDriver::headless(generated, size);
    let mut dynamic = UiDriver::headless(interpreted, size);
    let mut cached = Renderer::with_device(gpu.clone())?;
    let mut live = Renderer::with_device(gpu.clone())?;
    let input = Interaction::default();
    cached.set_render_thread(true)?;
    live.set_render_thread(false)?;
    for delta in [0., 24., 24., -24., 7.5, 16.5, 48., -24.] {
        if delta != 0. {
            let offset = Point { x: 0., y: delta };
            assert!(aot.scroll("records", offset));
            assert!(dynamic.scroll("records", offset));
        }
        let (fresh, layout) = xrack_layout::prepare_scene_with_input(
            aot.component(),
            aot.component().render_shared(),
            size,
            &mut xrack_testing::FixedText,
            aot.input(),
        );
        assert_eq!(&layout, aot.layout());
        // A fresh renderer has no earlier vertex page to hit.
        let mut reference = Renderer::with_device(gpu.clone())?;
        reference.set_render_thread(false)?;
        reference.set_display_batching_enabled(false);
        let expected = reference.snapshot_prepared(&fresh, layout, 512, 288, 1., &input)?;
        let actual =
            cached.snapshot_prepared(aot.scene(), aot.layout().clone(), 512, 288, 1., &input)?;
        let interpreted = live.snapshot_prepared(
            dynamic.scene(),
            dynamic.layout().clone(),
            512,
            288,
            1.,
            &input,
        )?;
        assert!(actual.rgba == expected.rgba, "AOT mismatch after {delta}");
        assert!(
            interpreted.rgba == expected.rgba,
            "interpreter mismatch after {delta}"
        );
        if delta == 24. {
            assert!(aot.row_layout_stats().reused >= 11);
            assert!(cached.display_batch_stats().translated_rows >= 11);
        }
    }
    Ok(())
}

#[test]
fn long_atlas_runs_translate_without_reuploading_every_row() -> TestResult {
    let gpu = device()?;
    let mut component = window_damage_ui::PaintListBench::new();
    component.set_labels(true);
    // A list narrower than its window retains separate per-row scissors.
    let mut ui = UiDriver::headless(component, Size::new(640., 288.));
    let mut renderer = Renderer::with_device(gpu.clone())?;
    renderer.set_render_thread(true)?;

    let input = Interaction::default();
    // The first draw can use fallback glyphs while the atlas is being
    // prepared. Verify both cold frames, then require savings on every move.
    for step in [0., 0., 24., 24., -24., 48.] {
        if step != 0. {
            assert!(ui.scroll("records", Point { x: 0., y: step }));
        }
        let mut scene = ui.scene().clone();
        for row in &mut scene.children[0].children {
            let label = &mut row.children[0].children[0];
            let caption = format!(
                "Long caption for {} in a scrolling row",
                label.text("text").unwrap_or_default()
            );
            label.properties.insert("text", caption.into());
        }
        let mut reference = Renderer::with_device(gpu.clone())?;
        reference.set_render_thread(false)?;
        reference.set_display_batching_enabled(false);
        let draw = |r: &mut Renderer| {
            r.snapshot_prepared(&scene, ui.layout().clone(), 640, 288, 1., &input)
        };
        let before = renderer.retained_text_vertices();
        let actual = draw(&mut renderer)?;
        let expected = draw(&mut reference)?;
        assert!(
            actual.rgba == expected.rgba,
            "moving glyphs diverged at {step}"
        );
        if step != 0. {
            assert!(
                renderer.retained_text_vertices().1 > before.1 + 16384,
                "step {step}, before {before:?}, after {:?}, batches {:?}",
                renderer.retained_text_vertices(),
                renderer.display_batch_stats()
            );
        }
    }
    Ok(())
}

#[test]
fn threaded_list_matches_inline_pixels_and_retains_glyphs() -> TestResult {
    let gpu = device()?;
    let mut renderer = Renderer::with_device(gpu.clone())?;
    let mut reference = Renderer::with_device(gpu)?;
    renderer.set_render_thread(true)?;
    reference.set_render_thread(false)?;
    reference.set_display_batching_enabled(false);
    let mut component = window_damage_ui::PaintListBench::new();
    component.set_labels(true);
    let mut ui = UiDriver::headless(component, Size::new(512., 288.));
    // Also exercise the native text metrics and row cache independently
    // of the headless driver's deterministic measurements.
    let mut previous: Option<Rc<Node>> = None;

    for step in [0, 24, 24, 7, 17, -24, 0, 0, 0, 0, 0, 0, 0, 0, 0] {
        if step != 0 {
            assert!(ui.scroll(
                "records",
                Point {
                    x: 0.,
                    y: step as f32
                }
            ));
        }
        let (real, _) = renderer.prepare_scene(
            ui.component(),
            ui.component().render_shared(),
            Size::new(512., 288.),
            ui.input(),
        );
        if let Some(before) = previous.as_ref()
            && step != 0
        {
            let old = &before.children[0];
            let new = &real.children[0];
            let common = old
                .children
                .iter()
                .filter(|row| {
                    new.children
                        .iter()
                        .any(|other| row.shares_storage_with(other))
                })
                .count();
            assert!(
                common >= 11,
                "only {common} overlapping rows reused at delta {step}"
            );
        }
        previous = Some(real);
        let input = Interaction::default();
        let snap = |r: &mut Renderer| {
            r.snapshot_prepared(ui.scene(), ui.layout().clone(), 512, 288, 1., &input)
        };
        let actual = snap(&mut renderer)?;
        let expected = snap(&mut reference)?;
        assert!(
            actual.rgba == expected.rgba,
            "list at delta {step}, first difference {:?}",
            actual
                .rgba
                .iter()
                .zip(&expected.rgba)
                .position(|(a, b)| a != b)
        );
    }
    let stats = renderer.display_batch_stats();
    assert!(renderer.threaded_passes() > 0);
    assert!(renderer.threaded_quads() > 0);
    assert!(stats.list_rows > 0);
    assert!(stats.placed_labels > 0);
    assert!(renderer.retained_text_vertices().0 > 0);
    renderer.trim_render_caches();
    assert_eq!(renderer.retained_text_vertices(), (0, 0));
    renderer.set_render_thread(false)?;
    assert_eq!(renderer.threaded_passes(), 0);
    Ok(())
}

fn frame_target(renderer: &Renderer) -> wgpu::Texture {
    renderer.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("retained node benchmark"),
        size: wgpu::Extent3d {
            width: 512,
            height: 288,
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
    })
}

fn compare_window_packet(
    renderer: &mut Renderer,
    reference: &mut Renderer,
    scene: &Node,
    target: &wgpu::Texture,
) -> TestResult<WindowDamage> {
    let input = Interaction::default();
    let layout = Rc::new(renderer.layout_with_input(scene, Size::new(512., 288.), &input));
    let expected =
        reference.snapshot_prepared(scene, layout.as_ref().clone(), 512, 288, 1., &input)?;
    let (submitted, done) = std::sync::mpsc::sync_channel(1);
    renderer.arm_window_handoff();
    let work = renderer.draw_window_prepared(
        scene,
        &layout,
        target,
        1.,
        &input,
        &StackTransitions::default(),
    )?;
    renderer.dispatch_window(move |_, _| {
        let _ = submitted.send(std::thread::current().id());
    });
    assert_ne!(
        done.recv_timeout(Duration::from_secs(10))?,
        std::thread::current().id()
    );
    let actual = gpu_readback::read_texture(renderer, target)?;
    assert!(
        actual == expected.rgba,
        "{work:?} first differing byte {:?}",
        actual.iter().zip(&expected.rgba).position(|(a, b)| a != b)
    );
    Ok(work)
}

#[test]
fn detached_intermediate_passes_match_inline_across_resource_changes() -> TestResult {
    let gpu = device()?;
    let mut renderer = Renderer::with_device(gpu.clone())?;
    let mut reference = Renderer::with_device(gpu)?;
    renderer.set_render_thread(true)?;
    reference.set_render_thread(false)?;
    renderer.set_direct_rounded_fills_enabled(false);
    reference.set_direct_rounded_fills_enabled(false);
    let target = frame_target(&renderer);
    let mut scene = Node::new(ItemKind::Window, None);
    scene
        .properties
        .insert("background", Color(0x223344ff).into());
    for n in 0..80 {
        let mut rect = Node::new(ItemKind::Rectangle, None);
        place(
            &mut rect,
            5.125 + (n % 10) as f32 * 42.,
            8.25 + (n / 10) as f32 * 31.,
            36.,
            24.,
        );
        rect.properties
            .insert("background", Color(0x2288ccff).into());
        rect.properties.insert("opacity", 0.6f64.into());
        rect.properties.insert("border-radius", Length(5.).into());
        scene.children.push(rect);
    }
    for n in 0..5 {
        scene.children[n]
            .properties
            .insert("background", Color(0x33dd88ff).into());
        if n == 3 {
            renderer.trim_render_caches();
            reference.trim_render_caches();
        }
        compare_window_packet(&mut renderer, &mut reference, &scene, &target)?;
    }
    assert!(renderer.threaded_passes() > 0);
    let mut label = Node::new(ItemKind::Text, None);
    place(&mut label, 20., 12., 200., 34.);
    label
        .properties
        .insert("text", "First layer".to_owned().into());
    scene.children[0].children.push(label);
    for caption in ["Next", "回放", "New masks"] {
        scene.children[0].children[0]
            .properties
            .insert("text", caption.to_owned().into());
        compare_window_packet(&mut renderer, &mut reference, &scene, &target)?;
    }
    Ok(())
}

#[test]
fn window_shader_and_atlas_inputs_are_owned_until_submission() -> TestResult {
    let gpu = device()?;
    let mut renderer = Renderer::with_device(gpu.clone())?;
    let mut reference = Renderer::with_device(gpu)?;
    renderer.set_render_thread(true)?;
    reference.set_render_thread(false)?;
    let target = frame_target(&renderer);
    let mut scene = Node::new(ItemKind::Window, None);
    scene
        .properties
        .insert("background", Color(0x112233ff).into());
    let mut shader = Node::new(ItemKind::CustomRender, None);
    place(&mut shader, 10., 20., 120., 96.);
    shader.properties.insert("fragment-shader","fn shade(uv: vec2<f32>, frame: vec4<f32>) -> vec4<f32> { return vec4(uv.x, uv.y, frame.w * 0.25, 1.0); }".to_owned().into());
    scene.children.push(shader);
    let mut text = Node::new(ItemKind::Text, None);
    place(&mut text, 20., 32., 260., 32.);
    scene.children.push(text);
    for (index, label) in ["worker glyphs", "不同字符", "worker glyphs"]
        .iter()
        .enumerate()
    {
        scene.children[0]
            .properties
            .insert("revision", (index as i64).into());
        scene.children[1]
            .properties
            .insert("text", (*label).to_owned().into());
        compare_window_packet(&mut renderer, &mut reference, &scene, &target)?;
    }
    assert!(renderer.threaded_quads() > 0);
    Ok(())
}

#[test]
fn detached_damage_and_unchanged_frames_transfer_in_order() -> TestResult {
    let gpu = device()?;
    let mut renderer = Renderer::with_device(gpu.clone())?;
    let mut reference = Renderer::with_device(gpu)?;
    renderer.set_render_thread(true)?;
    reference.set_render_thread(false)?;
    renderer.set_window_damage_forced(true);
    let target = frame_target(&renderer);
    let _registration = register_custom_item("bench-badge", Badge)?;
    let handles: Vec<_> = (0..144).map(|_| GeometryHandle::default()).collect();
    let mut scene = tiles(false, &handles);
    compare_window_packet(&mut renderer, &mut reference, &scene, &target)?;
    for step in [1_i64, 2, 3] {
        scene.children[0].properties.insert("revision", step.into());
        let work = compare_window_packet(&mut renderer, &mut reference, &scene, &target)?;
        super::assert_small(work, [512, 288]);
        assert_eq!(
            compare_window_packet(&mut renderer, &mut reference, &scene, &target)?,
            WindowDamage::Unchanged
        );
    }
    Ok(())
}

#[test]
fn window_handoff_allows_next_layout_before_present_returns() -> TestResult {
    use std::sync::mpsc;
    let gpu = device()?;
    let mut renderer = Renderer::with_device(gpu.clone())?;
    let mut reference = Renderer::with_device(gpu)?;
    renderer.set_render_thread(true)?;
    reference.set_render_thread(false)?;
    let target = frame_target(&renderer);
    let size = Size::new(512., 288.);
    let mut component = window_damage_ui::PaintListBench::new();
    let input = Interaction::default();
    let mut prepared = renderer.prepare_scene(&component, component.render_shared(), size, &input);
    for labels in [true, false, true] {
        let (scene, layout) = prepared;
        let expected = reference.snapshot_prepared(&scene, layout.clone(), 512, 288, 1., &input)?;
        let (start, consumer) = mpsc::sync_channel(1);
        let (release, ready) = mpsc::sync_channel(1);
        let (complete, done) = mpsc::sync_channel(1);
        renderer.arm_window_handoff();
        renderer.draw_window_prepared(
            &scene,
            &Rc::new(layout),
            &target,
            1.,
            &input,
            &StackTransitions::default(),
        )?;
        renderer.dispatch_window(move |started, submitted| {
            let _ = start.send((std::thread::current().id(), started, submitted));
            let _ = complete.send(ready.recv_timeout(Duration::from_secs(5)));
        });
        let (worker, started, submitted) = consumer.recv_timeout(Duration::from_secs(5))?;
        assert_ne!(worker, std::thread::current().id());
        assert!(submitted >= started);
        component.set_labels(labels);
        prepared = renderer.prepare_scene(&component, component.render_shared(), size, &input);
        release.send(())?;
        done.recv_timeout(Duration::from_secs(5))??;
        let actual = gpu_readback::read_texture(&renderer, &target)?;
        assert!(actual == expected.rgba, "frame N sampled state from N+1");
    }
    Ok(())
}

fn percentiles(mut samples: Vec<f64>) -> (f64, f64) {
    samples.sort_by(f64::total_cmp);
    let at = |p: usize| samples[(p * samples.len()).div_ceil(100) - 1];
    (at(50), at(95))
}

#[test]
#[ignore = "Manual Metal comparison, see tests/paint_nodes/README.md"]
fn benchmark_nodes() -> TestResult {
    let gpu = device()?;
    let _registration = register_custom_item("bench-badge", Badge)?;
    for name in [
        "auto",
        "clip-auto",
        "list",
        "text",
        "sparse",
        "clip",
        "full",
        "clip-full",
        "unbatched",
    ] {
        let mut renderer = Renderer::with_device(gpu.clone())?;
        let target = frame_target(&renderer);
        let size = Size::new(512., 288.);
        let input = Interaction::default();
        let list = matches!(name, "list" | "text");
        let clips = name.starts_with("clip");
        let handles: Vec<_> = (0..144).map(|_| GeometryHandle::default()).collect();
        let mut scene = tiles(clips, &handles);
        let layout = Rc::new(renderer.layout_with_input(&scene, size, &input));
        let mut component = window_damage_ui::PaintListBench::new();
        component.set_labels(name == "text");
        let mut ui = UiDriver::headless(component, size);
        let mut updates = Vec::new();
        let mut submit = Vec::new();
        let mut total = Vec::new();
        let mut partial = 0;
        renderer.set_window_damage_forced(matches!(name, "sparse" | "clip"));
        renderer.set_rectangle_optimization_enabled(name != "unbatched");
        for step in 0..=145 {
            let start = Instant::now();
            if list {
                if step != 0 {
                    assert!(ui.scroll("records", Point { x: 0., y: 24. }));
                }
                if step > 24 {
                    updates.push(start.elapsed().as_secs_f64() * 1000.);
                }
                // The Qt reference moves contentY without a hovering pointer.
                renderer.draw_with_layout(ui.scene(), ui.layout(), &target, 1., &input)?;
            } else {
                if step != 0 {
                    let mut badge = &mut scene.children[(step - 1) % 144];
                    if clips {
                        for _ in 0..3 {
                            badge = &mut badge.children[0];
                        }
                    }
                    badge
                        .properties
                        .insert("revision", if step <= 144 { 1_i64 } else { 2_i64 }.into());
                }
                if name.ends_with("full") || name == "unbatched" {
                    renderer.draw_with_layout(&scene, &layout, &target, 1., &input)?;
                } else {
                    let work = renderer.draw_window_prepared(
                        &scene,
                        &layout,
                        &target,
                        1.,
                        &input,
                        &StackTransitions::default(),
                    )?;
                    if matches!(
                        work,
                        WindowDamage::Partial { .. } | WindowDamage::PartialRegions(_)
                    ) {
                        partial += 1;
                    }
                }
            }
            let recorded = start.elapsed();
            renderer.device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(Duration::from_secs(10)),
            })?;
            if step > 24 {
                total.push(start.elapsed().as_secs_f64() * 1000.);
                submit.push(recorded.as_secs_f64() * 1000.);
            }
        }
        if list {
            assert!(ui.node("records").children.len() < 100);
        }
        if list {
            println!(
                "update={:?} rows={:?} display={:?} thread_passes={} vertices={:?}",
                percentiles(updates),
                ui.row_layout_stats(),
                renderer.display_batch_stats(),
                renderer.threaded_passes(),
                renderer.retained_text_vertices()
            );
        }
        if matches!(name, "full" | "clip-full") {
            assert_eq!(renderer.paint_node_stats().collected_fills, 144 * 146);
        }
        if let Some(dir) = std::env::var_os("TEST_UNDECLARED_OUTPUTS_DIR") {
            std::fs::write(
                std::path::PathBuf::from(dir).join(format!("{name}.rgba")),
                gpu_readback::read_texture(&renderer, &target)?,
            )?;
        }
        println!(
            "{name} submit={:?} total={:?} partial={partial} {:?}",
            percentiles(submit),
            percentiles(total),
            renderer.paint_node_stats()
        );
    }
    Ok(())
}
