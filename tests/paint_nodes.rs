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
    // Jump out of the old window, cross the three-digit boundary and
    // return to a previously dropped range. Compare both backends each time.
    for delta in [
        0.,
        24.,
        24.,
        -24.,
        7.5,
        16.5,
        48.,
        -24.,
        24. * 94.,
        24.,
        24.,
        24.,
        24.,
        -24.,
        -24. * 90.,
        24.,
    ] {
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
        assert_eq!(&layout, dynamic.layout());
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
        // The fixed Window and ListView retain their declaration slots.
        // Virtual rows are keyed independently of their viewport position.
        for renderer in [&cached, &live] {
            let graph = renderer.render_graph_stats();
            assert_eq!(graph.slots, 4);
            assert!(graph.compared <= 2);
        }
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
        let mut waits = Vec::new();
        let mut partial = 0;
        let mut trace = Vec::with_capacity(146);
        let profile = list && std::env::var_os("XRACK_SCROLL_PHASES").is_some();
        let mut phases = Vec::new();
        let trace_text = name == "text" && std::env::var_os("XRACK_SCROLL_TRACE").is_some();
        renderer.set_window_damage_forced(matches!(name, "sparse" | "clip"));
        renderer.set_rectangle_optimization_enabled(name != "unbatched");
        for step in 0..=145 {
            let start = Instant::now();
            let mut fence = None;
            if list {
                if step != 0 {
                    assert!(ui.scroll("records", Point { x: 0., y: 24. }));
                }
                if step > 24 {
                    updates.push(start.elapsed().as_secs_f64() * 1000.);
                }
                // The Qt reference moves contentY without a hovering pointer.
                let mut draw =
                    || renderer.submit_with_layout(ui.scene(), ui.layout(), &target, 1., &input);
                fence = if profile {
                    let (output, sample) = xrack_renderer_wgpu::measure_encoding(draw);
                    phases.push(sample);
                    output?
                } else {
                    draw()?
                };
                assert!(fence.is_some(), "scroll must submit a completed frame");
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
                submission_index: fence,
                timeout: Some(Duration::from_secs(10)),
            })?;
            let elapsed = start.elapsed();
            if trace_text {
                let u = renderer.stream_uploads();
                let d = renderer.display_batch_stats();
                trace.push((
                    step,
                    recorded.as_nanos(),
                    elapsed.as_nanos(),
                    u.mapped_vertex_bytes + u.copied_vertex_bytes,
                    u.scroll_page_bytes,
                    u.scroll_glyphs,
                    d.reused_mask_lines,
                    d.scroll_mask_passes,
                ));
            }
            if step > 24 {
                waits.push((elapsed - recorded).as_secs_f64() * 1000.);
                total.push(elapsed.as_secs_f64() * 1000.);
                submit.push(recorded.as_secs_f64() * 1000.);
            }
        }
        if profile && let Some(dir) = std::env::var_os("XRACK_SCROLL_PHASES") {
            use std::fmt::Write;
            let mut csv = format!("step,{}\n", xrack_renderer_wgpu::EncodingSample::COLUMNS);
            for (i, sample) in phases.iter().enumerate() {
                writeln!(&mut csv, "{i},{sample}")?;
            }
            std::fs::write(
                std::path::PathBuf::from(dir).join(format!("{name}.csv")),
                csv,
            )?;
        }
        if trace_text && let Some(path) = std::env::var_os("XRACK_SCROLL_TRACE") {
            use std::fmt::Write;
            let mut csv =
                String::from("step,submit_ns,total_ns,stream,page,glyphs,lines,mask_passes\n");
            for (i, submit, total, stream, page, glyphs, lines, passes) in trace {
                writeln!(
                    &mut csv,
                    "{i},{submit},{total},{stream},{page},{glyphs},{lines},{passes}"
                )?;
            }
            std::fs::write(path, csv)?;
        }
        if list {
            assert!(ui.node("records").children.len() < 100);
        }
        if list {
            let update = percentiles(updates);
            let wait = percentiles(waits);
            let uploads = renderer.stream_uploads();
            println!(
                "update={:?} wait={:?} rows={:?} display={:?} thread_passes={} vertices={:?} uploads={:?} palettes={}",
                update,
                wait,
                ui.row_layout_stats(),
                renderer.display_batch_stats(),
                renderer.threaded_passes(),
                renderer.retained_text_vertices(),
                renderer.stream_uploads(),
                renderer.rectangle_palette_uploads()
            );
            println!(
                "scroll={name} update_p50={} update_p95={} wait_p50={} wait_p95={} mapped_bytes={} copied_bytes={} compact_glyphs={} palette_uploads={} page_bytes={} page_glyphs={} cached_lines={}",
                update.0,
                update.1,
                wait.0,
                wait.1,
                uploads.mapped_vertex_bytes,
                uploads.copied_vertex_bytes,
                uploads.compact_glyphs,
                renderer.rectangle_palette_uploads(),
                uploads.scroll_page_bytes,
                uploads.scroll_glyphs,
                renderer.display_batch_stats().reused_mask_lines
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

#[test]
fn stable_palette_and_compact_text_follow_scroll_and_theme_changes() -> TestResult {
    let gpu = device()?;
    let mut ui_component = window_damage_ui::PaintListBench::new();
    ui_component.set_labels(true);
    let mut ui = UiDriver::headless(ui_component, Size::new(512., 288.));
    let mut renderer = Renderer::with_device(gpu.clone())?;
    let mut reference = Renderer::with_device(gpu)?;
    reference.set_display_batching_enabled(false);
    let input = Interaction::default();
    for i in 0..10 {
        if i != 0 {
            assert!(ui.scroll("records", Point { x: 0., y: 24. }));
        }
        let mut scene = ui.scene().clone();
        if i >= 6 {
            scene.children[0].children[3].children[0]
                .properties
                .insert("background", Color(0xaa2211ff).into());
        }
        let draw = |r: &mut Renderer| {
            r.snapshot_prepared(&scene, ui.layout().clone(), 512, 288, 1., &input)
        };
        let pixels = draw(&mut renderer)?;
        let baseline = draw(&mut reference)?;
        assert!(
            pixels.rgba == baseline.rgba,
            "palette or text changed at frame {i}"
        );
        assert_eq!(
            renderer.rectangle_palette_uploads(),
            if i < 6 { 1 } else { 2 }
        );
    }
    if renderer.device.adapter_info().backend == wgpu::Backend::Metal
        && renderer
            .device
            .features()
            .contains(wgpu::Features::MAPPABLE_PRIMARY_BUFFERS)
        && std::env::var_os("XRACK_DIRECT_STREAMS").is_none_or(|s| s != "0")
    {
        let uploads = renderer.stream_uploads();
        assert!(uploads.mapped_vertex_bytes > 0);
        assert!(
            uploads.compact_glyphs >= 64,
            "missing compact glyphs: {uploads:?}"
        );
    }
    Ok(())
}

#[test]
fn offscreen_scroll_retires_in_order_without_aliasing_frames() -> TestResult {
    use xrack_renderer_wgpu::OffscreenQueue;
    let gpu = device()?;
    let mut view = window_damage_ui::PaintListBench::new();
    view.set_labels(true);
    let mut ui = UiDriver::headless(view, Size::new(512., 288.));
    let input = Interaction::default();
    let mut reference = Renderer::with_device(gpu.clone())?;
    reference.set_display_batching_enabled(false);
    let mut renderer = Renderer::with_device(gpu)?;
    renderer.set_render_thread(true)?;
    let mut ring = OffscreenQueue::new(&renderer, [512, 288], 3)?;
    assert_eq!(ring.try_retire(|_, _| ())?, None);
    let mut expected = Vec::new();
    for (tag, dy) in [0., 24., 7.5, -7.5, 48., -24.].into_iter().enumerate() {
        if dy != 0. {
            assert!(ui.scroll("records", Point { x: 0., y: dy }));
        }
        let image =
            reference.snapshot_prepared(ui.scene(), ui.layout().clone(), 512, 288, 1., &input)?;
        expected.push(image.rgba);
        ring.submit_with_layout(&mut renderer, ui.scene(), ui.layout(), 1., &input, tag)?;
        if ring.is_full() {
            for index in tag - 2..=tag {
                let read = |at: usize, frame: &xrack_renderer_wgpu::OffscreenFrame| -> TestResult {
                    assert_eq!(at, index);
                    let pixels = gpu_readback::read_texture(&renderer, frame.texture())?;
                    assert!(pixels == expected[index], "aliased frame {at}");
                    Ok(())
                };
                if let Some(done) = ring.try_retire(read)? {
                    done?;
                } else {
                    ring.retire(Duration::from_secs(10), read)?
                        .ok_or("lost pending frame")??;
                }
            }
        }
    }
    assert!(ring.is_empty());
    Ok(())
}

#[test]
#[ignore = "Measure bounded offscreen throughput separately from synchronous completion"]
fn benchmark_offscreen_scroll() -> TestResult {
    use xrack_renderer_wgpu::OffscreenQueue;
    let gpu = device()?;
    let input = Interaction::default();
    for labels in [false, true] {
        let mut expected = None;
        for depth in 1..=3 {
            let mut renderer = Renderer::with_device(gpu.clone())?;
            let mut ring = OffscreenQueue::new(&renderer, [512, 288], depth)?;
            let mut component = window_damage_ui::PaintListBench::new();
            component.set_labels(labels);
            let mut ui = UiDriver::headless(component, Size::new(512., 288.));
            for step in 0..25 {
                if step > 0 {
                    assert!(ui.scroll("records", Point { x: 0., y: 24. }));
                }
                ring.submit_with_layout(
                    &mut renderer,
                    ui.scene(),
                    ui.layout(),
                    1.,
                    &input,
                    (step, Instant::now()),
                )?;
                ring.retire(Duration::from_secs(10), |_, _| ())?
                    .ok_or("missing warmup")?;
            }
            let mut retired = 0;
            let pipeline_start = xrack_renderer_wgpu::PipelineActivity::current();
            let mut waits = Duration::ZERO;
            let mut final_texture = None;
            let mut latencies = Vec::new();
            let start = Instant::now();
            for step in 1..=121 {
                let before = Instant::now();
                assert!(ui.scroll("records", Point { x: 0., y: 24. }));
                ring.submit_with_layout(
                    &mut renderer,
                    ui.scene(),
                    ui.layout(),
                    1.,
                    &input,
                    (step, before),
                )?;
                while ring.is_full() || (step == 121 && !ring.is_empty()) {
                    let waiting = Instant::now();
                    ring.retire(Duration::from_secs(10), |(tag, stamp), frame| {
                        retired += 1;
                        assert_eq!(tag, retired);
                        latencies.push(stamp.elapsed().as_secs_f64() * 1000.);
                        if tag == 121 {
                            final_texture = Some(frame.texture().clone());
                        }
                    })?
                    .ok_or("missing measured frame")?;
                    waits += waiting.elapsed();
                }
            }
            let elapsed = start.elapsed();
            assert_eq!(retired, 121);
            let counts = xrack_renderer_wgpu::PipelineActivity::current().since(pipeline_start);
            println!(
                "bindings labels={labels} depth={depth} reused={} built={}",
                counts.ui_group_hits, counts.ui_group_builds
            );
            let pixels =
                gpu_readback::read_texture(&renderer, &final_texture.ok_or("missing output")?)?;
            if let Some(prior) = &expected {
                assert!(prior == &pixels, "depth {depth} changed pixels");
            } else {
                expected = Some(pixels);
            }
            println!(
                "labels={labels} depth={depth} elapsed_ms_per_frame={:.6} wait_ms_per_frame={:.6} retirement_ms={:?}",
                elapsed.as_secs_f64() * 1000. / 121.,
                waits.as_secs_f64() * 1000. / 121.,
                percentiles(latencies)
            );
        }
    }
    Ok(())
}

fn moving_group(angle: f64, zoom: f64, shift: f32, columns: usize) -> Node {
    let mut scene = Node::new(ItemKind::Window, None);
    scene
        .properties
        .insert("background", Color(0x102030ff).into());
    let mut group = Node::new(ItemKind::Rectangle, None);
    place(&mut group, 132. + shift, 68., 224., 144.);
    group.properties.insert("transform-rotation", angle.into());
    group.properties.insert("transform-scale", zoom.into());
    group
        .properties
        .insert("background", Color(0x183645ff).into());
    for i in 0..columns {
        let mut tile = Node::new(ItemKind::Rectangle, None);
        place(
            &mut tile,
            12. + (i % 10) as f32 * 20.,
            10. + (i / 10) as f32 * 20.,
            14.,
            14.,
        );
        tile.properties.insert(
            "background",
            Color(if i % 2 == 0 { 0x18c0aaff } else { 0xdc465599 }).into(),
        );
        group.children.push(tile);
    }
    scene.children.push(group);
    scene
}

#[test]
fn subtree_geometry_updates_one_matrix_and_keeps_fresh_materials() -> TestResult {
    let gpu = device()?;
    for worker in [false, true] {
        let mut renderer = Renderer::with_device(gpu.clone())?;
        renderer.set_render_thread(worker)?;
        let mut reference = Renderer::with_device(gpu.clone())?;
        reference.set_subtree_geometry_enabled(false);
        let input = Interaction::default();
        for (i, (angle, zoom, shift)) in [
            (90., 1., 0.),
            (90., 1., 0.),
            (90., 1., 7.),
            (180., 1., 7.),
            (270., 0.5, 4.),
            (90., 1., 0.),
            (90., 1., 2.),
            (90., 1., 8.),
        ]
        .into_iter()
        .enumerate()
        {
            let mut scene = moving_group(angle, zoom, shift, 40);
            if i >= 5 {
                scene.children[0].children[2]
                    .properties
                    .insert("background", Color(0xe0ac34ff).into());
            }
            if i >= 6 {
                scene.children[0].children[3]
                    .properties
                    .insert("width", Length(10.).into());
            }
            let before = renderer.subtree_geometry_stats();
            let actual = renderer.snapshot(&scene, 512, 288, 1., &input)?;
            let expected = reference.snapshot(&scene, 512, 288, 1., &input)?;
            let stats = renderer.subtree_geometry_stats();

            assert!(
                actual.rgba == expected.rgba,
                "worker {worker} step {i} pixel {:?}",
                actual
                    .rgba
                    .iter()
                    .zip(&expected.rgba)
                    .position(|(a, b)| a != b)
            );
            if i >= 2 {
                assert_eq!(stats.geometry_bytes, before.geometry_bytes);
                assert_eq!(stats.transform_bytes - before.transform_bytes, 32);
                assert!(stats.reused_draws - before.reused_draws >= 39);
                if i < 6 {
                    assert_eq!(stats.position_bytes, before.position_bytes);
                    assert_eq!(stats.streamed_draws, before.streamed_draws);
                }
                assert!(stats.joined_draws > before.joined_draws);
                if i < 5 {
                    assert_eq!(
                        stats.replayed_roots - before.replayed_roots,
                        1,
                        "worker {worker} step {i} {stats:?}"
                    );
                    assert_eq!(stats.replayed_fills - before.replayed_fills, 41);
                    assert_eq!(stats.compact_fills - before.compact_fills, 41);
                } else {
                    assert_eq!(stats.replayed_roots, before.replayed_roots);
                }
            }
        }
        renderer.trim_render_caches();
        assert_eq!(renderer.subtree_geometry_stats().resident_bytes, 0);
    }
    Ok(())
}

#[test]
fn subtree_geometry_clipped_panel_matches_aot_and_interpreter() -> TestResult {
    let compiled =
        xrack_compiler::compile(include_str!("window_damage.xr"), "tests/window_damage.xr")?;
    let dynamic = xrack_interpreter::load_mlir(&compiled.mlir)?.create("MovingPanelProbe")?;
    let mut generated = window_damage_ui::MovingPanelProbe::new();
    let gpu = device()?;
    let mut renderer = Renderer::with_device(gpu.clone())?;
    let mut reference = Renderer::with_device(gpu.clone())?;
    let mut live = Renderer::with_device(gpu)?;
    renderer.set_render_thread(true)?;
    live.set_render_thread(false)?;
    reference.set_subtree_geometry_enabled(false);
    let input = Interaction::default();
    for (index, (angle, zoom, shift)) in [
        (12., 1., 0.),
        (12., 1., 0.),
        (24., 1., 4.),
        (45., 1.25, 8.),
        (27., 0.75, 6.),
        (0., 1., 0.),
        (15., 1., 2.),
        (15., 1., 5.),
    ]
    .into_iter()
    .enumerate()
    {
        let changed = index >= 3;
        generated.set_angle(angle);
        generated.set_zoom(zoom);
        generated.set_shift(Length(shift));
        generated.set_changed(changed);
        dynamic.set("angle", angle.into())?;
        dynamic.set("zoom", zoom.into())?;
        dynamic.set("shift", Length(shift).into())?;
        dynamic.set("changed", changed.into())?;
        let scene = generated.render_shared();
        let before = renderer.subtree_geometry_stats();
        let expected = reference.snapshot(&scene, 512, 288, 1., &input)?;
        let actual = renderer.snapshot(&scene, 512, 288, 1., &input)?;
        let other = live.snapshot(&dynamic.render_shared(), 512, 288, 1., &input)?;
        let after = renderer.subtree_geometry_stats();
        if index == 2 {
            assert!(after.position_draws > before.position_draws);
            assert_eq!(after.geometry_bytes, before.geometry_bytes);
        }
        assert!(actual.rgba == expected.rgba, "AOT at {index}");
        assert!(other.rgba == expected.rgba, "interpreter at {index}");
    }
    assert!(renderer.subtree_geometry_stats().reused_draws > 0);
    assert!(live.subtree_geometry_stats().reused_draws > 0);
    Ok(())
}

#[test]
fn subtree_geometry_nested_roots_keep_order_through_window_handoff() -> TestResult {
    let gpu = device()?;
    let mut renderer = Renderer::with_device(gpu.clone())?;
    let mut reference = Renderer::with_device(gpu)?;
    renderer.set_render_thread(true)?;
    reference.set_render_thread(false)?;
    reference.set_subtree_geometry_enabled(false);
    let target = frame_target(&renderer);
    for (i, angle) in [90., 90., 270., 180., 90., 90.].into_iter().enumerate() {
        let mut scene = moving_group(angle, 1., 0., 10);
        let mut nested = moving_group(180., 1., 0., 8).children[0].clone();
        place(&mut nested, 10., 26., 184., 86.);
        if i == 3 {
            nested.children.reverse();
        }
        if i == 4 {
            nested.children.pop();
        }
        scene.children[0].children.insert(3, nested);
        let mut over = Node::new("Rectangle", None);
        place(&mut over, 128., 102., 206., 44.);
        over.properties
            .insert("background", Color(0x2541ee55).into());
        scene.children.push(over);
        let old = renderer.subtree_geometry_stats();
        compare_window_packet(&mut renderer, &mut reference, &scene, &target)?;
        if i == 2 {
            let new = renderer.subtree_geometry_stats();
            assert_eq!(new.transform_bytes - old.transform_bytes, 64);
            assert_eq!(new.geometry_bytes, old.geometry_bytes);
        }
    }
    Ok(())
}

#[test]
#[ignore = "Manual Metal comparison with Qt Quick subtree"]
fn benchmark_subtree() -> TestResult {
    let gpu = device()?;
    let input = Interaction::default();
    let mut baseline = None;
    let first = std::env::var_os("XRACK_RETAINED_FIRST").is_some_and(|v| v == "1");
    for enabled in [first, !first] {
        let mut renderer = Renderer::with_device(gpu.clone())?;
        renderer.set_subtree_geometry_enabled(enabled);
        let target = frame_target(&renderer);
        let mut scene = moving_group(90., 1., 0., 40);
        let mut times = Vec::new();
        let mut submissions = Vec::new();
        let mut old = renderer.subtree_geometry_stats();
        let mut preparation = Vec::new();
        let mut encoding = Vec::new();
        let mut waiting = Vec::new();
        let mut bytes = 0;
        for step in 0..=145 {
            let start = Instant::now();
            let group = &mut scene.children[0];
            group
                .properties
                .insert("x", Length(132. + (step % 24) as f64).into());
            group
                .properties
                .insert("transform-rotation", (90. * (1 + step % 3) as f64).into());
            group.properties.insert(
                "transform-scale",
                (if step % 2 == 1 { 0.5_f64 } else { 1. }).into(),
            );
            let layout = renderer.layout_with_input(&scene, Size::new(512., 288.), &input);
            let prepared = start.elapsed();
            let fence = renderer.submit_with_layout(&scene, &layout, &target, 1., &input)?;
            let submitted = start.elapsed();
            let submit = submitted.as_secs_f64() * 1000.;
            renderer.device.poll(wgpu::PollType::Wait {
                submission_index: fence,
                timeout: Some(Duration::from_secs(10)),
            })?;
            let elapsed = start.elapsed();
            if step == 24 {
                old = renderer.subtree_geometry_stats();
                let uploads = renderer.stream_uploads();
                bytes = uploads.mapped_vertex_bytes + uploads.copied_vertex_bytes;
            } else if step > 24 {
                times.push(elapsed.as_secs_f64() * 1000.);
                submissions.push(submit);
                preparation.push(prepared.as_secs_f64() * 1000.);
                encoding.push((submitted - prepared).as_secs_f64() * 1000.);
                waiting.push((elapsed - submitted).as_secs_f64() * 1000.);
            }
        }
        println!(
            "stages={enabled} prepare={:?} record_submit={:?} wait={:?}",
            percentiles(preparation),
            percentiles(encoding),
            percentiles(waiting)
        );
        let pixels = gpu_readback::read_texture(&renderer, &target)?;
        if let Some(previous) = &baseline {
            assert!(previous == &pixels, "cached frame changed");
        } else {
            baseline = Some(pixels.clone());
        }
        if let Some(folder) = std::env::var_os("TEST_UNDECLARED_OUTPUTS_DIR") {
            std::fs::write(
                std::path::PathBuf::from(folder).join(format!("subtree-{enabled}.rgba")),
                pixels,
            )?;
        }
        let uploads = renderer.stream_uploads();
        let stats = renderer.subtree_geometry_stats();
        println!(
            "subtree={enabled} submit={:?} total={:?} stream={} mesh={} matrices={} reused={} streamed={} replayed={} compact_fills={}",
            percentiles(submissions),
            percentiles(times),
            uploads.mapped_vertex_bytes + uploads.copied_vertex_bytes - bytes,
            stats.geometry_bytes - old.geometry_bytes,
            stats.transform_bytes - old.transform_bytes,
            stats.reused_draws - old.reused_draws,
            stats.streamed_draws - old.streamed_draws,
            stats.replayed_roots - old.replayed_roots,
            stats.compact_fills - old.compact_fills
        );
    }
    Ok(())
}

#[test]
#[ignore = "Measure flat batches with and without subtree retention"]
fn benchmark_flat_geometry() -> TestResult {
    let gpu = device()?;
    let mut expected = None;
    let input = Interaction::default();
    let first = std::env::var_os("XRACK_RETAINED_FIRST").is_some_and(|v| v == "1");
    for new in [first, !first] {
        let mut renderer = Renderer::with_device(gpu.clone())?;
        renderer.set_subtree_geometry_enabled(new);
        renderer.set_cached_layer_compositing_enabled(false);
        let target = frame_target(&renderer);
        let mut scene = Node::new(ItemKind::Window, None);
        for i in 0..96 {
            let mut r = Node::new(ItemKind::Rectangle, None);
            place(&mut r, 0., 10. + (i / 16) as f32 * 21., 18., 18.);
            r.properties.insert("background", Color(0xff355fff).into());
            scene.children.push(r);
        }
        let mut submit = Vec::new();
        let mut total = Vec::new();
        for i in 0..146 {
            for (j, node) in scene.children.iter_mut().enumerate() {
                node.properties
                    .insert("x", Length(((i % 48) + (j % 16) * 22) as f64).into());
            }
            let layout = renderer.layout_with_input(&scene, Size::new(512., 288.), &input);
            let start = Instant::now();
            let fence = renderer.submit_with_layout(&scene, &layout, &target, 1., &input)?;
            let recorded = start.elapsed();
            renderer.device.poll(wgpu::PollType::Wait {
                submission_index: fence,
                timeout: Some(Duration::from_secs(10)),
            })?;
            if i > 24 {
                submit.push(recorded.as_secs_f64() * 1000.);
                total.push(start.elapsed().as_secs_f64() * 1000.);
            }
        }
        let pixels = gpu_readback::read_texture(&renderer, &target)?;
        if let Some(prior) = &expected {
            assert!(prior == &pixels);
        } else {
            expected = Some(pixels);
        }
        let stats = renderer.subtree_geometry_stats();
        println!(
            "flat={new} submit={:?} total={:?} root={stats:?}",
            percentiles(submit),
            percentiles(total)
        );
        if new {
            assert!(stats.reused_draws >= 121);
        } else {
            assert_eq!(stats.reused_draws, 0);
        }
    }
    Ok(())
}

#[test]
fn subtree_replay_preserves_translucent_order_and_rebuilds_after_edits() -> TestResult {
    let compiled =
        xrack_compiler::compile(include_str!("window_damage.xr"), "tests/window_damage.xr")?;
    let live = xrack_interpreter::load_mlir(&compiled.mlir)?.create("RetainedFillsProbe")?;
    let mut aot = window_damage_ui::RetainedFillsProbe::new();
    let gpu = device()?;
    let mut reference = Renderer::with_device(gpu.clone())?;
    reference.set_subtree_geometry_enabled(false);
    let mut native = Renderer::with_device(gpu.clone())?;
    let mut dynamic = Renderer::with_device(gpu)?;
    native.set_render_thread(true)?;
    dynamic.set_render_thread(false)?;
    let input = Interaction::default();
    for step in 0..11 {
        let angle = if step == 8 {
            37.
        } else if step % 2 == 0 {
            90.
        } else {
            270.
        };
        let shift = Length(step as f64);
        aot.set_angle(angle);
        aot.set_shift(shift);
        aot.set_changed(step >= 3);
        live.set("angle", angle.into())?;
        live.set("shift", shift.into())?;
        live.set("changed", (step >= 3).into())?;
        let scene = aot.render_shared();
        let expected = reference.snapshot(&scene, 512, 288, 1., &input)?;
        for (renderer, tree) in [(&mut native, scene), (&mut dynamic, live.render_shared())] {
            let old = renderer.subtree_geometry_stats();
            let actual = renderer.snapshot(&tree, 512, 288, 1., &input)?;
            let stats = renderer.subtree_geometry_stats();
            assert!(actual.rgba == expected.rgba, "different pixels at {step}");
            if matches!(step, 1 | 2 | 7 | 9 | 10) {
                assert_eq!(
                    stats.replayed_fills - old.replayed_fills,
                    4,
                    "step {step} {stats:?}"
                );
            } else if matches!(step, 3 | 8) {
                assert_eq!(stats.replayed_roots, old.replayed_roots);
            }
        }
    }
    Ok(())
}

#[test]
fn subtree_replay_checks_layout_clip_epoch_and_cache_release() -> TestResult {
    let gpu = device()?;
    let mut cached = Renderer::with_device(gpu.clone())?;
    let mut reference = Renderer::with_device(gpu)?;
    reference.set_subtree_geometry_enabled(false);
    let input = Interaction::default();
    for step in 0..10 {
        let mut scene = moving_group(90., 1., step as f32, 8);
        if step == 2 {
            scene.children[0].properties.insert("clip", true.into());
        }
        if step == 4 {
            cached.set_scene_observation(10, false);
        }
        if step == 6 {
            cached.trim_render_caches();
        }
        if step == 8 {
            scene.children[0].children.reverse();
        }
        if step == 9 {
            scene.children[0].children.pop();
        }
        let old = cached.subtree_geometry_stats();
        let actual = cached.snapshot(&scene, 512, 288, 1., &input)?;
        let expected = reference.snapshot(&scene, 512, 288, 1., &input)?;
        assert!(actual.rgba == expected.rgba, "different pixels at {step}");
        let stats = cached.subtree_geometry_stats();
        assert_eq!(
            stats.replayed_roots - old.replayed_roots,
            u64::from(matches!(step, 1 | 3 | 5 | 7)),
            "step {step}"
        );
    }
    Ok(())
}

#[test]
fn subtree_replay_respects_screen_scale_and_fractional_motion() -> TestResult {
    let gpu = device()?;
    let mut cached = Renderer::with_device(gpu.clone())?;
    let mut reference = Renderer::with_device(gpu)?;
    reference.set_subtree_geometry_enabled(false);
    let input = Interaction::default();
    for (i, (dpi, angle, shift)) in [
        (1, 90., 0.),
        (1, 180., 1.),
        (2, 90., 1.),
        (2, 270., 2.),
        (2, 180., 3.),
        (1, 90., 0.),
        (1, 270., 1.),
        (1, 90., 1.25),
        (1, 0., 4.),
        (1, 90., 5.),
    ]
    .into_iter()
    .enumerate()
    {
        let scene = moving_group(angle, 1., shift, 12);
        let old = cached.subtree_geometry_stats();
        let actual = cached.snapshot(&scene, 512 * dpi, 288 * dpi, dpi as f32, &input)?;
        let expected = reference.snapshot(&scene, 512 * dpi, 288 * dpi, dpi as f32, &input)?;
        assert!(actual.rgba == expected.rgba, "pixels at step {i}");
        let stats = cached.subtree_geometry_stats();
        if i != 8 {
            assert_eq!(
                stats.replayed_roots - old.replayed_roots,
                u64::from(matches!(i, 1 | 3 | 4 | 6 | 9)),
                "step {i}, {stats:?}"
            );
        }
    }
    Ok(())
}

fn mixed_icon(inverted: bool) -> TestResult<xrack_runtime::Image> {
    let mut rgba = Vec::with_capacity(16 * 16 * 4);
    for y in 0..16 {
        for x in 0..16 {
            let accent = (x < 8) ^ (y < 8) ^ inverted;
            rgba.extend_from_slice(if accent {
                &[24, 192, 170, 255]
            } else {
                &[235, 117, 74, 255]
            });
        }
    }
    Ok(xrack_runtime::Image::Loaded(
        xrack_runtime::LoadedImage::from_rgba8([16, 16], rgba).ok_or("bad test icon")?,
    ))
}

fn mixed_group() -> TestResult<Node> {
    let mut scene = Node::new(ItemKind::Window, None);
    scene
        .properties
        .insert("background", Color(0x102030ff).into());
    let mut group = Node::new(ItemKind::Rectangle, None);
    place(&mut group, 12., 16., 464., 256.);
    group
        .properties
        .insert("background", Color(0x183645ff).into());
    let icon = mixed_icon(false)?;
    for i in 0..24 {
        let x = 8. + (i % 3) as f32 * 152.;
        let y = 6. + (i / 3) as f32 * 31.;
        let mut image = Node::new(ItemKind::Image, None);
        place(&mut image, x, y + 4., 16., 16.);
        image
            .properties
            .insert("source", xrack_runtime::Value::Image(icon.clone()));
        let mut label = Node::new(ItemKind::Text, None);
        place(&mut label, x + 24., y, 118., 24.);
        label.properties.insert("font-size", Length(14.).into());
        label
            .properties
            .insert("font-family", "Arial".to_owned().into());
        label.properties.insert("color", Color(0xffffffff).into());
        label
            .properties
            .insert("text", format!("Sensor {i:02}").into());
        group.children.extend([image, label]);
    }
    scene.children.push(group);
    Ok(scene)
}

#[test]
#[ignore = "Metal image and text comparison"]
fn benchmark_mixed_tree() -> TestResult {
    let gpu = device()?;
    let input = Interaction::default();
    for scenario in [
        "mixed",
        "mixed-edit",
        "mixed-glyph",
        "mixed-many",
        "mixed-ltr",
        "mixed-bidi",
    ] {
        let mut renderer = Renderer::with_device(gpu.clone())?;
        let target = frame_target(&renderer);
        let mut scene = mixed_group()?;
        let mut submissions = Vec::new();
        let mut times = Vec::new();
        let mut bytes = 0;
        let mut old = renderer.display_batch_stats();
        let mut baseline = renderer.subtree_geometry_stats();
        let mut samples = Vec::with_capacity(121);
        let mut previous = renderer.subtree_geometry_stats();
        let mut mask_passes = 0;
        for step in 0..=145 {
            let start = Instant::now();
            let group = &mut scene.children[0];
            group
                .properties
                .insert("x", Length(12. + (step % 24) as f64).into());
            if scenario == "mixed-glyph" && step != 0 {
                group.children[1]
                    .properties
                    .insert("text", format!("Sensor 0{}", step % 2).into());
            } else if scenario == "mixed-edit" && step != 0 {
                let index = (step - 1) % 24;
                group.children[index * 2 + 1]
                    .properties
                    .insert("text", format!("Sensor {:02}", step % 100).into());
            }
            if scenario == "mixed-many" {
                edit_many(group, step);
            } else if matches!(scenario, "mixed-ltr" | "mixed-bidi") {
                edit_translated(group, step, scenario == "mixed-bidi");
            }
            let updated = start.elapsed();
            let layout = renderer.layout_with_input(&scene, Size::new(512., 288.), &input);
            let laid_out = start.elapsed();
            let fence = renderer.submit_with_layout(&scene, &layout, &target, 1., &input)?;
            let submit = start.elapsed().as_secs_f64() * 1000.;
            renderer.device.poll(wgpu::PollType::Wait {
                submission_index: fence,
                timeout: Some(Duration::from_secs(10)),
            })?;
            if step == 24 {
                old = renderer.display_batch_stats();
                previous = renderer.subtree_geometry_stats();
                baseline = previous;
                mask_passes = old.mixed_mask_passes;
                let uploads = renderer.stream_uploads();
                bytes = uploads.mapped_vertex_bytes + uploads.copied_vertex_bytes;
            } else if step > 24 {
                times.push(start.elapsed().as_secs_f64() * 1000.);
                submissions.push(submit);
                let now = renderer.subtree_geometry_stats();
                let passes = renderer.display_batch_stats().mixed_mask_passes;
                samples.push((
                    step,
                    submit,
                    times[times.len() - 1],
                    now.geometry_bytes - previous.geometry_bytes,
                    now.glyph_writes - previous.glyph_writes,
                    now.glyph_patch_bytes - previous.glyph_patch_bytes,
                    now.streamed_glyphs - previous.streamed_glyphs,
                    updated.as_secs_f64() * 1000.,
                    (laid_out - updated).as_secs_f64() * 1000.,
                    passes - mask_passes,
                ));
                mask_passes = passes;
                previous = now;
            }
        }

        let pixels = gpu_readback::read_texture(&renderer, &target)?;
        if let Some(folder) = std::env::var_os("TEST_UNDECLARED_OUTPUTS_DIR") {
            let root = std::path::PathBuf::from(folder);
            std::fs::write(root.join(format!("{scenario}.rgba")), pixels)?;
            let mut trace = String::from(
                "frame,submit_ms,total_ms,mesh_bytes,writes,patch_bytes,direct,update_ms,layout_ms,mask_passes\n",
            );
            for (step, submit, total, mesh, writes, patch, direct, update, layout, passes) in
                samples
            {
                use std::fmt::Write;
                writeln!(
                    &mut trace,
                    "{step},{submit},{total},{mesh},{writes},{patch},{direct},{update},{layout},{passes}"
                )?;
            }
            std::fs::write(root.join(format!("{scenario}.csv")), trace)?;
        }
        let u = renderer.stream_uploads();
        let d = renderer.display_batch_stats();
        println!(
            "{scenario} submit={:?} total={:?} bytes={} images={} labels={} dirty={} mesh_bytes={} edited={} patched={} writes={} patch_bytes={} direct={} mask_passes={}",
            percentiles(submissions),
            percentiles(times),
            u.mapped_vertex_bytes + u.copied_vertex_bytes - bytes,
            d.mixed_images - old.mixed_images,
            d.mixed_labels - old.mixed_labels,
            d.mixed_dirty_items - old.mixed_dirty_items,
            previous.geometry_bytes - baseline.geometry_bytes,
            d.mixed_label_edits - old.mixed_label_edits,
            previous.patched_glyphs - baseline.patched_glyphs,
            previous.glyph_writes - baseline.glyph_writes,
            previous.glyph_patch_bytes - baseline.glyph_patch_bytes,
            previous.streamed_glyphs - baseline.streamed_glyphs,
            d.mixed_mask_passes - old.mixed_mask_passes
        );
    }
    Ok(())
}

#[test]
fn mixed_panel_changes_retain_the_other_material_on_both_backends() -> TestResult {
    let compiled =
        xrack_compiler::compile(include_str!("window_damage.xr"), "tests/window_damage.xr")?;
    let live = xrack_interpreter::load_mlir(&compiled.mlir)?.create("MixedPanelProbe")?;
    let mut aot = window_damage_ui::MixedPanelProbe::new();
    let original = mixed_icon(false)?;
    let next = mixed_icon(true)?;
    aot.set_fixed_icon(original.clone());
    live.set("fixed-icon", xrack_runtime::Value::Image(original.clone()))?;
    let gpu = device()?;
    let mut reference = Renderer::with_device(gpu.clone())?;
    reference.set_subtree_geometry_enabled(false);
    let mut native = Renderer::with_device(gpu.clone())?;
    let mut dynamic = Renderer::with_device(gpu)?;
    native.set_render_thread(true)?;
    dynamic.set_render_thread(false)?;
    let input = Interaction::default();
    for step in 0..18 {
        let shift = Length(step as f64);
        let picture = if step < 10 {
            original.clone()
        } else {
            next.clone()
        };
        let caption = if step < 5 {
            "Sensor 01"
        } else if step < 12 {
            "Sensor 02"
        } else {
            "Sensor 10"
        };
        aot.set_caption(caption.to_owned());
        aot.set_picture(picture.clone());
        aot.set_shift(shift);
        live.set("shift", shift.into())?;
        live.set("caption", caption.to_owned().into())?;
        live.set("picture", xrack_runtime::Value::Image(picture))?;
        let scene = aot.render_shared();
        let expected = reference.snapshot(&scene, 512, 288, 1., &input)?;
        for (renderer, tree) in [(&mut native, scene), (&mut dynamic, live.render_shared())] {
            if step == 14 {
                renderer.trim_render_caches();
            }
            let old = renderer.display_batch_stats();
            let result = renderer.snapshot(&tree, 512, 288, 1., &input)?;
            let stats = renderer.display_batch_stats();
            assert!(result.rgba == expected.rgba, "mixed panel pixels at {step}");
            if matches!(step, 4 | 9 | 13 | 17) {
                assert_eq!(
                    stats.mixed_replays - old.mixed_replays,
                    1,
                    "step {step} {stats:?}"
                );
            }
            if matches!(step, 5 | 10) {
                assert_eq!(stats.mixed_dirty_items - old.mixed_dirty_items, 1);
                assert_eq!(stats.mixed_images - old.mixed_images, u64::from(step == 5));
                assert_eq!(stats.mixed_labels - old.mixed_labels, 1);
                assert_eq!(
                    stats.mixed_label_edits - old.mixed_label_edits,
                    u64::from(step == 5)
                );
            }
            if step == 14 {
                assert_eq!(stats.mixed_replays, old.mixed_replays);
            }
        }
    }
    Ok(())
}

#[test]
fn mixed_panel_compact_masks_and_resource_changes_match_uncached_pixels() -> TestResult {
    let gpu = device()?;
    for worker in [false, true] {
        let mut renderer = Renderer::with_device(gpu.clone())?;
        renderer.set_render_thread(worker)?;
        let mut reference = Renderer::with_device(gpu.clone())?;
        reference.set_subtree_geometry_enabled(false);
        reference.set_render_thread(false)?;
        let input = Interaction::default();
        let mut scene = mixed_group()?;
        for step in 0..23 {
            let group = &mut scene.children[0];
            let x = if step == 7 { 17.25 } else { 12. + step as f64 };
            group.set_property("x", Length(x).into());
            if step == 5 {
                group.children[3].set_property("text", "Changed".to_owned().into());
            }
            if step == 8 {
                group.children[6]
                    .set_property("source", xrack_runtime::Value::Image(mixed_icon(true)?));
            }
            if step == 10 {
                group.children[9].set_property("color", Color(0xfbed68ff).into());
            }
            if step == 11 {
                group.children[9].set_property("color", Color(0xffffffff).into());
            }
            if step == 13 {
                group.children[0].set_property("x", Length(34.).into());
            }
            if step == 14 {
                group.children[0].set_property("x", Length(8.).into());
            }
            if step == 16 {
                group.children[5].set_property("visible", false.into());
            }
            if step == 17 {
                group.children[5].set_property("visible", true.into());
            }
            if step == 18 {
                group.children.swap(0, 4);
            }
            if step == 20 {
                renderer.set_text_scale(1.25);
                reference.set_text_scale(1.25);
            }
            let dpi = if step >= 19 { 2 } else { 1 };
            let old = renderer.display_batch_stats();
            let actual = renderer.snapshot(&scene, 512 * dpi, 288 * dpi, dpi as f32, &input)?;
            let expected = reference.snapshot(&scene, 512 * dpi, 288 * dpi, dpi as f32, &input)?;
            assert!(
                actual.rgba == expected.rgba,
                "step {step} worker {worker}, first byte {:?}",
                actual
                    .rgba
                    .iter()
                    .zip(&expected.rgba)
                    .position(|(a, b)| a != b)
            );
            let now = renderer.display_batch_stats();
            if step == 4 {
                assert!(now.mixed_replays > old.mixed_replays, "{now:?}");
            }
            // The whole label run can be drawn again after repairing one label.
            if step == 6 {
                // A previously unseen mask can take a preparation frame.
                assert_eq!(now.mixed_images - old.mixed_images, 1);
            }
            if step == 9 {
                assert_eq!(now.mixed_labels - old.mixed_labels, 1);
                assert_eq!(now.mixed_images - old.mixed_images, 1);
            }
            if matches!(step, 7 | 13 | 16 | 19 | 20) {
                assert_eq!(now.mixed_replays, old.mixed_replays);
            }
        }
    }
    Ok(())
}

#[test]
fn glyph_edits_upload_only_the_changed_slot_and_clear_removed_ink() -> TestResult {
    let gpu = device()?;
    for worker in [false, true] {
        let mut renderer = Renderer::with_device(gpu.clone())?;
        renderer.set_render_thread(worker)?;
        let mut reference = Renderer::with_device(gpu.clone())?;
        reference.set_subtree_geometry_enabled(false);
        let input = Interaction::default();
        let mut scene = mixed_group()?;
        for step in 0..23 {
            let group = &mut scene.children[0];
            group.set_property("x", Length(12. + (step % 20) as f64).into());
            let line = match step {
                0..=3 => "Sensor 00",
                4 => "Sensor 01",
                5 => "Sensor 00",
                6 => "Sensor 0",
                7 => "Sensor 02",
                8 => "Sensor 01",
                9 => "Sensor 00",
                10 => "Sensor 00000000",
                11 => "S",
                12 => "搜索 01",
                13 => "",
                14 => "Sensor 01",
                15 => "Sensor 00",
                _ if step % 2 == 0 => "Sensor 00",
                _ => "Sensor 01",
            };
            group.children[1].set_property("text", line.to_owned().into());
            if step == 8 {
                group.children[3].set_property("text", "Sensor 02".to_owned().into());
            }
            let dpi = if step < 16 { 1 } else { 2 };
            let before = renderer.subtree_geometry_stats();
            let actual = renderer.snapshot(&scene, 512 * dpi, 288 * dpi, dpi as f32, &input)?;
            let expected = reference.snapshot(&scene, 512 * dpi, 288 * dpi, dpi as f32, &input)?;
            assert!(
                actual.rgba == expected.rgba,
                "worker {worker}, step {step}, pixel {:?}",
                actual
                    .rgba
                    .iter()
                    .zip(&expected.rgba)
                    .position(|(a, b)| a != b)
            );
            let now = renderer.subtree_geometry_stats();
            if matches!(step, 4 | 5 | 21 | 22) {
                assert_eq!(now.incremental_runs - before.incremental_runs, 1);
                assert_eq!(now.compared_glyphs - before.compared_glyphs, 1);
            }
            if matches!(step, 4..=9 | 21 | 22) {
                // At 2x, step 21 restores the value still resident in the
                // buffer after step 20's directly streamed replacement.
                let n = match step {
                    8 => 2,
                    21 => 0,
                    _ => 1,
                };
                assert_eq!(
                    now.glyph_patch_bytes - before.glyph_patch_bytes
                        + 32 * (now.streamed_glyphs - before.streamed_glyphs),
                    n * 32,
                    "step {step}, {now:?}"
                );
                assert_eq!(
                    now.glyph_writes - before.glyph_writes + now.streamed_glyphs
                        - before.streamed_glyphs,
                    n
                );
                assert_eq!(now.geometry_bytes, before.geometry_bytes);
            }
        }
    }
    Ok(())
}

#[test]
fn glyph_edits_match_uncached_during_translation_and_across_window_handoff() -> TestResult {
    let gpu = device()?;
    let mut renderer = Renderer::with_device(gpu.clone())?;
    renderer.set_render_thread(true)?;
    let mut reference = Renderer::with_device(gpu)?;
    reference.set_render_thread(false)?;
    reference.set_subtree_geometry_enabled(false);
    let target = frame_target(&renderer);
    let mut scene = mixed_group()?;
    for step in 0..=145 {
        let group = &mut scene.children[0];
        group.set_property("x", Length(12. + (step % 24) as f64).into());
        if step > 0 {
            let label = 2 * ((step - 1) % 24) + 1;
            group.children[label].set_property("text", format!("Sensor {:02}", step % 100).into());
        }
        let old = renderer.subtree_geometry_stats();
        compare_window_packet(&mut renderer, &mut reference, &scene, &target)?;
        if step > 24 {
            let now = renderer.subtree_geometry_stats();
            assert_eq!(now.geometry_bytes, old.geometry_bytes, "rebuild at {step}");
            assert_eq!(
                now.glyph_patch_bytes - old.glyph_patch_bytes,
                64,
                "step {step}"
            );
            assert_eq!(now.glyph_writes - old.glyph_writes, 1);
        }
    }
    Ok(())
}

// Eight independent readouts on each frame. Every sampled value is new,
// even when the same panel location is visited again.
fn edit_many(group: &mut Node, step: usize) {
    let count = if step == 0 { 24 } else { 8 };
    for n in 0..count {
        let index = if step == 0 { n } else { 3 * n + (step - 1) % 3 };
        let value = if step == 0 {
            n
        } else {
            24 + (step - 1) * 8 + n
        };
        group.children[2 * index + 1].set_property("text", format!("Sensor {value:04}").into());
    }
}

#[test]
fn multiple_edits_preserve_pixels_including_kerning_wrap_and_direction_changes() -> TestResult {
    let gpu = device()?;
    let input = Interaction::default();
    for worker in [false, true] {
        let mut renderer = Renderer::with_device(gpu.clone())?;
        renderer.set_render_thread(worker)?;
        let mut reference = Renderer::with_device(gpu.clone())?;
        reference.set_subtree_geometry_enabled(false);
        reference.set_render_thread(false)?;
        let mut scene = mixed_group()?;
        for step in 0..=164 {
            let group = &mut scene.children[0];
            group.set_property("x", Length(12. + (step % 24) as f64).into());
            if step <= 145 {
                edit_many(group, step);
            } else {
                let text = match step {
                    146 => "AV AV",
                    147 => "office fi ffi",
                    148 => "Long words in a narrow space",
                    149 => "shelf 8.1-2",
                    150 => "e\u{301} · 中文",
                    151 => "A 99 שלום",
                    152 => "مرحبا 42",
                    153 => "A (B) 03",
                    154 => "测量界面",
                    155 => " leading ",
                    156 => "Vis\nible",
                    157 => "%",
                    158 => "Alert 23",
                    159 => "A.V. +0.1",
                    160 => "Alert 22",
                    _ => "Alert 21",
                };
                group.children[1].set_property("text", text.to_owned().into());
            }
            let before = renderer.display_batch_stats();
            let old = renderer.subtree_geometry_stats();
            let dpi = if step < 158 { 1 } else { 2 };
            let actual = renderer.snapshot(&scene, 512 * dpi, 288 * dpi, dpi as f32, &input)?;
            let expected = reference.snapshot(&scene, 512 * dpi, 288 * dpi, dpi as f32, &input)?;
            assert!(
                actual.rgba == expected.rgba,
                "worker {worker} step {step} first mismatch {:?}",
                actual
                    .rgba
                    .iter()
                    .zip(&expected.rgba)
                    .position(|(a, b)| a != b)
            );
            if (25..=145).contains(&step) {
                let changes = renderer.display_batch_stats();
                let now = renderer.subtree_geometry_stats();
                assert_eq!(changes.mixed_label_edits - before.mixed_label_edits, 8);
                assert_eq!(old.geometry_bytes, now.geometry_bytes);
                assert_eq!(now.glyph_writes - old.glyph_writes, 8);
                assert!((now.glyph_patch_bytes - old.glyph_patch_bytes) <= 8 * 4 * 32);
            }
        }
    }
    Ok(())
}

fn edit_translated(group: &mut Node, step: usize, bidi: bool) {
    let words = if bidi {
        [
            "حرارة",
            "מהירות",
            "A לחץ",
            "جهد V",
            "أداء",
            "מצב",
            "سرعة",
            "קו B",
        ]
    } else {
        [
            "温度",
            "東京",
            "速率",
            "서울",
            "Δείγμα",
            "Café",
            "Датчик",
            "München",
        ]
    };
    for (row, word) in words.iter().enumerate() {
        for col in 0..3 {
            if step != 0 && col != (step - 1) % 3 {
                continue;
            }
            let index = 3 * row + col;
            let value = if step == 0 {
                index
            } else {
                24 + (step - 1) * 8 + row
            };
            group.children[2 * index + 1].set_property("text", format!("{word} {value:04}").into());
        }
    }
}

#[test]
fn multilingual_panels_match_direct_paint_for_every_edit() -> TestResult {
    let gpu = device()?;
    for worker in [false, true] {
        let mut renderer = Renderer::with_device(gpu.clone())?;
        renderer.set_render_thread(worker)?;
        let mut reference = Renderer::with_device(gpu.clone())?;
        reference.set_render_thread(false)?;
        reference.set_subtree_geometry_enabled(false);
        let input = Interaction::default();
        for bidi in [false, true] {
            let mut scene = mixed_group()?;
            for step in 0..=145 {
                let group = &mut scene.children[0];
                group.set_property("x", Length(12. + (step % 24) as f64).into());
                edit_translated(group, step, bidi);
                let actual = renderer.snapshot(&scene, 512, 288, 1., &input)?;
                let expected = reference.snapshot(&scene, 512, 288, 1., &input)?;
                assert!(
                    actual.rgba == expected.rgba,
                    "bidi={bidi} worker={worker} step={step}, mismatch {:?}",
                    actual
                        .rgba
                        .iter()
                        .zip(&expected.rgba)
                        .position(|(a, b)| a != b)
                );
            }
        }
    }
    Ok(())
}

#[test]
fn queued_rgba_snapshots_preserve_pixels_layout_and_fifo_across_slot_reuse() -> TestResult {
    use xrack_renderer_wgpu::SnapshotQueue;
    let gpu = device()?;
    let mut reference = Renderer::with_device(gpu.clone())?;
    reference.set_subtree_geometry_enabled(false);
    let input = Interaction::default();
    for worker in [false, true] {
        let mut renderer = Renderer::with_device(gpu.clone())?;
        renderer.set_render_thread(worker)?;
        for depth in 1..=3 {
            let mut queue = SnapshotQueue::new(&renderer, [509, 287], depth)?;
            let mut expected = std::collections::VecDeque::new();
            let mut scene = mixed_group()?;
            for step in 0..15 {
                let group = &mut scene.children[0];
                group.set_property("x", Length(12. + step as f64).into());
                edit_translated(group, step, step >= 8);
                let frame = reference.snapshot(&scene, 509, 287, 1., &input)?;
                expected.push_back((step, frame));
                queue.submit(&mut renderer, &scene, 1., &input, step)?;
                if queue.is_full() {
                    assert!(
                        queue
                            .submit(&mut renderer, &scene, 1., &input, 999)
                            .is_err()
                    );
                }
                while queue.is_full() || (step == 14 && !queue.is_empty()) {
                    let ready = if step % 2 == 0 {
                        queue.try_retire()?
                    } else {
                        queue.retire(Duration::ZERO)?
                    };
                    let (tag, actual) = match ready {
                        Some(item) => item,
                        None => queue
                            .retire(Duration::from_secs(5))?
                            .ok_or("snapshot timeout")?,
                    };
                    let (wanted, frame) = expected.pop_front().ok_or("unexpected frame")?;
                    assert_eq!(tag, wanted);
                    assert_eq!(actual.layout, frame.layout);
                    assert!(actual.rgba == frame.rgba, "depth={depth}, frame={tag}");
                    assert_eq!([actual.width, actual.height], [509, 287]);
                }
            }
            assert!(queue.is_empty() && expected.is_empty());
            assert!(queue.try_retire()?.is_none());
        }
        assert!(SnapshotQueue::<()>::new(&renderer, [512, 288], 4).is_err());
    }
    Ok(())
}

#[test]
#[ignore = "Measure end-to-end RGBA snapshot readback, including final drain"]
fn benchmark_queued_snapshots() -> TestResult {
    use xrack_renderer_wgpu::SnapshotQueue;
    let gpu = device()?;
    let input = Interaction::default();
    let mut reference = None;
    for depth in if std::env::var_os("XRACK_QUEUE_REVERSE").is_some() {
        [3, 2, 1, 0]
    } else {
        [0, 1, 2, 3]
    } {
        let mut renderer = Renderer::with_device(gpu.clone())?;
        let mut scene = mixed_group()?;
        let mut queue = if depth == 0 {
            None
        } else {
            Some(SnapshotQueue::new(&renderer, [512, 288], depth)?)
        };
        let mut waits = Duration::ZERO;
        let mut latencies = Vec::with_capacity(121);
        let mut start = Instant::now();
        let mut final_rgba = None;
        let mut next = 0;
        for step in 0..=145 {
            let stamp = Instant::now();
            if step == 25 {
                start = stamp;
            }
            let group = &mut scene.children[0];
            group.set_property("x", Length(12. + (step % 24) as f64).into());
            edit_translated(group, step, false);
            if let Some(queue) = &mut queue {
                queue.submit(&mut renderer, &scene, 1., &input, (step, stamp))?;
                while queue.is_full() || (matches!(step, 24 | 145) && !queue.is_empty()) {
                    let at = Instant::now();
                    let ((id, issued), snapshot) = queue
                        .retire(Duration::from_secs(5))?
                        .ok_or("snapshot timeout")?;
                    assert_eq!(id, next);
                    next += 1;
                    if id >= 25 {
                        waits += at.elapsed();
                        latencies.push(issued.elapsed().as_secs_f64() * 1000.);
                    }
                    if id == 145 {
                        final_rgba = Some(snapshot.rgba);
                    }
                }
            } else {
                let snapshot = renderer.snapshot(&scene, 512, 288, 1., &input)?;
                if step >= 25 {
                    latencies.push(stamp.elapsed().as_secs_f64() * 1000.);
                }
                if step == 145 {
                    final_rgba = Some(snapshot.rgba);
                }
            }
        }
        let wall = start.elapsed();
        assert_eq!(latencies.len(), 121);
        let rgba = final_rgba.ok_or("missing final frame")?;
        if let Some(pixels) = &reference {
            assert!(pixels == &rgba);
        } else {
            reference = Some(rgba);
        }
        println!(
            "readback depth={depth} elapsed_ms={:.6} retire_ms={:.6} latency={:?}",
            wall.as_secs_f64() * 1000. / 121.,
            waits.as_secs_f64() * 1000. / 121.,
            percentiles(latencies)
        );
    }
    Ok(())
}

#[test]
fn window_tail_observes_the_final_drawable_in_submission_order() -> TestResult {
    let gpu = device()?;
    let mut renderer = Renderer::with_device(gpu.clone())?;
    renderer.set_render_thread(true)?;
    let mut reference = Renderer::with_device(gpu)?;
    reference.set_subtree_geometry_enabled(false);
    let input = Interaction::default();
    let target = frame_target(&renderer);
    let mirror = frame_target(&renderer);
    let mut scene = mixed_group()?;
    for step in 0..6 {
        edit_translated(&mut scene.children[0], step, true);
        let layout = Rc::new(renderer.layout_with_input(&scene, Size::new(512., 288.), &input));
        let expected =
            reference.snapshot_prepared(&scene, layout.as_ref().clone(), 512, 288, 1., &input)?;
        renderer.arm_window_handoff();
        renderer.draw_window_prepared(
            &scene,
            &layout,
            &target,
            1.,
            &input,
            &StackTransitions::default(),
        )?;
        let (tx, rx) = std::sync::mpsc::channel();
        let device = renderer.device.clone();
        let src = target.clone();
        let dst = mirror.clone();
        renderer.dispatch_window_with_tail(
            move || {
                let mut encoder = device.create_command_encoder(&Default::default());
                encoder.copy_texture_to_texture(
                    src.as_image_copy(),
                    dst.as_image_copy(),
                    src.size(),
                );
                ([None, Some(encoder.finish())], Rc::new(step))
            },
            move |_, _, _, _, token| {
                let _ = tx.send(*token);
            },
        );
        assert_eq!(rx.recv_timeout(Duration::from_secs(5))?, step);
        assert!(
            gpu_readback::read_texture(&renderer, &mirror)? == expected.rgba,
            "frame {step}"
        );
    }
    Ok(())
}

#[test]
#[ignore = "Compare nested AOT and interpreter render paths on the same adapter"]
fn benchmark_incremental_graph() -> TestResult {
    let gpu = device()?;
    let input = Interaction::default();
    let module =
        xrack_compiler::compile(include_str!("window_damage.xr"), "tests/window_damage.xr")?;
    let dynamic = xrack_interpreter::load_mlir(&module.mlir)?.create("IncrementalGraphProbe")?;
    let mut aot = window_damage_ui::IncrementalGraphProbe::new();
    for backend in ["aot", "interpreter"] {
        for case in ["move", "edit"] {
            let mut renderer = Renderer::with_device(gpu.clone())?;
            let target = frame_target(&renderer);
            let mut submissions = Vec::new();
            let mut times = Vec::new();
            let mut start_bytes = 0;
            let mut start_mesh = 0;
            for step in 0..=145 {
                let start = Instant::now();
                let shift = Length((step % 24) as f64);
                let changed = case == "edit" && step % 2 == 1;
                let caption = format!("Meter {:02}", if case == "edit" { step % 100 } else { 0 });
                let scene = if backend == "aot" {
                    aot.set_shift(shift);
                    aot.set_changed(changed);
                    aot.set_caption(caption);
                    aot.render_shared()
                } else {
                    dynamic.set("shift", shift.into())?;
                    dynamic.set("changed", changed.into())?;
                    dynamic.set("caption", caption.into())?;
                    dynamic.render_shared()
                };
                let layout = renderer.layout_with_input(&scene, Size::new(512., 288.), &input);
                let fence = renderer.submit_with_layout(&scene, &layout, &target, 1., &input)?;
                let submitted = start.elapsed().as_secs_f64() * 1000.;
                renderer.device.poll(wgpu::PollType::Wait {
                    submission_index: fence,
                    timeout: Some(Duration::from_secs(10)),
                })?;
                if step == 24 {
                    let u = renderer.stream_uploads();
                    start_bytes = u.mapped_vertex_bytes + u.copied_vertex_bytes;
                    start_mesh = renderer.subtree_geometry_stats().geometry_bytes;
                } else if step > 24 {
                    times.push(start.elapsed().as_secs_f64() * 1000.);
                    submissions.push(submitted);
                }
            }
            let u = renderer.stream_uploads();
            if let Some(dir) = std::env::var_os("TEST_UNDECLARED_OUTPUTS_DIR") {
                std::fs::write(
                    std::path::PathBuf::from(dir).join(format!("{backend}-{case}.rgba")),
                    gpu_readback::read_texture(&renderer, &target)?,
                )?;
            }
            println!(
                "graph {backend}-{case} submit={:?} total={:?} stream={} mesh={} graph={:?}",
                percentiles(submissions),
                percentiles(times),
                u.mapped_vertex_bytes + u.copied_vertex_bytes - start_bytes,
                renderer.subtree_geometry_stats().geometry_bytes - start_mesh,
                renderer.render_graph_stats(),
            );
        }
    }
    Ok(())
}

#[test]
fn compiled_render_graph_tracks_actual_edits_and_preserves_control_pixels() -> TestResult {
    let compiled =
        xrack_compiler::compile(include_str!("window_damage.xr"), "tests/window_damage.xr")?;
    let dynamic = xrack_interpreter::load_mlir(&compiled.mlir)?.create("IncrementalGraphProbe")?;
    let mut generated = window_damage_ui::IncrementalGraphProbe::new();
    let gpu = device()?;
    let mut renderer = Renderer::with_device(gpu.clone())?;
    let mut live = Renderer::with_device(gpu.clone())?;
    let mut reference = Renderer::with_device(gpu)?;
    renderer.set_render_thread(true)?;
    live.set_render_thread(false)?;
    reference.set_subtree_geometry_enabled(false);
    let input = Interaction::default();
    let mut last_actions: Option<[Node; 2]> = None;
    for step in 0..9 {
        let shift = Length((step.min(3) * 4) as f64);
        let changed = step == 4 || step == 5;
        let caption = if step > 4 { "Changed" } else { "Meter 00" }.to_string();
        generated.set_shift(shift);
        generated.set_changed(changed);
        generated.set_caption(caption.clone());
        dynamic.set("shift", shift.into())?;
        dynamic.set("changed", changed.into())?;
        dynamic.set("caption", caption.into())?;
        let scene = generated.render_shared();
        let other = dynamic.render_shared();
        let actions = [&scene, &other].map(|view| view.children[0].children[0].clone());
        assert!(!actions[0].shares_storage_with(&actions[1]));
        if let Some(last) = last_actions.replace(actions.clone()) {
            for (i, previous) in last.iter().enumerate() {
                assert_eq!(
                    actions[i].shares_storage_with(previous),
                    !matches!(step, 4..=6),
                    "scheduled branch on backend {i}, step {step}"
                );
            }
        }
        let panel = scene.children[0].render_plan().unwrap();
        assert_eq!(panel.declarations().len(), 10);
        assert_eq!(panel.local(), xrack_runtime::RenderPlan::TRANSFORM);
        assert_eq!(Some(panel), other.children[0].render_plan());
        let expected = reference.snapshot(&scene, 512, 288, 1., &input)?;
        for (backend, engine, view) in [
            ("aot", &mut renderer, &scene),
            ("interpreter", &mut live, &other),
        ] {
            let got = engine.snapshot(view, 512, 288, 1., &input)?;
            assert!(got.rgba == expected.rgba, "{backend} step {step}");
            let stats = engine.render_graph_stats();
            assert_eq!(stats.slots, 11, "{backend} {step} {stats:?}");
            assert_eq!(stats.planned_roots, 1, "{backend} {step} {stats:?}");
            assert!(stats.scoped_groups > 0, "{backend} {step} {stats:?}");
            if (1..=3).contains(&step) {
                assert!(stats.skipped >= 8, "{backend} {step} {stats:?}");
            }
            let dirty = engine.render_dirty_ranges();
            match step {
                0 => assert_eq!(dirty, std::slice::from_ref(&(0..11))),
                1..=3 => assert_eq!(dirty, std::slice::from_ref(&(1..2))),
                4 | 6 => assert_eq!(dirty, &[4..5, 10..11]),
                5 => assert_eq!(dirty, std::slice::from_ref(&(5..6))),
                _ => assert!(dirty.is_empty()),
            }
        }
    }
    assert!(renderer.subtree_geometry_stats().reused_draws > 0);
    // Pointer state is independent of declaration dirtiness.
    let scene = generated.render_shared();
    let idle = renderer.snapshot(&scene, 512, 288, 1., &input)?;
    let mut input = input;
    let layout = renderer.layout_with_input(&scene, Size::new(512., 288.), &input);
    input.pointer_move(&scene, &layout, Point { x: 74., y: 58. });
    let expected = reference.snapshot(&scene, 512, 288, 1., &input)?;
    let hovered = renderer.snapshot(&scene, 512, 288, 1., &input)?;
    assert!(idle.rgba != hovered.rgba);
    assert!(hovered.rgba == expected.rgba);
    assert!(renderer.render_dirty_ranges().is_empty());
    assert_eq!(renderer.render_graph_stats().skipped, 11);
    renderer.set_scene_observation(1, true);
    renderer.snapshot(&scene, 512, 288, 1., &input)?;
    assert_eq!(renderer.render_graph_stats().dirty, 11);
    // A host can edit a declaration the compiler considered static.
    let mut edited = scene.as_ref().clone();
    edited.children[0].children[1].children[1].set_property("background", Color(0xf02140ff).into());
    let expected = reference.snapshot(&edited, 512, 288, 1., &input)?;
    let got = renderer.snapshot(&edited, 512, 288, 1., &input)?;
    assert!(got.rgba == expected.rgba);
    // DerefMut deliberately drops the static sibling order on both
    // ancestors. These two plan changes must reach the render graph too.
    assert_eq!(renderer.render_dirty_ranges(), &[1..2, 6..7, 8..9]);
    edited.children[0].children[1].children[1].set_property("background", Color(0x1983afff).into());
    let expected = reference.snapshot(&edited, 512, 288, 1., &input)?;
    let got = renderer.snapshot(&edited, 512, 288, 1., &input)?;
    assert!(got.rgba == expected.rgba);
    assert_eq!(
        renderer.render_dirty_ranges(),
        std::slice::from_ref(&(8..9))
    );
    edited.children[0].children.swap(1, 2);
    let expected = reference.snapshot(&edited, 512, 288, 1., &input)?;
    let got = renderer.snapshot(&edited, 512, 288, 1., &input)?;
    assert!(got.rgba == expected.rgba);
    assert_eq!(renderer.render_graph_stats().slots, 0);
    Ok(())
}

#[test]
fn retained_overlap_respects_reordered_paint_plan_without_node_edits() -> TestResult {
    let gpu = device()?;
    let mut source = window_damage_ui::RetainedFillsProbe::new();
    source.set_angle(90.);
    let mut scene = source.render();
    let input = Interaction::default();
    let mut cached = Renderer::with_device(gpu.clone())?;
    let mut fresh = Renderer::with_device(gpu)?;
    fresh.set_subtree_geometry_enabled(false);
    let original = cached.snapshot(&scene, 512, 288, 1., &input)?;
    for step in 0..12 {
        let reverse = (2..8).contains(&step);
        if reverse {
            scene.children[0].set_static_paint_order(&[2, 1, 0]);
        } else {
            scene.children[0].set_natural_paint_order();
        }
        let expected = fresh.snapshot(&scene, 512, 288, 1., &input)?;
        let before = cached.subtree_geometry_stats().replayed_roots;
        let actual = cached.snapshot(&scene, 512, 288, 1., &input)?;
        assert_eq!(original.rgba != expected.rgba, reverse, "control at {step}");
        assert!(actual.rgba == expected.rgba, "stale paint order at {step}");
        if matches!(step, 1 | 7) {
            assert!(cached.subtree_geometry_stats().replayed_roots > before);
        }
    }
    Ok(())
}

#[test]
#[ignore = "Manual Metal soak with order, generation, clip and DPI invalidation"]
fn soak_retained_subtree_invalidation() -> TestResult {
    let frames = std::env::var("XRACK_SOAK_FRAMES")
        .ok()
        .map(|s| s.parse::<usize>())
        .transpose()?
        .unwrap_or(60_000);
    assert!(frames >= 1000);
    let gpu = device()?;
    let mut cached = Renderer::with_device(gpu.clone())?;
    let mut fresh = Renderer::with_device(gpu)?;
    fresh.set_subtree_geometry_enabled(false);
    let mut control = window_damage_ui::RetainedFillsProbe::new();
    let input = Interaction::default();
    let target = frame_target(&cached);
    let mut peak = 0;
    let mut checks = 0;
    let mut replays = 0;
    let start = Instant::now();
    for step in 0..frames {
        let phase = step % 251;
        let before = cached.subtree_geometry_stats().replayed_roots;
        if phase == 0 {
            cached.set_scene_observation((step / 251) as u64, false);
        }
        if phase == 160 {
            cached.trim_render_caches();
        }
        control.set_angle(if phase == 76 { 37. } else { 90. });
        control.set_shift(Length((step % 24) as f64));
        control.set_changed(phase >= 94);
        let mut scene = control.render();
        if (36..122).contains(&phase) {
            scene.children[0].set_static_paint_order(&[2, 1, 0]);
        }
        if (144..147).contains(&phase) {
            scene.children[0].set_property("clip", true.into());
        }
        let scale = if phase >= 200 { 1.25 } else { 1. };
        let size = Size::new(512. / scale, 288. / scale);
        let layout = cached.layout_with_input(&scene, size, &input);
        let fence = cached.submit_with_layout(&scene, &layout, &target, scale, &input)?;
        cached.device.poll(wgpu::PollType::Wait {
            submission_index: fence,
            timeout: Some(Duration::from_secs(10)),
        })?;
        let stats = cached.subtree_geometry_stats();
        // A DPI change can replace the canvas and start a new counter.
        replays += stats.replayed_roots.saturating_sub(before);
        peak = peak.max(stats.resident_bytes);
        assert!(peak <= 8 * 1024 * 1024);
        if matches!(
            phase,
            0 | 1 | 36 | 42 | 76 | 77 | 94 | 122 | 144 | 147 | 160 | 200 | 250
        ) || step + 1 == frames
        {
            let pixels = gpu_readback::read_texture(&cached, &target)?;
            let expected = fresh.snapshot(&scene, 512, 288, scale, &input)?;
            assert!(
                pixels == expected.rgba,
                "mismatch at frame {step} ({phase})"
            );
            checks += 1;
        }
    }
    assert!(
        replays > frames as u64 / 2,
        "replayed {replays} of {frames} frames"
    );
    println!(
        "soak frames={frames} checks={checks} replays={replays} peak_mesh_bytes={peak} elapsed={:?}",
        start.elapsed()
    );
    Ok(())
}

#[test]
fn scrolling_glyph_pages_preserve_order_and_reset_after_edits() -> TestResult {
    let gpu = device()?;
    let input = Interaction::default();
    for worker in [false, true] {
        let mut cached = Renderer::with_device(gpu.clone())?;
        cached.set_render_thread(worker)?;
        let mut fresh = Renderer::with_device(gpu.clone())?;
        fresh.set_render_thread(false)?;
        fresh.set_display_batching_enabled(false);
        let mut component = window_damage_ui::PaintListBench::new();
        component.set_labels(true);
        let mut ui = UiDriver::headless(component, Size::new(512., 288.));
        let mut reverse_hits = 0;
        for step in 0..48 {
            let delta = match step {
                0 => 0.,
                14..=21 => -24.,
                22 => 7.,
                23 => 17.,
                24 => 24. * 80.,
                25..=28 => -24.,
                29..=31 => 0.,
                _ => 24.,
            };
            if delta != 0. {
                assert!(ui.scroll("records", Point { x: 0., y: delta }));
            }
            if step == 32 {
                assert!(cached.display_batch_stats().reused_mask_lines > 0);
                if cached.device.adapter_info().backend == wgpu::Backend::Metal
                    && cached
                        .device
                        .features()
                        .contains(wgpu::Features::MAPPABLE_PRIMARY_BUFFERS)
                    && std::env::var_os("XRACK_DIRECT_STREAMS").is_none_or(|s| s != "0")
                {
                    let uploads = cached.stream_uploads();
                    assert!(uploads.scroll_page_bytes > 0);
                    // Each compact glyph has two 16-byte vertices. Reuse must
                    // amortize even the complete cost of creating the pages.
                    assert!(uploads.scroll_glyphs * 32 > uploads.scroll_page_bytes);
                    assert!(reverse_hits > 0);
                }
                cached.trim_render_caches();
                assert_eq!(cached.retained_text_vertices(), (0, 0));
            }
            let mut scene = ui.scene().clone();
            if step == 29 || step == 30 {
                let rows = &mut scene.children[0].children;
                rows[2].children[0].children[0]
                    .set_property("text", "History 42".to_owned().into());
                rows[7].children[0].children[0].set_property("color", Color(0xffaa55ff).into());
            }
            let scale = if step >= 38 { 2 } else { 1 };
            let before = cached.stream_uploads().scroll_glyphs;
            let draw = |renderer: &mut Renderer| {
                renderer.snapshot_prepared(
                    &scene,
                    ui.layout().clone(),
                    512 * scale,
                    288 * scale,
                    scale as f32,
                    &input,
                )
            };
            let actual = draw(&mut cached)?;
            let expected = draw(&mut fresh)?;
            assert!(
                actual.rgba == expected.rgba,
                "worker={worker} step={step} first differing byte {:?}",
                actual
                    .rgba
                    .iter()
                    .zip(&expected.rgba)
                    .position(|(a, b)| a != b)
            );
            if delta < 0. {
                reverse_hits += cached.stream_uploads().scroll_glyphs - before;
            }
        }
    }
    Ok(())
}

#[test]
fn full_view_clear_matches_paint_for_exposed_rows_and_partial_surfaces() -> TestResult {
    let device = device()?;
    let input = Interaction::default();
    let mut optimized = Renderer::with_device(device.clone())?;
    let mut reference = Renderer::with_device(device)?;
    reference.set_display_batching_enabled(false);
    for kind in [ItemKind::ListView, ItemKind::GridView] {
        for (width, alpha, radius, behind) in [
            (96., 255, 0., false),
            (96., 127, 0., false),
            (68., 255, 0., false),
            (96., 255, 12., false),
            (96., 127, 0., true),
        ] {
            let mut window = Node::new(ItemKind::Window, None);
            window.set_property("background", Color(0x552244ff).into());
            if behind {
                let mut back = Node::new(ItemKind::Rectangle, None);
                place(&mut back, 0., 0., 40., 48.);
                back.set_property("background", Color(0x55dd33ff).into());
                window.children.push(back);
            }
            // The empty area exposes any wrong clear color. Fully opaque
            // delegates alone would hide this error in a scrolling test.
            let mut view = Node::new(kind, None);
            place(&mut view, 0., 0., width, 48.);
            view.set_property("background", Color(0x2266cc00 | alpha).into());
            view.set_property("border-radius", Length(radius).into());
            window.children.push(view);
            for dpi in [1, 2] {
                let render =
                    |r: &mut Renderer| r.snapshot(&window, 96 * dpi, 48 * dpi, dpi as f32, &input);
                let actual = render(&mut optimized)?;
                let expected = render(&mut reference)?;
                assert!(
                    actual.rgba == expected.rgba,
                    "kind={kind:?} width={width} alpha={alpha} radius={radius} behind={behind} dpi={dpi}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn retained_list_paint_follows_palette_and_clip_changes() -> TestResult {
    let gpu = device()?;
    let input = Interaction::default();
    let mut reference = Renderer::with_device(gpu.clone())?;
    reference.set_display_batching_enabled(false);
    for worker in [false, true] {
        let mut renderer = Renderer::with_device(gpu.clone())?;
        renderer.set_render_thread(worker)?;
        let mut ui = UiDriver::headless(
            window_damage_ui::PaintListBench::new(),
            Size::new(512., 288.),
        );
        for i in 0..20 {
            let dy = match i {
                10 => 9.,
                11 => 15.,
                12..=14 => -24.,
                _ => 24.,
            };
            assert!(ui.scroll("records", Point { x: 0., y: dy }));
            let mut scene = ui.scene().clone();
            if (7..=9).contains(&i) {
                scene.children[0].children[2].children[0]
                    .set_property("background", Color(0x283344ff).into());
            }
            if i == 15 {
                renderer.trim_render_caches();
            }
            let render = |r: &mut Renderer| {
                r.snapshot_prepared(&scene, ui.layout().clone(), 512, 288, 1., &input)
            };
            let actual = render(&mut renderer)?;
            let expected = render(&mut reference)?;
            assert!(actual.rgba == expected.rgba, "worker={worker} frame={i}");
        }
    }
    Ok(())
}

#[test]
fn scroll_bindings_survive_rotating_uniform_buffers() -> TestResult {
    use xrack_renderer_wgpu::{OffscreenQueue, PipelineActivity};
    let mut renderer = Renderer::with_device(device()?)?;
    renderer.set_render_thread(false)?;
    let input = Interaction::default();
    let mut component = window_damage_ui::PaintListBench::new();
    component.set_labels(true);
    let mut ui = UiDriver::headless(component, Size::new(512., 288.));
    let mut queue = OffscreenQueue::new(&renderer, [512, 288], 3)?;
    let before = PipelineActivity::current();
    let mut retired = 0;
    for step in 0..48 {
        assert!(ui.scroll("records", Point { x: 0., y: 24. }));
        queue.submit_with_layout(&mut renderer, ui.scene(), ui.layout(), 1., &input, step)?;
        while queue.is_full() || (step == 47 && !queue.is_empty()) {
            let tag = queue.retire(Duration::from_secs(5), |tag, _| tag)?;
            assert_eq!(tag, Some(retired));
            retired += 1;
        }
    }
    assert_eq!(retired, 48);
    let counts = PipelineActivity::current().since(before);
    if renderer.device.adapter_info().backend == wgpu::Backend::Metal
        && renderer
            .device
            .features()
            .contains(wgpu::Features::MAPPABLE_PRIMARY_BUFFERS)
        && std::env::var_os("XRACK_DIRECT_STREAMS").is_none_or(|v| v != "0")
        && std::env::var_os("XRACK_UI_BIND_CACHE").is_none_or(|v| v != "0")
    {
        // Allow cold atlas and staging allocations without pinning their
        // exact count to one driver or a specific buffer rotation order.
        assert!(counts.ui_group_hits > counts.ui_group_builds, "{counts:?}");
    }
    Ok(())
}

#[test]
fn offscreen_submission_preserves_initialization_discard_and_empty_fences() -> TestResult {
    let renderer = Renderer::with_device(device()?)?;
    let device = &renderer.device;
    let queue = &renderer.queue;
    let target = frame_target(&renderer);
    let view = target.create_view(&Default::default());
    let encoder = || device.create_command_encoder(&Default::default());
    let wait = |index| {
        device.poll(wgpu::PollType::Wait {
            submission_index: Some(index),
            timeout: Some(Duration::from_secs(5)),
        })
    };
    let pass = |commands: &mut wgpu::CommandEncoder, load, store| {
        drop(commands.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load, store },
            })],
            ..Default::default()
        }));
    };
    // A real clear followed by a load must survive, even if both passes
    // otherwise have no draws. Discarding the first pass requires a fixup.
    for store in [wgpu::StoreOp::Store, wgpu::StoreOp::Discard] {
        let mut commands = encoder();
        pass(
            &mut commands,
            wgpu::LoadOp::Clear(wgpu::Color::WHITE),
            store,
        );
        pass(&mut commands, wgpu::LoadOp::Load, wgpu::StoreOp::Store);
        let frame = queue.submit([commands.finish()]);
        let empty = queue.submit([encoder().finish()]);
        wait(frame)?;
        wait(empty)?;
        let expected = if store == wgpu::StoreOp::Store {
            255
        } else {
            0
        };
        let rgba = gpu_readback::read_texture(&renderer, &target)?;
        assert!(rgba.iter().all(|&byte| byte == expected), "{store:?}");
    }

    // A partially initialized source must still be zeroed outside its
    // written region. Submit a second reader before waiting for the first.
    let make = |usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 256,
            usage: wgpu::BufferUsages::COPY_DST | usage,
            mapped_at_creation: false,
        })
    };
    let source = make(wgpu::BufferUsages::COPY_SRC);
    queue.write_buffer(&source, 64, &[19; 32]);
    let outputs = [
        make(wgpu::BufferUsages::MAP_READ),
        make(wgpu::BufferUsages::MAP_READ),
    ];
    let submissions = outputs.each_ref().map(|output| {
        let mut commands = encoder();
        commands.copy_buffer_to_buffer(&source, 0, output, 0, 256);
        queue.submit([commands.finish()])
    });
    for (output, submission) in outputs.iter().zip(submissions) {
        let (sender, receiver) = std::sync::mpsc::channel();
        output
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = sender.send(result);
            });
        wait(submission)?;
        receiver.recv_timeout(Duration::from_secs(5))??;
        let mut expected = [0; 256];
        expected[64..96].fill(19);
        assert_eq!(&*output.slice(..).get_mapped_range()?, &expected);
        output.unmap();
    }
    Ok(())
}

#[test]
fn scrolling_repeated_prefixes_reuses_pages_across_label_width_changes() -> TestResult {
    let gpu = device()?;
    let mut batch = Renderer::with_device(gpu.clone())?;
    let mut reference = Renderer::with_device(gpu)?;
    batch.set_render_thread(false)?;
    reference.set_display_batching_enabled(false);
    let input = Interaction::default();
    let mut component = window_damage_ui::PaintListBench::new();
    component.set_labels(true);
    let mut ui = UiDriver::headless(component, Size::new(512., 288.));
    let target = frame_target(&batch);
    let direct = batch.device.adapter_info().backend == wgpu::Backend::Metal
        && batch
            .device
            .features()
            .contains(wgpu::Features::MAPPABLE_PRIMARY_BUFFERS)
        && std::env::var_os("XRACK_DIRECT_STREAMS").is_none_or(|s| s != "0");
    let mut previous = batch.stream_uploads();
    let mut mask_passes = 0;
    for step in 0..=121 {
        if step > 0 {
            assert!(ui.scroll("records", Point { x: 0., y: 24. }));
        }
        let fence = batch.submit_with_layout(ui.scene(), ui.layout(), &target, 1., &input)?;
        batch.device.poll(wgpu::PollType::Wait {
            submission_index: fence,
            timeout: Some(Duration::from_secs(10)),
        })?;
        let current = batch.stream_uploads();
        if step == 24 {
            mask_passes = batch.display_batch_stats().scroll_mask_passes;
        }
        if direct && step > 24 {
            assert!(
                current.scroll_page_bytes > previous.scroll_page_bytes
                    || current.scroll_glyphs > previous.scroll_glyphs,
                "lost the resident page at step {step}"
            );
        }
        if matches!(step, 24..=32 | 88..=102 | 121) {
            let expected = reference.snapshot_prepared(
                ui.scene(),
                ui.layout().clone(),
                512,
                288,
                1.,
                &input,
            )?;
            let actual = gpu_readback::read_texture(&batch, &target)?;
            assert!(
                actual == expected.rgba,
                "wrong glyph coverage at step {step}"
            );
        }
        previous = current;
    }
    if direct {
        assert_eq!(
            batch.display_batch_stats().scroll_mask_passes,
            mask_passes,
            "the repeated suffix should not start another mask pass"
        );
    }
    Ok(())
}
