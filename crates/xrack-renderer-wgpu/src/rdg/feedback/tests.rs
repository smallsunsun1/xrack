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
    let renderer = pollster::block_on(crate::Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let (d, q) = (&renderer.device, &renderer.queue);
    const BLOCK: u64 = 2 * 1024 * 1024;
    const PART: u64 = 256 * 1024;
    let mut graph = FrameGraph::default();
    let buf = |bytes| Kind::Buffer { bytes };
    let source = graph.resource("upload", buf(4 * BLOCK), true);
    let output = graph.resource("readback", buf(4 * PART), true);
    let mut stages = Vec::new();
    for i in 0..4 {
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
        4 * BLOCK,
        wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
    );
    let dst = buffer(
        4 * PART,
        wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
    );
    for i in 0..4 {
        q.write_buffer(&src, i * BLOCK, &vec![i as u8 + 1; PART as usize]);
    }
    assert!(TimedArena::new(d, q, &graph, Some(BLOCK + 4 * PART - 1)).is_err());
    let mut arena = TimedArena::new(d, q, &graph, None)?;
    let supported = !arena.settled();
    arena.import_buffer(source, &src)?;
    arena.import_buffer(output, &dst)?;
    let original = arena.arena().plan().allocated_bytes;
    let mut minimum = original;
    for frame in 0..32 {
        let mut encoder = d.create_command_encoder(&Default::default());
        arena.encode(&mut encoder, |p, b, e| {
            match p.index {
                i @ 0..=3 => e.copy_buffer_to_buffer(
                    b.buffer(source)?,
                    i as u64 * BLOCK,
                    b.buffer(stages[i].0)?,
                    0,
                    BLOCK,
                ),
                i @ 4..=7 => e.copy_buffer_to_buffer(
                    b.buffer(stages[i - 4].0)?,
                    0,
                    b.buffer(stages[i - 4].1)?,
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
        "RDG feedback backend={:?} supported={supported} initial={original} minimum={minimum} retained={} GPU_ns={:?} reverted={}",
        d.adapter_info().backend,
        arena.arena().plan().allocated_bytes,
        arena.medians_ns(),
        arena.reverted()
    );
    if supported {
        assert_eq!(minimum, BLOCK + 4 * PART);
        assert!(arena.medians_ns().iter().all(Option::is_some));
        assert!(arena.settled());
        assert_eq!(
            arena.schedule(false)?.allocated_bytes,
            arena.arena().plan().allocated_bytes
        );
        assert!(arena.schedule(true)?.allocated_bytes <= original);
    }
    Ok(())
}
