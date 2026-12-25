//! Offscreen workloads paired with the Qt Quick reference in qt.cpp.
use paint_fixtures::*;
use std::{
    rc::Rc,
    time::{Duration, Instant},
};
use xrack_layout::{Interaction, Point, Size, StackTransitions};
use xrack_renderer_wgpu::{Renderer, WindowDamage};
use xrack_runtime::{
    Color, Component, GeometryHandle, ItemKind, Length, Node, register_custom_item,
};
use xrack_testing::UiDriver;

fn percentiles(mut samples: Vec<f64>) -> (f64, f64) {
    samples.sort_by(f64::total_cmp);
    let at = |p: usize| samples[(p * samples.len()).div_ceil(100) - 1];
    (at(50), at(95))
}

#[test]
#[ignore = "Manual Metal comparison, see benchmarks/paint_nodes/README.md"]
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
#[ignore = "Compare nested AOT and interpreter render paths on the same adapter"]
fn benchmark_incremental_graph() -> TestResult {
    let gpu = device()?;
    let input = Interaction::default();
    let module = xrack_compiler::compile(
        include_str!("../../tests/rendering/damage/window_damage.xr"),
        "tests/rendering/damage/window_damage.xr",
    )?;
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
