use super::*;

#[test]
fn rdg_gpu_cost_reorders_critical_producer_but_honors_fences() {
    let build = |fence| {
        let mut g = FrameGraph::default();
        let a = g.resource("a", Kind::Token, false);
        let b = g.resource("b", Kind::Token, false);
        let c = g.resource("c", Kind::Token, false);
        g.pass("short", Pipe::Compute, [a.all(Access::Write)], fence);
        g.pass("critical", Pipe::Compute, [b.all(Access::Write)], false);
        g.pass(
            "graphics",
            Pipe::Graphics,
            [b.all(Access::Read), c.all(Access::Write)],
            false,
        );
        g.pass(
            "join",
            Pipe::Graphics,
            [a.all(Access::Read), c.all(Access::Read)],
            true,
        );
        g
    };
    let ns = [10, 20, 80, 1];
    let g = build(false);
    let before = g.compile(true).unwrap();
    let after = g.compile_inner(true, true, Some((&ns, 0))).unwrap();
    assert_eq!(cost(&before, &ns, true).0, 111);
    assert_eq!(cost(&after, &ns, true).0, 101);
    assert_eq!(after.passes[0].index, 1);
    assert!(
        after
            .passes
            .iter()
            .find(|p| p.index == 2)
            .unwrap()
            .waits
            .contains(&1)
    );
    assert_eq!(
        build(true)
            .compile_inner(true, true, Some((&ns, 0)))
            .unwrap()
            .passes[0]
            .index,
        0
    );
    assert!(
        g.compile_inner(true, true, Some((&[10, 0, 20, 1], 0)))
            .is_err()
    );
    assert!(sample(&after, 1., 4, &[1, 2, 3, 4]).is_none());
    assert!(sample(&after, 1., 4, &[1, 5, 4, 8, 10, 10, 14, 15]).is_none());
    let row = sample(&after, 1., 4, &[1, 5, 4, 8, 10, 12, 14, 15]).unwrap();
    assert_eq!(row.span, 14);
    assert_eq!(row.times[1], 4);
}

#[cfg(not(target_family = "wasm"))]
#[test]
#[ignore = "requires encoder timestamps"]
fn rdg_gpu_history_rewrites_real_lifetimes() -> Result<(), Box<dyn std::error::Error>> {
    for branches in [4, 40] {
        profile_copy_branches(branches)?;
    }
    Ok(())
}

#[cfg(not(target_family = "wasm"))]
fn profile_copy_branches(branches: usize) -> Result<(), Box<dyn std::error::Error>> {
    let count = branches as u64;
    let renderer = crate::rdg::tests::renderer()?;
    let (d, q) = (&renderer.device, &renderer.queue);
    const BLOCK: u64 = 2 * 1024 * 1024;
    const PART: u64 = 256 * 1024;
    let mut graph = FrameGraph::default();
    let buf = |bytes| Kind::Buffer { bytes };
    let source = graph.resource("upload", buf(count * BLOCK), true);
    let output = graph.resource("readback", buf(count * PART), true);
    let mut stages = Vec::new();
    for i in 0..count {
        let tmp = graph.resource(format!("temporary {i}"), buf(BLOCK), false);
        let head = graph.resource(format!("visible {i}"), buf(PART), false);
        graph.pass(
            format!("produce {i}"),
            Pipe::Copy,
            [
                source.at(i * BLOCK..(i + 1) * BLOCK, Access::CopySrc),
                tmp.all(Access::CopyDst),
            ],
            false,
        );
        stages.push((tmp, head));
    }
    for (i, &(tmp, head)) in stages.iter().enumerate() {
        graph.pass(
            format!("consume {i}"),
            Pipe::Copy,
            [tmp.at(0..PART, Access::CopySrc), head.all(Access::CopyDst)],
            false,
        );
    }
    graph.pass(
        "join",
        Pipe::Copy,
        stages
            .iter()
            .map(|s| s.1.all(Access::CopySrc))
            .chain([output.all(Access::CopyDst)]),
        false,
    );
    let buffer = |size, usage| {
        d.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage,
            mapped_at_creation: false,
        })
    };
    let src = buffer(
        count * BLOCK,
        wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
    );
    let dst = buffer(
        count * PART,
        wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
    );
    for i in 0..count {
        q.write_buffer(&src, i * BLOCK, &vec![i as u8 + 1; PART as usize]);
    }
    assert!(TimedArena::new(d, q, &graph, Some(BLOCK + count * PART - 1)).is_err());
    let mut arena = TimedArena::new(d, q, &graph, None)?;
    let supported = !arena.settled();
    let path = tempfile::tempdir()?;
    let cache = || {
        crate::scene3d::xrs_profile::Cache::open(
            path.path().into(),
            d,
            "schedule-test",
            true,
            "copy",
        )
        .ok_or("missing schedule cache")
    };
    let trial = std::env::var("XRACK_TEST_SCHEDULE_PROFILE").ok();
    if let Some(mode) = trial.as_deref() {
        assert!(matches!(mode, "cold" | "warm"));
        assert!(supported && std::env::var_os("XRACK_XRG_PROFILE_CACHE").is_some());
        arena.set_workload(("copy branches", branches))?;
        crate::scene3d::xrs_profile::drain();
        assert!(arena.load_schedule());
        assert_eq!(arena.restored(), mode == "warm");
        println!(
            "schedule cache mode={mode} branches={branches} restored={}",
            arena.restored()
        );
    } else if supported {
        arena.attach_cache(branches, cache()?);
    }
    arena.import_buffer(source, &src)?;
    arena.import_buffer(output, &dst)?;
    let original = arena.arena().plan().allocated_bytes;
    let mut minimum = original;
    for frame in 0..32 {
        let mut encoder = d.create_command_encoder(&Default::default());
        arena.encode(&mut encoder, |p, b, e| {
            match p.index {
                i if i < branches => e.copy_buffer_to_buffer(
                    b.buffer(source)?,
                    i as u64 * BLOCK,
                    b.buffer(stages[i].0)?,
                    0,
                    BLOCK,
                ),
                i if i < 2 * branches => e.copy_buffer_to_buffer(
                    b.buffer(stages[i - branches].0)?,
                    0,
                    b.buffer(stages[i - branches].1)?,
                    0,
                    PART,
                ),
                _ => {
                    for (i, &(_, head)) in stages.iter().enumerate() {
                        e.copy_buffer_to_buffer(
                            b.buffer(head)?,
                            0,
                            b.buffer(output)?,
                            i as u64 * PART,
                            PART,
                        );
                    }
                }
            }
            Ok(())
        })?;
        minimum = minimum.min(arena.arena().plan().allocated_bytes);
        q.submit([encoder.finish()]);
        let (tx, rx) = mpsc::sync_channel(1);
        dst.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        d.poll(wgpu::PollType::wait_indefinitely())?;
        rx.recv()??;
        for (i, v) in dst
            .slice(..)
            .get_mapped_range()?
            .chunks_exact(PART as usize)
            .enumerate()
        {
            assert!(
                v.iter().all(|&x| x == i as u8 + 1),
                "wrong branch {i} at frame {frame}"
            );
        }
        dst.unmap();
        if arena.settled() {
            break;
        }
    }
    println!(
        "RDG feedback backend={:?} branches={branches} supported={supported} initial={original} minimum={minimum} retained={} GPU_ns={:?} reverted={}",
        d.adapter_info().backend,
        arena.arena().plan().allocated_bytes,
        arena.medians_ns(),
        arena.reverted()
    );
    if trial.is_some() {
        crate::scene3d::xrs_profile::drain();
        assert!(arena.settled() && arena.medians_ns().iter().all(Option::is_some));
        assert!(arena.arena().plan().allocated_bytes <= count * (BLOCK + PART));
        println!(
            "schedule validated={} branches={branches}",
            arena.restored()
        );
        return Ok(());
    }
    if supported {
        assert_eq!(minimum, BLOCK + count * PART);
        assert!(arena.medians_ns().iter().all(Option::is_some));
        assert!(arena.settled());
        assert_eq!(
            arena.schedule(false)?.allocated_bytes,
            arena.arena().plan().allocated_bytes
        );
        assert!(arena.schedule(true)?.allocated_bytes <= original);

        // The first run supplied actual GPU timings. Recreate the graph on
        // the same device and recover just those costs from disk.
        crate::scene3d::xrs_profile::drain();
        let replay = |workload| -> Result<_, Box<dyn std::error::Error>> {
            let mut next = TimedArena::new(d, q, &graph, None)?;
            next.attach_cache(workload, cache()?);
            crate::scene3d::xrs_profile::drain();
            assert!(next.load_schedule());
            Ok(next)
        };
        let mut loaded = replay(branches)?;
        assert!(loaded.restored() && !loaded.settled());
        assert_eq!(loaded.arena().plan().passes, arena.arena().plan().passes);
        assert_eq!(loaded.history, arena.history);
        assert!(loaded.set_workload("changed").is_err());
        assert!(!replay(branches + 1)?.restored());
        let retained = usize::from(!arena.reverted());
        let span = arena.medians_ns()[retained].ok_or("missing accepted median")?;
        // Exercise both revalidation outcomes with deterministic windows.
        let inject = |next: &mut TimedArena, span| -> Result<(), String> {
            next.rows = (0..WINDOW)
                .map(|_| Row {
                    span,
                    times: vec![],
                })
                .collect();
            next.evaluate()
        };
        inject(&mut loaded, span)?;
        assert!(loaded.restored() && loaded.settled());
        let mut slow = replay(branches)?;
        inject(&mut slow, 1_000_000_000)?;
        assert!(!slow.restored() && !slow.settled());
        assert!(slow.history.is_none() && slow.warm);
        assert_eq!(slow.arena().plan().allocated_bytes, original);
    }
    Ok(())
}
#[test]
fn rdg_packs_wide_graphs_without_a_machine_word_limit() -> Result<(), String> {
    const N: usize = 192;
    const SIZE: u64 = 1 << 20;
    let mut graph = FrameGraph::default();
    let mut temp = Vec::new();
    for i in 0..N {
        let buffer = graph.resource(format!("branch {i}"), Kind::Buffer { bytes: SIZE }, false);
        graph.pass("produce", Pipe::Copy, [buffer.all(Access::CopyDst)], false);
        temp.push(buffer);
    }
    for (i, src) in temp.into_iter().enumerate() {
        let dst = graph.resource(format!("output {i}"), Kind::Buffer { bytes: 4 }, false);
        graph.pass(
            "consume",
            Pipe::Copy,
            [src.at(0..4, Access::CopySrc), dst.all(Access::CopyDst)],
            false,
        );
        graph.export(dst)?;
    }
    let limit = SIZE + N as u64 * 4;
    let plan = graph.compile_packed(false, Some(limit))?;
    assert_eq!(plan.baseline_bytes, (SIZE + 4) * N as u64);
    assert_eq!(plan.allocated_bytes, limit);
    assert!(plan.minimum_storage_proven());
    assert!(graph.compile_packed(false, Some(limit - 1)).is_err());
    for (i, pair) in plan.passes.chunks_exact(2).enumerate() {
        assert_eq!([pair[0].index, pair[1].index], [i, i + N]);
        assert!(pair[1].dependencies.contains(&i));
    }
    let guided = graph.compile_inner(false, true, Some((&[1; N * 2], limit)))?;
    assert_eq!(guided.allocated_bytes, limit);
    assert_eq!(guided.passes.len(), N * 2);
    Ok(())
}

#[test]
fn rdg_priorities_honor_both_sides_of_effects_in_a_sparse_graph() -> Result<(), String> {
    let mut graph = FrameGraph::default();
    let external = graph.resource("external", Kind::Token, true);
    let mut live = Vec::new();
    let mut edges = Vec::new();
    let mut times = Vec::new();
    for i in 0..768 {
        let imported = i == 385;
        let keep = i == 213;
        let id = graph.pass(
            "task",
            Pipe::Compute,
            imported.then(|| external.all(Access::Write)),
            keep,
        );
        edges.push(BTreeSet::new());
        times.push(1 + i as u64);
        if keep || imported || i % 3 != 0 {
            live.push(id);
        }
    }
    edges[767].insert(388);
    let order = graph
        .critical_order(&live, &edges, &times)
        .ok_or("missing priority order")?;
    for effect in [213, 385] {
        let pos = order
            .iter()
            .position(|&i| i == effect)
            .ok_or("missing boundary")?;
        assert!(order[..pos].iter().all(|&i| i < effect));
        assert!(order[pos + 1..].iter().all(|&i| i > effect));
    }
    let pos = order
        .iter()
        .position(|&i| i == 385)
        .ok_or("missing write")?;
    assert_eq!(&order[pos + 1..pos + 3], &[388, 767]);
    assert_eq!(order.len(), live.len());
    assert_eq!(
        order.iter().copied().collect::<BTreeSet<_>>(),
        live.into_iter().collect()
    );
    Ok(())
}
#[cfg(not(target_family = "wasm"))]
#[test]
#[ignore = "requires GPU timestamps for scene and UI passes"]
fn rdg_frame_queries_grow_and_recycle_across_view_and_ui() -> Result<(), Box<dyn std::error::Error>>
{
    use xrack_painter::renderer::timing;
    let mut renderer = crate::rdg::tests::renderer()?;
    let (d, q) = (renderer.device.clone(), renderer.queue.clone());
    if !d.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
        return Ok(());
    }
    let capture = crate::GpuPassCapture::default();
    let shader = d.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl("@compute @workgroup_size(1) fn main() {}".into()),
    });
    let pipeline = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &shader,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    let ui = d
        .create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 4,
                height: 4,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&Default::default());
    let paint = |encoder: &mut wgpu::CommandEncoder, name: &str| {
        drop(timing::render(
            encoder,
            &wgpu::RenderPassDescriptor {
                label: Some(name),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &ui,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::RED),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            },
        ));
    };
    let mut previous: Option<timing::Snapshot> = None;
    for (id, count) in [(1, 1024usize), (2, 3), (3, 512), (4, 1)] {
        renderer.viewport_gpu_timing.start_frame(Some(id));
        capture.sample(&mut renderer, id, 1);
        let timer = &mut renderer.viewport_gpu_timing;
        let mut encoder = d.create_command_encoder(&Default::default());
        {
            let _view = timer
                .tune_view(&d, &[], None)
                .ok_or("no scene timestamps")?;
            for i in 0..count {
                let name = format!("frame {id} pass {i}");
                let mut pass = crate::viewport_gpu_timing::compute_pass(
                    &mut encoder,
                    &wgpu::ComputePassDescriptor {
                        label: Some(&name),
                        timestamp_writes: None,
                    },
                );
                pass.set_pipeline(&pipeline);
                pass.dispatch_workgroups(1, 1, 1);
            }
        }
        if let Some(stale) = previous.take() {
            let _guard = stale.enter();
            paint(&mut encoder, "detached UI scope");
        }
        {
            let _ui = timer.ui_scope(&d);
            if id == 2 {
                previous = Some(timing::snapshot());
            }
            paint(&mut encoder, "current UI");
        }
        let mut commands = Some(encoder);
        timer.finish(&d, &mut commands);
        q.submit([commands.ok_or("missing commands")?.finish()]);
        d.poll(wgpu::PollType::wait_indefinitely())?;
        timer.poll(&d, &q);
        assert!(!timer.pending());
        let rows = capture.intervals(id);
        assert_eq!(rows.len(), count + 1);
        for (index, (domain, label, begin, end)) in rows.iter().take(count).enumerate() {
            assert_eq!(domain, "View 0");
            assert_eq!(label, &format!("frame {id} pass {index}"));
            assert!(end >= begin);
        }
        assert_eq!(rows[count].0, "UI");
        assert_eq!(rows[count].1, "current UI");
        println!(
            "frame queries {:?} frame={id} complete={}",
            d.adapter_info().backend,
            rows.len()
        );
    }
    assert_eq!(capture.intervals(1).len(), 1025);
    Ok(())
}

#[cfg(not(target_family = "wasm"))]
#[test]
#[ignore = "requires encoder timestamps"]
fn rdg_resolves_timestamp_pages_across_the_device_set_limit()
-> Result<(), Box<dyn std::error::Error>> {
    let renderer = crate::rdg::tests::renderer()?;
    let (d, q) = (&renderer.device, &renderer.queue);
    if !adaptive()
        || !d.features().contains(
            wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS | wgpu::Features::TIMESTAMP_QUERY,
        )
    {
        return Ok(());
    }
    const COUNT: usize = QueryPages::PAGE / 2 + 3;
    let mut graph = FrameGraph::default();
    let output = graph.resource("page check", Kind::Buffer { bytes: 4096 }, true);
    for _ in 0..COUNT {
        graph.pass("clear", Pipe::Copy, [output.all(Access::CopyDst)], false);
    }
    let mut timed = TimedArena::new(d, q, &graph, None)?;
    assert!(!timed.settled());
    let buffer = d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 4096,
        usage: wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    timed.import_buffer(output, &buffer)?;
    let mut encoder = d.create_command_encoder(&Default::default());
    timed.encode(&mut encoder, |_, bindings, enc| {
        enc.clear_buffer(bindings.buffer(output)?, 0, None);
        Ok(())
    })?;
    q.submit([encoder.finish()]);
    d.poll(wgpu::PollType::wait_indefinitely())?;
    let values = timed
        .pending
        .take()
        .ok_or("missing timestamp capture")?
        .recv()?
        .ok_or("query map failed")?;
    assert_eq!(timed.queries.as_ref().map(|q| q.page_count()), Some(2));
    assert_eq!(values.len(), 2 * COUNT);
    assert!(values.iter().all(|&x| x != 0));
    assert!(values.chunks_exact(2).all(|pair| pair[0] <= pair[1]));
    println!(
        "timestamps backend={:?} passes={COUNT} queries={} pages=2",
        d.adapter_info().backend,
        values.len()
    );
    Ok(())
}
