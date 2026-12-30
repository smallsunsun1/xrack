use super::*;
#[test]
#[ignore = "requires GPU"]
fn rdg_two_private_producers_share_a_join() -> Result<(), Box<dyn std::error::Error>> {
    let (_device, lane) = pollster::block_on(crate::RenderDevice::request_with_compute(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let (d, q) = lane.gpu();
    let mut g = FrameGraph::default();
    let buf = |bytes| Kind::Buffer { bytes };
    let a = g.resource("a", buf(4096), false);
    let b = g.resource("b", buf(8192), false);
    let dst = g.resource("destination", buf(12288), true);
    let color = g.resource(
        "color",
        Kind::Image {
            size: [32, 32],
            format: wgpu::TextureFormat::Rgba8Unorm,
            mips: 1,
            layers: 1,
        },
        false,
    );
    let first_shader = "@group(0) @binding(0) var<storage,read_write> v:array<u32>; @compute @workgroup_size(64) fn main(@builtin(global_invocation_id) i:vec3u){v[i.x]=i.x+7u;}";
    g.storage_kernel("first", first_shader, &[a], [16, 1, 1])?;
    g.storage_kernel("second","@group(0) @binding(0) var<storage,read_write> v:array<u32>; @compute @workgroup_size(64) fn main(@builtin(global_invocation_id) i:vec3u){v[i.x]=i.x*3u+11u;}",&[b],[32,1,1])?;
    g.pass("prefix", Pipe::Graphics, [color.all(Access::Color)], true);
    g.pass(
        "join",
        Pipe::Copy,
        [
            a.all(Access::CopySrc),
            b.all(Access::CopySrc),
            dst.all(Access::CopyDst),
        ],
        true,
    );
    let scratch = g.resource("unused", buf(4096), false);
    g.storage_kernel("dead", first_shader, &[scratch], [16, 1, 1])?;
    let [x, y, _] = g.kernels().collect::<Vec<_>>()[..] else {
        return Err("expected three registered kernels".into());
    };
    let specs = [y, x];
    let output = d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 12288,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let prepare = |specs: &[ProducerSpec<'_>], budget| -> Result<OverlapArena, String> {
        let mut a = TimedArena::new(d, q, &g, None)?;
        a.import_buffer(dst, &output)?;
        a.into_producers(&lane, specs, budget)
    };
    assert!(prepare(&[specs[0], specs[0]], 12288).is_err());
    let mut batch = prepare(&specs, 12288)?;
    let mut limited = prepare(&specs, 12287)?;
    assert_eq!(batch.independent(), lane.independent());
    assert_eq!(limited.private_bytes(), 0);
    let automatic = |budget| {
        let mut scheduled = TimedArena::new(d, q, &g, None)?;
        scheduled.import_buffer(dst, &output)?;
        scheduled.into_automatic(&lane, budget)
    };
    let mut partial = automatic(4096)?;
    let mut serial = automatic(0)?;
    assert_eq!(
        serial.primary_kernels().collect::<Vec<_>>(),
        [x.pass, y.pass]
    );
    assert_eq!(serial.compute_candidates().count(), 0);
    if lane.independent() {
        assert_eq!(partial.compute_candidates().collect::<Vec<_>>(), [x.pass]);
        assert_eq!(partial.primary_kernels().collect::<Vec<_>>(), [y.pass]);
        assert_eq!(partial.private_bytes(), 4096);
    }
    d.poll(wgpu::PollType::wait_indefinitely())?;
    let mut native = 0;
    for frame in 0..24 {
        let exec = match frame % 6 {
            0 | 1 => &mut batch,
            2 => &mut limited,
            3 | 4 => &mut partial,
            _ => &mut serial,
        };
        let policy = if matches!(frame % 6, 0 | 4) {
            QueuePolicy::Serial
        } else {
            QueuePolicy::Overlap
        };
        let mut calls = 0;
        exec.submit(policy, |pass, bindings, e| {
            calls += 1;
            if pass.index == 2 {
                let view = bindings.texture(color)?.create_view(&Default::default());
                drop(e.begin_render_pass(&wgpu::RenderPassDescriptor {
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLUE),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                }));
            } else {
                assert_eq!(pass.index, 3);
                e.copy_buffer_to_buffer(bindings.buffer(a)?, 0, bindings.buffer(dst)?, 0, 4096);
                e.copy_buffer_to_buffer(bindings.buffer(b)?, 0, bindings.buffer(dst)?, 4096, 8192);
            }
            Ok(())
        })?;
        assert_eq!(calls, 2);
        assert_eq!(
            exec.used_independent(),
            policy == QueuePolicy::Overlap && exec.independent()
        );
        native += usize::from(exec.used_independent());
        let (tx, rx) = mpsc::sync_channel(1);
        output.slice(..).map_async(wgpu::MapMode::Read, move |v| {
            let _ = tx.send(v);
        });
        d.poll(wgpu::PollType::wait_indefinitely())?;
        rx.recv()??;
        for (i, word) in output
            .slice(..)
            .get_mapped_range()?
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
        {
            let i = i as u32;
            assert_eq!(
                u32::from_ne_bytes(*word),
                if i < 1024 { i + 7 } else { (i - 1024) * 3 + 11 }
            );
        }
        output.unmap();
        exec.poll();
    }
    println!(
        "batch native={native} private_bytes={} backend={:?}",
        batch.private_bytes(),
        d.adapter_info().backend
    );
    Ok(())
}

#[test]
#[ignore = "requires a graphics adapter and a GPU compute queue for overlap"]
fn rdg_in_place_transform_observes_current_frame_input() -> Result<(), Box<dyn std::error::Error>> {
    let (_, lane) = pollster::block_on(crate::RenderDevice::request_with_compute(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    exercise_transform(&lane, false, 4096)
}
#[test]
#[ignore = "requires GPU"]
fn rdg_snapshot_two_inputs_and_rebind_across_queues() -> Result<(), Box<dyn std::error::Error>> {
    let (_, lane) = pollster::block_on(crate::RenderDevice::request_with_compute(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    exercise_transform(&lane, true, 12287)?;
    exercise_transform(&lane, true, 12288)
}
fn exercise_transform(
    lane: &ComputeLane,
    multi: bool,
    limit: u64,
) -> Result<(), Box<dyn std::error::Error>> {
    let (d, q) = lane.gpu();
    let mut g = FrameGraph::default();
    let kind = Kind::Buffer { bytes: 4096 };
    let src = g.resource("frame data", kind, true);
    let dst = g.resource("readback", kind, true);
    let work = g.resource("transform", kind, false);
    let weights = g.resource("scale", kind, true);
    let target = if multi {
        g.resource("out", kind, false)
    } else {
        work
    };
    let color = g.resource(
        "independent color",
        Kind::Image {
            size: [32, 32],
            layers: 1,
            mips: 1,
            format: wgpu::TextureFormat::Rgba8Unorm,
        },
        false,
    );
    let upload = g.pass(
        "prepare",
        Pipe::Copy,
        [src.all(Access::CopySrc), work.all(Access::CopyDst)],
        false,
    );
    let transform = g.pass(
        "apply",
        Pipe::Compute,
        if multi {
            vec![
                work.all(Access::StorageRead),
                weights.all(Access::StorageRead),
                target.all(Access::StorageWrite),
            ]
        } else {
            vec![work.all(Access::StorageReadWrite)]
        },
        false,
    );
    let paint = g.pass("graphics", Pipe::Graphics, [color.all(Access::Color)], true);
    let read = g.pass(
        "present",
        Pipe::Copy,
        [target.all(Access::CopySrc), dst.all(Access::CopyDst)],
        true,
    );
    let buf = |usage| {
        d.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 4096,
            usage,
            mapped_at_creation: false,
        })
    };
    let source = buf(wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST);
    let result = buf(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ);
    let wgsl = "@group(0) @binding(0) var<storage,read_write> v:array<u32>; @compute @workgroup_size(64) fn main(@builtin(global_invocation_id) id:vec3u){let i=id.x;if i%3u!=1u {v[i]=v[i]*5u+11u;}}";
    let wgsl = if multi {
        "
        @group(0) @binding(2) var<storage,read> s:array<u32>;
        @group(0) @binding(0) var<storage,read_write> v:array<u32>;
        @group(0) @binding(1) var<storage,read> a:array<u32>;
        @compute @workgroup_size(64) fn main(@builtin(global_invocation_id) id:vec3u){
            let i=id.x;
            if i%3u!=1u{v[i]=a[i]*s[i]+11u;}
        }"
    } else {
        wgsl
    };
    let mut a = TimedArena::new(d, q, &g, None)?;
    a.import_buffer(src, &source)?;
    a.import_buffer(dst, &result)?;
    let mut exec = a.into_overlap(lane, transform, wgsl, [16, 1, 1], limit)?;
    let bytes = if multi { 12288 } else { 4096 };
    let eligible = lane.independent() && limit >= bytes;
    assert_eq!(exec.private_bytes(), if eligible { bytes } else { 0 });
    assert_eq!(exec.fork_after(), Some(upload));
    assert_eq!(exec.join_points().collect::<Vec<_>>(), [(read, 1)]);
    assert_eq!(exec.independent(), eligible);
    d.poll(wgpu::PollType::wait_indefinitely())?;
    let mut independent = 0;
    for frame in 0..10u32 {
        let values = (0..1024u32)
            .flat_map(|i| (i + frame * 10000).to_le_bytes())
            .collect::<Vec<_>>();
        q.write_buffer(&source, 0, &values);
        let policy = match frame % 3 {
            0 => QueuePolicy::Serial,
            1 => QueuePolicy::Overlap,
            _ => QueuePolicy::GraphicsFirst,
        };
        let factor = if multi { frame + 3 } else { 5 };
        if multi {
            let mut usage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
            if frame != 7 {
                usage |= wgpu::BufferUsages::COPY_SRC;
            }
            let scale = buf(usage);
            q.write_buffer(&scale, 0, &factor.to_le_bytes().repeat(1024));
            exec.import_buffer(weights, &scale)?;
        }
        let mut calls = Vec::new();
        exec.submit(policy, |p, b, e| {
            calls.push(p.index);
            if p.index == upload {
                e.copy_buffer_to_buffer(b.buffer(src)?, 0, b.buffer(work)?, 0, 4096);
            } else if p.index == paint {
                let view = b.texture(color)?.create_view(&Default::default());
                drop(e.begin_render_pass(&wgpu::RenderPassDescriptor {
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLUE),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                }));
            } else {
                e.copy_buffer_to_buffer(b.buffer(target)?, 0, b.buffer(dst)?, 0, 4096);
            }
            Ok(())
        })?;
        assert_eq!(calls, [upload, paint, read]);
        assert_eq!(
            exec.used_independent(),
            eligible && frame % 3 != 0 && !(multi && frame == 7),
            "fork frame {frame}"
        );
        independent += usize::from(exec.used_independent());
        let (tx, rx) = mpsc::channel();
        result.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        d.poll(wgpu::PollType::wait_indefinitely())?;
        rx.recv()??;
        for (i, word) in result
            .slice(..)
            .get_mapped_range()?
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
        {
            let v = i as u32 + frame * 10000;
            assert_eq!(
                u32::from_le_bytes(*word),
                if i % 3 == 1 {
                    if multi { 0 } else { v }
                } else {
                    v * factor + 11
                }
            );
        }
        result.unmap();
        exec.poll();
    }
    assert_eq!(
        independent,
        (6 - usize::from(multi)) * usize::from(eligible)
    );
    println!(
        "seeded {:?} multi={multi} staging={limit} independent={independent}",
        d.adapter_info().backend
    );
    Ok(())
}

#[test]
#[ignore = "requires GPU"]
fn rdg_delayed_producers_wait_at_their_own_consumers() -> Result<(), Box<dyn std::error::Error>> {
    let (_, lane) = pollster::block_on(crate::RenderDevice::request_with_compute(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let (d, q) = lane.gpu();
    let mut graph = FrameGraph::default();
    let a = graph.resource("early", Kind::Buffer { bytes: 4096 }, false);
    let b = graph.resource("late", Kind::Buffer { bytes: 4096 }, false);
    let out = graph.resource("readback", Kind::Buffer { bytes: 8192 }, true);
    let color = graph.resource(
        "prefix",
        Kind::Image {
            size: [64, 64],
            format: wgpu::TextureFormat::Rgba8Unorm,
            mips: 1,
            layers: 1,
        },
        false,
    );
    let prefix = graph.pass(
        "graphics before producers",
        Pipe::Graphics,
        [color.all(Access::Color)],
        true,
    );
    let y = graph.pass(
        "late producer",
        Pipe::Compute,
        [b.all(Access::StorageWrite)],
        false,
    );
    let x = graph.pass(
        "early producer",
        Pipe::Compute,
        [a.all(Access::StorageWrite)],
        false,
    );
    let first = graph.pass(
        "early join",
        Pipe::Copy,
        [a.all(Access::CopySrc), out.at(0..4096, Access::CopyDst)],
        true,
    );
    let middle = graph.pass(
        "independent middle",
        Pipe::Graphics,
        [color.all(Access::Color)],
        true,
    );
    let second = graph.pass(
        "late join",
        Pipe::Copy,
        [b.all(Access::CopySrc), out.at(4096..8192, Access::CopyDst)],
        true,
    );
    let specs = [
        ProducerSpec {
            pass: y,
            grid: Grid::Direct([16, 1, 1]),
            wgsl: "@group(0) @binding(0) var<storage,read_write> v:array<u32>; @compute @workgroup_size(64) fn main(@builtin(global_invocation_id) i:vec3u){if i.x%2u==0u {v[i.x]=i.x+9u;}}",
        },
        ProducerSpec {
            pass: x,
            grid: Grid::Direct([16, 1, 1]),
            wgsl: "@group(0) @binding(0) var<storage,read_write> v:array<u32>; @compute @workgroup_size(64) fn main(@builtin(global_invocation_id) i:vec3u){v[i.x]=i.x+3u;}",
        },
    ];
    let read = d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 8192,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut timed = TimedArena::new(d, q, &graph, None)?;
    timed.import_buffer(out, &read)?;
    let mut exec = timed.into_producers(&lane, &specs, 8192)?;
    assert_eq!(
        exec.join_points().collect::<Vec<_>>(),
        [(first, 1), (second, 1)]
    );
    assert_eq!(exec.independent(), lane.independent());
    d.poll(wgpu::PollType::wait_indefinitely())?;
    let mut independent = 0;
    for policy in [
        QueuePolicy::Serial,
        QueuePolicy::Overlap,
        QueuePolicy::Overlap,
    ] {
        let mut seen = Vec::new();
        exec.submit(policy, |pass, bindings, enc| {
            seen.push(pass.index);
            if pass.index == first || pass.index == second {
                let (id, offset) = if pass.index == first {
                    (a, 0)
                } else {
                    (b, 4096)
                };
                enc.copy_buffer_to_buffer(
                    bindings.buffer(id)?,
                    0,
                    bindings.buffer(out)?,
                    offset,
                    4096,
                );
            } else {
                let view = bindings.texture(color)?.create_view(&Default::default());
                drop(enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::RED),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                }));
            }
            Ok(())
        })?;
        assert_eq!(seen, [prefix, first, middle, second]);
        independent += usize::from(exec.used_independent());
        let (tx, rx) = mpsc::channel();
        read.slice(..).map_async(wgpu::MapMode::Read, move |v| {
            let _ = tx.send(v);
        });
        d.poll(wgpu::PollType::wait_indefinitely())?;
        rx.recv()??;
        for (i, w) in read
            .slice(..)
            .get_mapped_range()?
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
        {
            let j = i as u32;
            let expected = if j < 1024 {
                j + 3
            } else if j % 2 == 0 {
                j - 1024 + 9
            } else {
                0
            };
            assert_eq!(u32::from_ne_bytes(*w), expected);
        }
        read.unmap();
        exec.poll();
    }
    assert_eq!(independent, if lane.independent() { 2 } else { 0 });
    println!(
        "late queue {:?} independent={independent} waits={:?}",
        d.adapter_info().backend,
        exec.join_points().collect::<Vec<_>>()
    );
    Ok(())
}
