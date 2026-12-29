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
    let x = g.pass("first", Pipe::Compute, [a.all(Access::StorageWrite)], false);
    let y = g.pass(
        "second",
        Pipe::Compute,
        [b.all(Access::StorageWrite)],
        false,
    );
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
    let producer = |pass, n, wgsl| ProducerSpec {
        pass,
        wgsl,
        groups: [n, 1, 1],
    };
    let specs = [
        producer(
            y,
            32,
            "@group(0) @binding(0) var<storage,read_write> v:array<u32>; @compute @workgroup_size(64) fn main(@builtin(global_invocation_id) i:vec3u){v[i.x]=i.x*3u+11u;}",
        ),
        producer(
            x,
            16,
            "@group(0) @binding(0) var<storage,read_write> v:array<u32>; @compute @workgroup_size(64) fn main(@builtin(global_invocation_id) i:vec3u){v[i.x]=i.x+7u;}",
        ),
    ];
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
    d.poll(wgpu::PollType::wait_indefinitely())?;
    let mut native = 0;
    for frame in 0..16 {
        let exec = if frame % 4 == 3 {
            &mut limited
        } else {
            &mut batch
        };
        let policy = if frame % 4 == 0 {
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
