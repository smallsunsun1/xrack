use super::*;

#[test]
fn rdg_reflected_ranges_keep_disjoint_writers_and_reject_overflow() -> Result<(), String> {
    let module = ShaderInterface::wgsl(
        r#"
        @group(0) @binding(0) var<storage,read_write> dst:array<u32>;
        @compute @workgroup_size(1) fn write_head(){dst[0]=1u;}
        @compute @workgroup_size(1) fn write_tail(){dst[1]=2u;}
    "#,
    )?;
    let mut graph = FrameGraph::default();
    let dst = graph.resource("counts", Kind::Buffer { bytes: 8 }, false);
    for (name, range) in [("write_head", 0..4), ("write_tail", 4..8)] {
        graph.reflected_ranges(
            name,
            module.entry(name)?,
            |_| Some((dst, range.clone())),
            &[],
            false,
        )?;
    }
    graph.export(dst)?;
    let plan = graph.compile(false)?;
    assert_eq!(plan.passes.len(), 2);
    assert_eq!(plan.passes[0].barriers[0].range, 0..4);
    assert_eq!(plan.passes[1].barriers[0].range, 4..8);
    assert!(plan.passes[1].dependencies.is_empty());
    graph.reflected_ranges(
        "too large",
        module.entry("write_tail")?,
        |_| Some((dst, 4..12)),
        &[],
        true,
    )?;
    assert!(graph.compile(false).is_err());
    Ok(())
}

#[test]
fn rdg_attachment_validation_and_adjacent_barriers() -> Result<(), String> {
    let mut g = FrameGraph::default();
    let img = g.resource(
        "mips",
        Kind::Image {
            size: [32, 32],
            layers: 1,
            mips: 3,
            format: wgpu::TextureFormat::Rgba8Unorm,
        },
        false,
    );
    g.pass(
        "clear",
        Pipe::Copy,
        [img.at(0..1, Access::CopyDst), img.at(1..3, Access::CopyDst)],
        false,
    );
    g.pass("sample", Pipe::Graphics, [img.all(Access::Sample)], true);
    let plan = g.compile(false)?;
    for p in &plan.passes {
        assert_eq!(p.barriers.len(), 1);
        assert_eq!(p.barriers[0].range, 0..3);
    }
    let mut bad = FrameGraph::default();
    let color = bad.resource(
        "uninitialized",
        Kind::Image {
            size: [32, 32],
            layers: 1,
            mips: 1,
            format: wgpu::TextureFormat::Rgba8Unorm,
        },
        false,
    );
    bad.pass("load", Pipe::Graphics, [color.all(Access::ColorLoad)], true);
    assert!(bad.compile(false).is_err());
    let attachment = |samples| Kind::Attachment {
        size: [32, 32],
        format: wgpu::TextureFormat::Rgba8Unorm,
        samples,
    };
    let source = g.resource("samples", attachment(4), true);
    let wrong = g.resource("other", attachment(4), true);
    let target = g.resource("resolved", attachment(1), true);
    let p = g.pass(
        "draw",
        Pipe::Graphics,
        [source.all(Access::ColorLoad)],
        false,
    );
    assert!(g.resolve_color(p, source, wrong).is_err());
    g.resolve_color(p, source, target)?;
    assert_eq!(g.compile(false)?.passes.last().unwrap().barriers.len(), 2);
    Ok(())
}

#[cfg(not(target_family = "wasm"))]
#[test]
#[ignore = "requires GPU"]
fn rdg_sized_storage_reuse_keeps_shader_lengths() -> Result<(), Box<dyn std::error::Error>> {
    let renderer = pollster::block_on(crate::Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let (device, queue) = (&renderer.device, &renderer.queue);
    const SHADER: &str = r#"
        @group(0) @binding(0) var<storage,read> src:array<u32>;
        @group(0) @binding(1) var<storage,read_write> dst:array<u32>;
        @compute @workgroup_size(1) fn step() {
            dst[0]=src[0]+arrayLength(&dst);
        }
    "#;
    let interface = ShaderInterface::wgsl(SHADER)?;
    let entry = interface.entry("step")?;
    let mut g = FrameGraph::default();
    let src = g.resource("src", Kind::Buffer { bytes: 4 }, true);
    let output = g.resource("output", Kind::Buffer { bytes: 4 }, true);
    let large = g.storage_slice("large", 4096)?;
    let middle = g.storage_slice("middle", 256)?;
    let small = g.storage_slice("small", 1024)?;
    assert!(g.export(small).is_err());
    let resources = [src, large, middle, small, output];
    for i in 0..4 {
        g.reflected(
            format!("p{i}"),
            entry,
            |b| Some(resources[i + b.binding as usize]),
            &[],
            false,
        )?;
    }
    let mut arena = Arena::packed(device, &g, Some(4352))?;
    let plan = arena.plan().clone();
    assert!(plan.minimum_storage_proven());
    assert_eq!(
        plan.lifetime(large).unwrap().slot,
        plan.lifetime(small).unwrap().slot
    );
    assert_eq!(plan.allocated_bytes, 4352);
    let buffer = |usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 4,
            usage,
            mapped_at_creation: false,
        })
    };
    let storage = wgpu::BufferUsages::STORAGE;
    let input = buffer(storage | wgpu::BufferUsages::COPY_DST);
    queue.write_buffer(&input, 0, &7u32.to_ne_bytes());
    let dst = buffer(storage | wgpu::BufferUsages::COPY_SRC);
    let read = buffer(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ);
    arena.import_buffer(src, &input)?;
    arena.import_buffer(output, &dst)?;
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(SHADER.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        module: &shader,
        entry_point: Some("step"),
        layout: None,
        compilation_options: Default::default(),
        cache: None,
    });
    let layout = pipeline.get_bind_group_layout(0);
    let mut enc = device.create_command_encoder(&Default::default());
    arena.encode(&mut enc, |p, b, e| {
        if p.index == 2 {
            assert!(b.buffer(small).is_err());
        }
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(b.storage_binding(resources[p.index])?),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Buffer(
                        b.storage_binding(resources[p.index + 1])?,
                    ),
                },
            ],
        });
        let mut pass = e.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(1, 1, 1);
        Ok(())
    })?;
    enc.copy_buffer_to_buffer(&dst, 0, &read, 0, 4);
    queue.submit([enc.finish()]);
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    read.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    device.poll(wgpu::PollType::wait_indefinitely())?;
    rx.recv()??;
    let value = u32::from_ne_bytes(read.slice(..).get_mapped_range()?[..].try_into()?);
    assert_eq!(value, 7 + 1024 + 64 + 256 + 1);
    println!(
        "RDG arrayLength sum={value} allocated={} logical={}",
        plan.allocated_bytes, plan.logical_bytes
    );
    Ok(())
}
