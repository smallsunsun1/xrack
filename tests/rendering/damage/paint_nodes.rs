//! Retained drawing, resource lifetime and offscreen pixel regressions.
use super::{Harness, TestResult};
use paint_fixtures::{
    Badge, device, edit_many, edit_translated, frame_target, mixed_group, mixed_icon, moving_group,
    place, tiles,
};
use std::{rc::Rc, time::Duration};
use xrack_layout::{Interaction, Point, Size, StackTransitions};
use xrack_renderer_wgpu::{Renderer, WindowDamage};
use xrack_runtime::{
    Color, Component, GeometryHandle, ItemKind, Length, Node, register_custom_item,
};
use xrack_testing::UiDriver;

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
    scene.write_input("background", Color(0xffffffff));
    let mut preview = Node::new(ItemKind::ColorPreview, None);
    place(&mut preview, 10., 10., 48., 32.);
    preview.write_input("color", Color(0xff0000ff));
    scene.push_child(preview);
    let input = Interaction::default();
    let pixel = |image: &[u8], x: usize| image[(20 * 160 + x) * 4..(20 * 160 + x) * 4 + 4].to_vec();
    let (_, initial) = harness.compare(&scene, &input, true)?;
    assert_eq!(pixel(&initial, 12), [255, 0, 0, 255]);
    let before = harness.reference.paint_node_stats();
    place(&mut scene.children_mut()[0], 20., 10., 48., 32.);
    let (work, moved) = harness.compare(&scene, &input, true)?;
    super::assert_small(work, [160, 120]);
    assert_eq!(pixel(&moved, 12), [255; 4]);
    assert_eq!(pixel(&moved, 24), [255, 0, 0, 255]);
    let after = harness.reference.paint_node_stats();
    assert_eq!(after.updates, before.updates);
    assert!(after.reuses > before.reuses);
    scene.children_mut()[0].write_input("color", Color(0));
    let (_, clear) = harness.compare(&scene, &input, true)?;
    assert_ne!(pixel(&clear, 24), pixel(&clear, 28));
    place(&mut scene.children_mut()[0], 20., 10., 80., 32.);
    let (_, wide) = harness.compare(&scene, &input, true)?;
    assert_eq!(pixel(&wide, 24), pixel(&wide, 28));
    let mut line = Node::new(ItemKind::ToolSeparator, None);
    place(&mut line, 20., 10., 80., 32.);
    line.write_input("stroke-width", Length(4.));
    line.write_input("color", Color(0x112233ff));
    scene.children_mut()[0] = line;
    let (_, changed) = harness.compare(&scene, &input, true)?;
    assert_eq!(pixel(&changed, 24), [255; 4]);
    assert_eq!(pixel(&changed, 60), [0x11, 0x22, 0x33, 255]);
    Ok(())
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
            overlay.write_input("background", Color(0x88ff0099));
            scene.push_child(overlay);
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
        let mut badge = &mut scene.children_mut()[0];
        for _ in 0..3 {
            badge = badge.stored_at_mut(&[0]).unwrap();
        }
        badge.write_input("revision", if covered { 2_i64 } else { 1_i64 });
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
    place(&mut scene.children_mut()[143], 10., 10., 28., 28.);
    scene.children_mut()[143].write_input("revision", 1_i64);
    scene.children_mut()[143].write_input("opacity", 0.5_f64);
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
    let compiled = xrack_compiler::compile(
        include_str!("window_damage.xr"),
        "tests/rendering/damage/window_damage.xr",
    )?;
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
        for row in scene.children_mut()[0].children_mut() {
            let label = row.stored_at_mut(&[0, 0]).unwrap();
            let caption = format!(
                "Long caption for {} in a scrolling row",
                label.text("text").unwrap_or_default()
            );
            label.write_input("text", caption);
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
    scene.write_input("background", Color(0x223344ff));
    for n in 0..80 {
        let mut rect = Node::new(ItemKind::Rectangle, None);
        place(
            &mut rect,
            5.125 + (n % 10) as f32 * 42.,
            8.25 + (n / 10) as f32 * 31.,
            36.,
            24.,
        );
        rect.write_input("background", Color(0x2288ccff));
        rect.write_input("opacity", 0.6f64);
        rect.write_input("border-radius", Length(5.));
        scene.push_child(rect);
    }
    for n in 0..5 {
        scene.children_mut()[n].write_input("background", Color(0x33dd88ff));
        if n == 3 {
            renderer.trim_render_caches();
            reference.trim_render_caches();
        }
        compare_window_packet(&mut renderer, &mut reference, &scene, &target)?;
    }
    assert!(renderer.threaded_passes() > 0);
    let mut label = Node::new(ItemKind::Text, None);
    place(&mut label, 20., 12., 200., 34.);
    label.write_input("text", "First layer".to_owned());
    scene.children_mut()[0].push_child(label);
    for caption in ["Next", "回放", "New masks"] {
        scene.children_mut()[0].children_mut()[0].write_input("text", caption.to_owned());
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
    scene.write_input("background", Color(0x112233ff));
    let mut shader = Node::new(ItemKind::CustomRender, None);
    place(&mut shader, 10., 20., 120., 96.);
    shader.write_input("fragment-shader","fn shade(uv: vec2<f32>, frame: vec4<f32>) -> vec4<f32> { return vec4(uv.x, uv.y, frame.w * 0.25, 1.0); }".to_owned());
    scene.push_child(shader);
    let mut text = Node::new(ItemKind::Text, None);
    place(&mut text, 20., 32., 260., 32.);
    scene.push_child(text);
    for (index, label) in ["worker glyphs", "不同字符", "worker glyphs"]
        .iter()
        .enumerate()
    {
        scene.children_mut()[0].write_input("revision", index as i64);
        scene.children_mut()[1].write_input("text", (*label).to_owned());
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
        scene.children_mut()[0].write_input("revision", step);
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
            scene.children_mut()[0].children_mut()[3].children_mut()[0]
                .write_input("background", Color(0xaa2211ff));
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
                scene.children_mut()[0].children_mut()[2]
                    .write_input("background", Color(0xe0ac34ff));
            }
            if i >= 6 {
                scene.children_mut()[0].children_mut()[3].write_input("width", Length(10.));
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
    let compiled = xrack_compiler::compile(
        include_str!("window_damage.xr"),
        "tests/rendering/damage/window_damage.xr",
    )?;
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
        gpu_readback::assert_recomposited(
            &renderer,
            &actual,
            &expected,
            format_args!("AOT at {index}"),
        );
        gpu_readback::assert_frame(&other, &actual, format_args!("backend parity at {index}"));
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
            nested.children_mut().as_mut_slice().reverse();
        }
        if i == 4 {
            nested.pop_child();
        }
        scene.children_mut()[0].insert_child(3, nested);
        let mut over = Node::new("Rectangle", None);
        place(&mut over, 128., 102., 206., 44.);
        over.write_input("background", Color(0x2541ee55));
        scene.push_child(over);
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
fn subtree_replay_preserves_translucent_order_and_rebuilds_after_edits() -> TestResult {
    let compiled = xrack_compiler::compile(
        include_str!("window_damage.xr"),
        "tests/rendering/damage/window_damage.xr",
    )?;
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
        let mut first = None;
        for (renderer, tree) in [(&mut native, scene), (&mut dynamic, live.render_shared())] {
            let old = renderer.subtree_geometry_stats();
            let actual = renderer.snapshot(&tree, 512, 288, 1., &input)?;
            let stats = renderer.subtree_geometry_stats();
            if let Some(compiled) = &first {
                gpu_readback::assert_frame(
                    &actual,
                    compiled,
                    format_args!("backend parity at {step}"),
                );
            } else {
                gpu_readback::assert_recomposited(
                    renderer,
                    &actual,
                    &expected,
                    format_args!("replay at {step}"),
                );
                first = Some(actual);
            }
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
fn large_stable_group_promotes_but_never_replays_a_stale_cell() -> TestResult {
    let gpu = device()?;
    let mut cached = Renderer::with_device(gpu.clone())?;
    let mut reference = Renderer::with_device(gpu)?;
    reference.set_subtree_geometry_enabled(false);
    let input = Interaction::default();
    let mut scene = moving_group(90., 1., 0., 0);
    for slot in 0..42 * 27 {
        let mut tile = Node::new(ItemKind::Rectangle, None);
        place(
            &mut tile,
            4. + (slot % 42) as f32 * 5.,
            4. + (slot / 42) as f32 * 5.,
            4.,
            4.,
        );
        tile.write_input(
            "background",
            Color(if slot % 2 == 0 {
                0x2851cbff
            } else {
                0x18c0aaff
            }),
        );
        scene.children_mut()[0].push_child(tile);
    }
    scene = scene.into_shared();
    for step in 0..10 {
        scene.children_mut()[0].write_input("x", xrack_runtime::Length(132. + step as f64));
        if step == 4 {
            scene
                .stored_at_mut(&[0, 1025])
                .unwrap()
                .write_input("background", Color(0xf00722ff));
        }
        let old = cached.subtree_geometry_stats();
        let actual = cached.snapshot(&scene, 512, 288, 1., &input)?;
        let expected = reference.snapshot(&scene, 512, 288, 1., &input)?;
        gpu_readback::assert_frame(&actual, &expected, format_args!("large group step {step}"));
        let now = cached.subtree_geometry_stats();
        if matches!(step, 2 | 3 | 9) {
            assert!(
                now.replayed_fills - old.replayed_fills > 1024,
                "step {step} {now:?}"
            );
        } else if step == 4 {
            assert_eq!(now.replayed_roots, old.replayed_roots);
        }
        assert!(now.resident_bytes <= 8 * 1024 * 1024);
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
            scene.children_mut()[0].write_input("clip", true);
        }
        if step == 4 {
            cached.set_scene_observation(10, false);
        }
        if step == 6 {
            cached.trim_render_caches();
        }
        if step == 8 {
            scene.children_mut()[0]
                .children_mut()
                .as_mut_slice()
                .reverse();
        }
        if step == 9 {
            scene.children_mut()[0].pop_child();
        }
        let old = cached.subtree_geometry_stats();
        let actual = cached.snapshot(&scene, 512, 288, 1., &input)?;
        let expected = reference.snapshot(&scene, 512, 288, 1., &input)?;
        gpu_readback::assert_frame(
            &actual,
            &expected,
            format_args!("different pixels at {step}"),
        );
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
        gpu_readback::assert_recomposited(
            &cached,
            &actual,
            &expected,
            format_args!("pixels at step {i}"),
        );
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

#[test]
fn mixed_panel_changes_retain_the_other_material_on_both_backends() -> TestResult {
    let compiled = xrack_compiler::compile(
        include_str!("window_damage.xr"),
        "tests/rendering/damage/window_damage.xr",
    )?;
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
            let group = &mut scene.children_mut()[0];
            let x = if step == 7 { 17.25 } else { 12. + step as f64 };
            group.write_input("x", Length(x));
            if step == 5 {
                group.children_mut()[3].write_input("text", "Changed".to_owned());
            }
            if step == 8 {
                group.children_mut()[6].write_input("source", mixed_icon(true)?);
            }
            if step == 10 {
                group.children_mut()[9].write_input("color", Color(0xfbed68ff));
            }
            if step == 11 {
                group.children_mut()[9].write_input("color", Color(0xffffffff));
            }
            if step == 13 {
                group.children_mut()[0].write_input("x", Length(34.));
            }
            if step == 14 {
                group.children_mut()[0].write_input("x", Length(8.));
            }
            if step == 16 {
                group.children_mut()[5].write_input("visible", false);
            }
            if step == 17 {
                group.children_mut()[5].write_input("visible", true);
            }
            if step == 18 {
                group.children_mut().swap(0, 4);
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
            let group = &mut scene.children_mut()[0];
            group.write_input("x", Length(12. + (step % 20) as f64));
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
            group.children_mut()[1].write_input("text", line.to_owned());
            if step == 8 {
                group.children_mut()[3].write_input("text", "Sensor 02".to_owned());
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
        let group = &mut scene.children_mut()[0];
        group.write_input("x", Length(12. + (step % 24) as f64));
        if step > 0 {
            let label = 2 * ((step - 1) % 24) + 1;
            group.children_mut()[label].write_input("text", format!("Sensor {:02}", step % 100));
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
            let group = &mut scene.children_mut()[0];
            group.write_input("x", Length(12. + (step % 24) as f64));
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
                group.children_mut()[1].write_input("text", text.to_owned());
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
                let group = &mut scene.children_mut()[0];
                group.write_input("x", Length(12. + (step % 24) as f64));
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
                let group = &mut scene.children_mut()[0];
                group.write_input("x", Length(12. + step as f64));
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
        edit_translated(&mut scene.children_mut()[0], step, true);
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
fn sparse_mesh_updates_match_cold_pixels_on_both_backends() -> TestResult {
    let compiled = xrack_compiler::compile(
        include_str!("window_damage.xr"),
        "tests/rendering/damage/window_damage.xr",
    )?;
    let dynamic = xrack_interpreter::load_mlir(&compiled.mlir)?.create("SparseStreamProbe")?;
    let mut native = window_damage_ui::SparseStreamProbe::new();
    native.invoke_init_rows();
    dynamic.invoke("init-rows", &[])?;
    let gpu = device()?;
    let mut renderers = [
        Renderer::with_device(gpu.clone())?,
        Renderer::with_device(gpu.clone())?,
    ];
    let input = Interaction::default();
    // Move one row out of the frustum and back. Skip an intermediate
    // publication on purpose, then restore the ordinary incremental path.
    for step in 0..10 {
        native.invoke_advance();
        dynamic.invoke("advance", &[])?;
        let frames = [native.render(), dynamic.try_render()?.as_ref().clone()];
        if step == 6 {
            continue;
        }
        // Give the reference its own scene as well as its own renderer.
        // Querying frames[0] here would consume its pending BVH edits.
        let mut cold = window_damage_ui::SparseStreamProbe::new();
        cold.invoke_init_rows();
        for _ in 0..=step {
            cold.invoke_advance();
        }
        let expected =
            Renderer::with_device(gpu.clone())?.snapshot(&cold.render(), 960, 540, 1., &input)?;
        for (renderer, frame) in renderers.iter_mut().zip(frames) {
            let before = renderer.scene_draw_stats();
            let actual = renderer.snapshot(&frame, 960, 540, 1., &input)?;
            let after = renderer.scene_draw_stats();
            assert!(
                expected.rgba == actual.rgba,
                "stale instance or indirect count on frame {step}"
            );
            if step == 7 {
                assert_eq!(before.sparse_instance_frames, after.sparse_instance_frames);
            }
            if matches!(step, 3..=5 | 9)
                && renderer.device.adapter_info().backend == wgpu::Backend::Metal
            {
                assert_eq!(after.sparse_instance_rows - before.sparse_instance_rows, 1);
                assert_eq!(
                    after.sparse_frustum_rows - before.sparse_frustum_rows,
                    1,
                    "frame {step}"
                );
                assert_eq!(
                    after.sparse_frustum_queries - before.sparse_frustum_queries,
                    1
                );
                assert_eq!(
                    after.instance_upload_bytes - before.instance_upload_bytes,
                    72
                );
                assert_eq!(after.gpu_frustum_candidates, before.gpu_frustum_candidates);
                assert!((1..32).contains(&(after.sparse_bvh_nodes - before.sparse_bvh_nodes)));
                assert!(
                    after.sparse_indirect_writes + after.sparse_indirect_reuses
                        > before.sparse_indirect_writes + before.sparse_indirect_reuses
                );
            }
        }
    }
    Ok(())
}

#[test]
fn live_inputs_mark_ranges_before_rendering_on_both_backends() -> TestResult {
    let compiled = xrack_compiler::compile(
        include_str!("window_damage.xr"),
        "tests/rendering/damage/window_damage.xr",
    )?;
    let dynamic = xrack_interpreter::load_mlir(&compiled.mlir)?.create("PropertyRangeProbe")?;
    let mut generated = window_damage_ui::PropertyRangeProbe::new();
    let gpu = device()?;
    let mut aot = Renderer::with_device(gpu.clone())?;
    let mut interpreter = Renderer::with_device(gpu)?;
    let input = Interaction::default();
    let mut prior: Option<[Node; 2]> = None;
    for (step, (property, value, expected)) in [
        ("init", 0, vec![]),
        ("health", 90, vec![1..3]),
        ("health", 90, vec![]),
        ("unused", 2, vec![]),
        ("alternate", 1, vec![2..3]),
        ("health", 75, vec![1..2]),
        ("mana", 31, vec![2..4]),
        ("alternate", 0, vec![2..3]),
        ("mana", 60, vec![3..4]),
    ]
    .into_iter()
    .enumerate()
    {
        match property {
            "health" => generated.set_health(value),
            "mana" => generated.set_mana(value),
            "alternate" => generated.set_alternate(value != 0),
            "unused" => generated.set_unused(value),
            _ => {}
        }
        if step != 0 {
            dynamic.set(
                property,
                if property == "alternate" {
                    (value != 0).into()
                } else {
                    xrack_runtime::Value::Int(value)
                },
            )?;
        }
        assert_eq!(aot.pending_render_ranges(), expected, "AOT step {step}");
        assert_eq!(
            interpreter.pending_render_ranges(),
            expected,
            "interpreter step {step}"
        );
        let current = [generated.render(), dynamic.try_render()?.as_ref().clone()];
        if let Some(previous) = &prior {
            for (before, after) in previous.iter().zip(&current) {
                for (index, child) in after.children.iter().enumerate() {
                    let dirty = expected.iter().any(|range| range.contains(&(index + 1)));
                    assert_eq!(
                        child.shares_storage_with(&before.children[index]),
                        !dirty,
                        "unexpected binding work at step {step}, child {index}"
                    );
                }
            }
        }
        let left = aot.snapshot(&current[0], 300, 160, 1., &input)?;
        let right = interpreter.snapshot(&current[1], 300, 160, 1., &input)?;
        prior = Some(current);
        assert!(left.rgba == right.rgba, "pixel mismatch at step {step}");
        if step != 0 {
            assert_eq!(aot.render_dirty_ranges(), expected.as_slice());
            assert_eq!(interpreter.render_dirty_ranges(), expected.as_slice());
        }
        assert!(
            aot.pending_render_ranges().is_empty()
                && interpreter.pending_render_ranges().is_empty()
        );
    }
    Ok(())
}

#[test]
fn compiled_render_graph_tracks_actual_edits_and_preserves_control_pixels() -> TestResult {
    let compiled = xrack_compiler::compile(
        include_str!("window_damage.xr"),
        "tests/rendering/damage/window_damage.xr",
    )?;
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
    let mut frames = [
        xrack_layout::FrameCache::default(),
        xrack_layout::FrameCache::default(),
    ];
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
        for (cache, (backend, engine, view)) in frames.iter_mut().zip([
            ("aot", &mut renderer, &scene),
            ("interpreter", &mut live, &other),
        ]) {
            let size = Size::new(512., 288.);
            let prepared = cache.prepare(view.clone(), size, &input, |scene| {
                let layout = engine.layout_with_input(&scene, size, &input);
                (scene, layout)
            });
            let got = engine.snapshot_prepared_frame(&prepared, 512, 288, 1., &input)?;
            assert!(got.rgba == expected.rgba, "{backend} step {step}");
            let stats = engine.render_graph_stats();
            if step > 0 {
                assert_eq!(stats.scheduled_frames, 1, "{backend} {step} {stats:?}");
                assert_eq!(stats.scheduled, prepared.scene_delta().updates().len());
            }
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
    edited.children_mut()[0].children_mut()[1].children_mut()[1]
        .write_input("background", Color(0xf02140ff));
    let expected = reference.snapshot(&edited, 512, 288, 1., &input)?;
    let got = renderer.snapshot(&edited, 512, 288, 1., &input)?;
    assert!(got.rgba == expected.rgba);
    // DerefMut deliberately drops the static sibling order on both
    // ancestors. These two plan changes must reach the render graph too.
    assert_eq!(renderer.render_dirty_ranges(), &[1..2, 6..7, 8..9]);
    edited.children_mut()[0].children_mut()[1].children_mut()[1]
        .write_input("background", Color(0x1983afff));
    let expected = reference.snapshot(&edited, 512, 288, 1., &input)?;
    let got = renderer.snapshot(&edited, 512, 288, 1., &input)?;
    assert!(got.rgba == expected.rgba);
    assert_eq!(
        renderer.render_dirty_ranges(),
        std::slice::from_ref(&(8..9))
    );
    edited.children_mut()[0].children_mut().swap(1, 2);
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
            scene.children_mut()[0].set_static_paint_order(&[2, 1, 0]);
        } else {
            scene.children_mut()[0].set_natural_paint_order();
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
                let mut rows = scene.stored_at_mut(&[0]).unwrap().children_mut();
                rows[2].children_mut()[0].children_mut()[0]
                    .write_input("text", "History 42".to_owned());
                rows[7].children_mut()[0].children_mut()[0].write_input("color", Color(0xffaa55ff));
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
            window.write_input("background", Color(0x552244ff));
            if behind {
                let mut back = Node::new(ItemKind::Rectangle, None);
                place(&mut back, 0., 0., 40., 48.);
                back.write_input("background", Color(0x55dd33ff));
                window.push_child(back);
            }
            // The empty area exposes any wrong clear color. Fully opaque
            // delegates alone would hide this error in a scrolling test.
            let mut view = Node::new(kind, None);
            place(&mut view, 0., 0., width, 48.);
            view.write_input("background", Color(0x2266cc00 | alpha));
            view.write_input("border-radius", Length(radius));
            window.push_child(view);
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
                scene.children_mut()[0].children_mut()[2].children_mut()[0]
                    .write_input("background", Color(0x283344ff));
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
