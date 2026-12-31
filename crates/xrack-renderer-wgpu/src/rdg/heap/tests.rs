use super::*;
#[test]
#[ignore = "requires a native graphics adapter"]
fn rdg_heap_cross_format_alias_split_and_readback() -> Result<(), Box<dyn std::error::Error>> {
    let renderer = crate::rdg::tests::renderer()?;
    let device = &renderer.device;
    let mut graph = FrameGraph::default();
    let mut ops = Vec::new();
    const STRIDE: u64 = 256 * 128 * 8;
    let output = graph.resource(
        "readback",
        Kind::Buffer {
            bytes: 3 * STRIDE + 4,
        },
        true,
    );
    for (i, format) in [
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureFormat::Rgba16Float,
        wgpu::TextureFormat::Bgra8Unorm,
    ]
    .into_iter()
    .enumerate()
    {
        let id = graph.resource(
            format!("transient {i}"),
            Kind::Image {
                size: [256, 128],
                mips: 1,
                layers: 1,
                format,
            },
            false,
        );
        graph.pass(
            format!("write {i}"),
            Pipe::Graphics,
            [id.all(Access::Color)],
            false,
        );
        ops.push((Some(id), i, true));
        let offset = i as u64 * STRIDE;
        graph.pass(
            format!("read {i}"),
            Pipe::Copy,
            [
                id.all(Access::CopySrc),
                output.at(offset..offset + STRIDE, Access::CopyDst),
            ],
            true,
        );
        ops.push((Some(id), i, false));
        if i == 0 {
            graph.pass(
                "unrelated work",
                Pipe::Copy,
                [output.at(3 * STRIDE..3 * STRIDE + 4, Access::CopyDst)],
                true,
            );
            ops.push((None, 0, false));
        }
    }
    assert!(HeapArena::new(device, &graph, Some(1)).is_err());
    let mut readbacks = vec![];
    for round in 0..3 {
        let read = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 3 * STRIDE + 4,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let colors = [wgpu::Color::RED, wgpu::Color::GREEN, wgpu::Color::BLUE];
        let commands = ops
            .iter()
            .map(|&(image, i, clear)| {
                if image.is_none() {
                    ImageCommand::ClearBuffer
                } else if clear {
                    ImageCommand::Clear(colors[(i + round) % 3])
                } else {
                    ImageCommand::Readback
                }
            })
            .collect::<Vec<_>>();
        let imports = [ImageInput::Buffer(output, &read)];
        if round == 0 {
            for args in [&[][..], &[imports[0], imports[0]]] {
                let (result, rejected) = crate::rdg::capture(|| {
                    renderer.submit_image_graph(&graph, args, &commands, None)
                });
                assert!(result.is_err());
                assert!(!rejected.events.iter().any(|e| e["type"] == "heap"));
            }
            assert!(
                renderer
                    .submit_image_graph(&graph, &imports, &commands[1..], None)
                    .is_err()
            );
        }
        let (submission, trace) =
            crate::rdg::capture(|| renderer.submit_image_graph(&graph, &imports, &commands, None));
        let (_, report) = submission?;
        println!(
            "placed {:?}: {} -> {} bytes, {} aliases, {} split",
            device.adapter_info().backend,
            report.unaliased_bytes,
            report.heap_bytes,
            report.switches.len(),
            report.switches.iter().filter(|s| s.split()).count()
        );
        if crate::RenderOptimizer::configured() != crate::RenderOptimizer::Native
            && cfg!(target_arch = "x86_64")
            && matches!(
                device.adapter_info().backend,
                wgpu::Backend::Vulkan | wgpu::Backend::Dx12
            )
        {
            assert_eq!(report.switches.len(), 2, "{report:?}");
            assert_eq!(report.switches.iter().filter(|s| s.split()).count(), 1);
            assert!(report.heap_bytes < report.unaliased_bytes);
            assert_eq!(report.total_bytes, report.heap_bytes);
        }
        assert!(trace.issues.is_empty(), "{:?}", trace.issues);
        assert!(
            trace
                .graphs
                .iter()
                .any(|(name, p)| name == "frame submissions" && p.passes.len() == commands.len())
        );
        assert!(trace.events.iter().any(|e| e["type"] == "heap"));
        if round == 0 {
            trace.save_test("heap")?;
        }
        readbacks.push(read);
    }
    for (round, read) in readbacks.iter().enumerate() {
        let (tx, rx) = std::sync::mpsc::channel();
        read.slice(..).map_async(wgpu::MapMode::Read, move |v| {
            let _ = tx.send(v);
        });
        device.poll(wgpu::PollType::wait_indefinitely())?;
        rx.recv()??;
        let bytes = read.slice(..).get_mapped_range()?;
        for i in 0..3 {
            let mut channel = (i + round) % 3;
            if i == 2 {
                channel = 2 - channel;
            }
            let mut color = vec![0; 4];
            color[channel] = 255;
            color[3] = 255;
            let expected = if i == 1 {
                color
                    .into_iter()
                    .flat_map(|v| if v == 0 { [0, 0] } else { [0, 60] })
                    .collect::<Vec<_>>()
            } else {
                color
            };
            let first = i * STRIDE as usize;
            let pixels = &bytes[first..first + 256 * 128 * expected.len()];
            assert!(
                pixels.chunks_exact(expected.len()).all(|p| p == expected),
                "round {round}, slot {i}: {:?} != {expected:?}",
                &pixels[..expected.len()]
            );
        }
        drop(bytes);
        read.unmap();
    }
    Ok(())
}

#[test]
#[ignore = "requires GPU"]
fn rdg_placed_fullscreen_reads_previous_output_without_alias_leaks()
-> Result<(), Box<dyn std::error::Error>> {
    let renderer = crate::rdg::tests::renderer()?;
    let (d, q) = (&renderer.device, &renderer.queue);
    let mut graph = FrameGraph::default();
    let kinds = [
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureFormat::Rgba16Float,
        wgpu::TextureFormat::Bgra8Unorm,
    ];
    let [a, b, c] = kinds.map(|format| {
        graph.resource(
            "color",
            Kind::Image {
                size: [64, 32],
                format,
                mips: 1,
                layers: 1,
            },
            false,
        )
    });
    let data = graph.resource("pixels", Kind::Buffer { bytes: 8192 }, true);
    graph.pass("red", Pipe::Graphics, [a.all(Access::Color)], false);
    graph.pass(
        "rotate",
        Pipe::Graphics,
        [a.all(Access::Sample), b.all(Access::Color)],
        false,
    );
    graph.pass(
        "again",
        Pipe::Graphics,
        [b.all(Access::Sample), c.all(Access::Color)],
        false,
    );
    graph.pass(
        "read",
        Pipe::Copy,
        [c.all(Access::CopySrc), data.all(Access::CopyDst)],
        true,
    );
    let first = rotate_channels(d, kinds[1]);
    let second = rotate_channels(d, kinds[2]);
    let out = d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 8192,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    for valid in [false, true] {
        let mut heap = HeapArena::new(d, &graph, None)?;
        heap.import_buffer(data, &out)?;
        let result = heap.submit_images(
            q,
            &[
                ImageCommand::Clear(wgpu::Color::RED),
                ImageCommand::Draw {
                    pipeline: &first,
                    images: &[(0, a)],
                    sampler: None,
                    clear: Some(wgpu::Color::TRANSPARENT),
                    depth_clear: None,
                },
                ImageCommand::Draw {
                    pipeline: &second,
                    images: &[(0, if valid { b } else { a })],
                    sampler: None,
                    clear: Some(wgpu::Color::TRANSPARENT),
                    depth_clear: None,
                },
                ImageCommand::Readback,
            ],
        );
        if !valid {
            assert!(result.is_err());
            continue;
        }
        result?;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    out.slice(..).map_async(wgpu::MapMode::Read, move |v| {
        let _ = tx.send(v);
    });
    d.poll(wgpu::PollType::wait_indefinitely())?;
    rx.recv()??;
    // RED -> GREEN -> BLUE. The final format stores B first.
    assert!(
        out.slice(..)
            .get_mapped_range()?
            .chunks_exact(4)
            .all(|p| p == [255, 0, 0, 255])
    );
    out.unmap();
    Ok(())
}
#[test]
#[ignore = "requires a native graphics adapter"]
fn rdg_heap_large_small_pair_and_large_preserve_independent_colors()
-> Result<(), Box<dyn std::error::Error>> {
    let renderer = crate::rdg::tests::renderer()?;
    let (d, q) = (&renderer.device, &renderer.queue);
    let mut g = FrameGraph::default();
    const LARGE: u64 = 512 * 256 * 4;
    let out = g.resource(
        "four images",
        Kind::Buffer {
            bytes: LARGE * 4 + 4,
        },
        true,
    );
    let [a, b, c, e] = [
        ([512, 256], wgpu::TextureFormat::Rgba8Unorm),
        ([256, 256], wgpu::TextureFormat::Rgba8Unorm),
        ([256, 256], wgpu::TextureFormat::Bgra8Unorm),
        ([256, 256], wgpu::TextureFormat::Rgba16Float),
    ]
    .map(|(size, format)| {
        g.resource(
            format!("image {size:?} {format:?}"),
            Kind::Image {
                size,
                format,
                mips: 1,
                layers: 1,
            },
            false,
        )
    });
    let mut commands = vec![];
    for (id, i, cmd) in [
        (a, 0, ImageCommand::Clear(wgpu::Color::RED)),
        (a, 0, ImageCommand::Readback),
        (out, 4, ImageCommand::ClearBuffer),
        (b, 1, ImageCommand::Clear(wgpu::Color::GREEN)),
        (c, 2, ImageCommand::Clear(wgpu::Color::BLUE)),
        (b, 1, ImageCommand::Readback),
        (c, 2, ImageCommand::Readback),
        (out, 4, ImageCommand::ClearBuffer),
        (e, 3, ImageCommand::Clear(wgpu::Color::RED)),
        (e, 3, ImageCommand::Readback),
    ] {
        let offset = i * LARGE;
        match &cmd {
            ImageCommand::Clear(_) => g.pass(
                format!("clear {i}"),
                Pipe::Graphics,
                [id.all(Access::Color)],
                false,
            ),
            ImageCommand::Readback => g.pass(
                format!("copy {i}"),
                Pipe::Copy,
                [
                    id.all(Access::CopySrc),
                    out.at(offset..offset + LARGE, Access::CopyDst),
                ],
                true,
            ),
            _ => g.pass(
                "independent",
                Pipe::Copy,
                [out.at(offset..offset + 4, Access::CopyDst)],
                true,
            ),
        };
        commands.push(cmd);
    }
    let mut arena = HeapArena::new(d, &g, None)?;
    let report = arena.report();
    println!(
        "spatial {:?} bytes={} heap={} slots={:?} switches={} split={}",
        d.adapter_info().backend,
        report.unaliased_bytes,
        report.heap_bytes,
        report
            .slots
            .iter()
            .map(|s| (s.heap, s.offset, s.bytes))
            .collect::<Vec<_>>(),
        report.switches.len(),
        report.switches.iter().filter(|e| e.split()).count()
    );
    if cfg!(target_arch = "x86_64")
        && matches!(
            d.adapter_info().backend,
            wgpu::Backend::Vulkan | wgpu::Backend::Dx12
        )
    {
        assert!(report.slots.iter().any(|s| s.offset != 0), "{report:?}");
        assert_eq!(report.slots.len(), 4);
        assert!(report.heap_bytes < report.unaliased_bytes);
        assert!(HeapArena::new(d, &g, Some(report.total_bytes - 1)).is_err());
        for x in &report.slots {
            for y in &report.slots {
                if x.slot != y.slot && x.heap == y.heap && x.first <= y.last && y.first <= x.last {
                    assert!(x.offset + x.bytes <= y.offset || y.offset + y.bytes <= x.offset);
                }
            }
        }
    }
    let read = d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: LARGE * 4 + 4,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    arena.import_buffer(out, &read)?;
    let (submit, capture) = crate::rdg::capture(|| arena.submit_images(q, &commands));
    submit?;
    assert!(capture.issues.is_empty(), "{:?}", capture.issues);
    capture.save_test("heap-offsets")?;
    let (tx, rx) = std::sync::mpsc::channel();
    read.slice(..).map_async(wgpu::MapMode::Read, move |v| {
        let _ = tx.send(v);
    });
    d.poll(wgpu::PollType::wait_indefinitely())?;
    rx.recv()??;
    let bytes = read.slice(..).get_mapped_range()?;
    for (i, pixel) in [
        &[255u8, 0, 0, 255][..],
        &[0, 255, 0, 255],
        &[255, 0, 0, 255],
        &[0, 60, 0, 0, 0, 0, 0, 60],
    ]
    .into_iter()
    .enumerate()
    {
        let first = i * LARGE as usize;
        let n = if matches!(i, 1 | 2) { LARGE / 2 } else { LARGE } as usize;
        assert!(
            bytes[first..first + n]
                .chunks_exact(pixel.len())
                .all(|p| p == pixel),
            "image {i}"
        );
    }
    drop(bytes);
    read.unmap();
    Ok(())
}
#[test]
#[ignore = "requires native MSAA and depth readback"]
fn rdg_heap_depth_msaa_and_resolve_reuse_disjoint_attachment_lifetimes()
-> Result<(), Box<dyn std::error::Error>> {
    let r = crate::rdg::tests::renderer()?;
    let (d, q) = (&r.device, &r.queue);
    use wgpu::TextureFormat::{Depth16Unorm, Depth32Float, Rgba8Unorm};
    const MIB: u64 = 1 << 20;
    let mut g = FrameGraph::default();
    let attachment = |n, format, samples| Kind::Attachment {
        size: [n, n],
        format,
        samples,
    };
    let z = g.resource("wide depth", attachment(1024, Depth32Float, 1), false);
    let color = g.resource("multisampled scene", attachment(512, Rgba8Unorm, 4), false);
    let resolved = g.resource("display", attachment(512, Rgba8Unorm, 1), false);
    let shadow = g.resource("compact depth", attachment(1024, Depth16Unorm, 1), false);
    let out = g.resource("readback", Kind::Buffer { bytes: 7 * MIB + 4 }, true);
    let old = g.resource(
        "prepass coverage",
        attachment(512, wgpu::TextureFormat::Bgra8Unorm, 1),
        false,
    );
    let depth = g.pass("depth", Pipe::Graphics, [z.all(Access::DepthWrite)], false);
    let prepass = g.pass("coverage", Pipe::Graphics, [old.all(Access::Color)], true);
    g.depends_on(prepass, depth)?;
    let retire = g.pass(
        "read main depth",
        Pipe::Copy,
        [z.all(Access::CopySrc), out.at(0..4 * MIB, Access::CopyDst)],
        true,
    );
    g.depends_on(retire, prepass)?;
    let gap = g.pass(
        "gap",
        Pipe::Copy,
        [out.at(7 * MIB..7 * MIB + 4, Access::CopyDst)],
        true,
    );
    let aa = g.pass("MSAA", Pipe::Graphics, [color.all(Access::Color)], false);
    g.depends_on(gap, retire)?;
    g.depends_on(aa, gap)?;
    g.resolve_color(aa, color, resolved)?;
    g.discard_after(aa, color)?;
    g.pass(
        "read resolve",
        Pipe::Copy,
        [
            resolved.all(Access::CopySrc),
            out.at(4 * MIB..5 * MIB, Access::CopyDst),
        ],
        true,
    );
    g.pass(
        "shadow",
        Pipe::Graphics,
        [shadow.all(Access::DepthWrite)],
        false,
    );
    g.pass(
        "read shadow",
        Pipe::Copy,
        [
            shadow.all(Access::CopySrc),
            out.at(5 * MIB..7 * MIB, Access::CopyDst),
        ],
        true,
    );
    let read = d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 7 * MIB + 4,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    for value in [f32::NAN, 0.25] {
        let mut heap = HeapArena::new(d, &g, None)?;
        let p = heap.report();
        println!(
            "depth-msaa {:?} bytes={} heap={} switches={} split={} slots={:?}",
            d.adapter_info().backend,
            p.unaliased_bytes,
            p.heap_bytes,
            p.switches.len(),
            p.switches.iter().filter(|e| e.split()).count(),
            p.slots
                .iter()
                .map(|s| (s.format, s.samples, s.bytes))
                .collect::<Vec<_>>()
        );
        if cfg!(target_arch = "x86_64")
            && matches!(
                d.adapter_info().backend,
                wgpu::Backend::Vulkan | wgpu::Backend::Dx12
            )
        {
            assert!(p.slots.iter().any(|s| s.samples == 4), "{p:?}");
            assert!(
                p.slots.iter().any(|s| s.format.is_depth_stencil_format()),
                "{p:?}"
            );
            assert!(
                p.slots
                    .iter()
                    .any(|s| s.samples == 1 && s.format == Rgba8Unorm && s.initialize == [0..1])
            );
            assert!(p.switches.iter().any(|s| s.split()));
        }
        heap.import_buffer(out, &read)?;
        let cmds = [
            ImageCommand::ClearDepth(value),
            ImageCommand::Clear(wgpu::Color::BLACK),
            ImageCommand::Readback,
            ImageCommand::ClearBuffer,
            ImageCommand::Clear(wgpu::Color::GREEN),
            ImageCommand::Readback,
            ImageCommand::ClearDepth(1.),
            ImageCommand::Readback,
        ];
        let (result, trace) = crate::rdg::capture(|| heap.submit_images(q, &cmds));
        if value.is_nan() {
            assert!(result.is_err());
            continue;
        }
        result?;
        assert!(trace.issues.is_empty(), "{:?}", trace.issues);
        trace.save_test("depth-msaa")?;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    read.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    d.poll(wgpu::PollType::wait_indefinitely())?;
    rx.recv()??;
    let bytes = read.slice(..).get_mapped_range()?;
    let n = MIB as usize;
    assert!(
        bytes[..4 * n]
            .chunks_exact(4)
            .all(|p| p == 0.25f32.to_le_bytes())
    );
    assert!(
        bytes[4 * n..5 * n]
            .chunks_exact(4)
            .all(|p| p == [0, 255, 0, 255])
    );
    assert!(bytes[5 * n..7 * n].iter().all(|&v| v == 255));
    drop(bytes);
    read.unmap();
    Ok(())
}
fn rotate_channels(d: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
    rotation_pipeline(d, format, None)
}

fn rotation_pipeline(
    d: &wgpu::Device,
    format: wgpu::TextureFormat,
    additive: Option<bool>,
) -> wgpu::RenderPipeline {
    let shader=d.create_shader_module(wgpu::ShaderModuleDescriptor{
        label:None,source:wgpu::ShaderSource::Wgsl(r#"
@group(0) @binding(0) var tex:texture_2d<f32>;
@vertex fn vs(@builtin(vertex_index) i:u32)->@builtin(position) vec4f{
let p=vec2f(f32((i<<1u)&2u),f32(i&2u));return vec4f(p*2.-1.,0.,1.);
}
@fragment fn fs(@builtin(position) p:vec4f)->@location(0) vec4f{return textureLoad(tex,vec2i(p.xy),0).brga;}
"#.into())});
    d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: additive.map(|_| wgpu::BlendState {
                    color: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::One,
                        dst_factor: wgpu::BlendFactor::One,
                        operation: wgpu::BlendOperation::Add,
                    },
                    alpha: wgpu::BlendComponent::REPLACE,
                }),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        depth_stencil: (additive == Some(true)).then_some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        primitive: Default::default(),
        multisample: wgpu::MultisampleState {
            count: if additive == Some(true) { 4 } else { 1 },
            ..Default::default()
        },
        multiview_mask: None,
        cache: None,
    })
}

#[test]
#[ignore = "requires native color and depth readback"]
fn rdg_heap_layer_mip_activation_sampling_and_readback() -> Result<(), Box<dyn std::error::Error>> {
    let r = crate::rdg::tests::renderer()?;
    let (d, q) = (&r.device, &r.queue);
    const STRIDE: u64 = 1280 * 131;
    const BYTES: u64 = 12 * STRIDE + 4;
    let image = |format| Kind::Image {
        size: [257, 131],
        mips: 3,
        layers: 2,
        format,
    };
    use wgpu::TextureFormat::{Depth32Float, Rgba8Unorm};
    let pipe = rotate_channels(d, Rgba8Unorm);
    let mut g = FrameGraph::default();
    let color = g.resource("layered color", image(Rgba8Unorm), false);
    let z = g.resource("layered depth", image(Depth32Float), false);
    let dst = g.resource("planes", Kind::Buffer { bytes: BYTES }, true);
    let input = [(0, color)];
    let mut ops = Vec::new();
    g.pass(
        "clear all color",
        Pipe::Graphics,
        [color.all(Access::Color)],
        false,
    );
    ops.push(ImageCommand::Clear(wgpu::Color::RED));
    g.pass(
        "layer one, mip one",
        Pipe::Graphics,
        [color.at(4..5, Access::Color)],
        false,
    );
    ops.push(ImageCommand::Clear(wgpu::Color::GREEN));
    g.pass(
        "sample layer one to zero",
        Pipe::Graphics,
        [
            color.at(4..5, Access::Sample),
            color.at(1..2, Access::Color),
        ],
        false,
    );
    ops.push(ImageCommand::Draw {
        pipeline: &pipe,
        images: &input,
        sampler: None,
        clear: Some(wgpu::Color::BLACK),
        depth_clear: None,
    });
    for (i, id) in [color, z].into_iter().enumerate() {
        if i == 1 {
            g.pass(
                "between owners",
                Pipe::Copy,
                [dst.at(12 * STRIDE..BYTES, Access::CopyDst)],
                true,
            );
            ops.push(ImageCommand::ClearBuffer);
            g.pass(
                "clear all depth",
                Pipe::Graphics,
                [z.all(Access::DepthWrite)],
                false,
            );
            ops.push(ImageCommand::ClearDepth(0.25));
            g.pass(
                "layer one, mip two",
                Pipe::Graphics,
                [z.at(5..6, Access::DepthWrite)],
                false,
            );
            ops.push(ImageCommand::ClearDepth(0.75));
        }
        for unit in 0..6 {
            let offset = (i as u64 * 6 + unit) * STRIDE;
            g.pass(
                "read one plane",
                Pipe::Copy,
                [
                    id.at(unit..unit + 1, Access::CopySrc),
                    dst.at(offset..offset + STRIDE, Access::CopyDst),
                ],
                true,
            );
            ops.push(ImageCommand::Readback);
        }
    }
    let read = d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: BYTES,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    // Both negative cases fail at recording time, before queue submission.
    for (task, index, range, message) in [
        (2, 0, 2..5, "partial array layers"),
        (3, 0, 0..2, "one mip"),
    ] {
        let mut bad = g.clone();
        bad.tasks[task].uses[index].range = range;
        let mut arena = HeapArena::new(d, &bad, None)?;
        arena.import_buffer(dst, &read)?;
        let error = arena.submit_images(q, &ops).unwrap_err();
        assert!(error.contains(message), "{error}");
    }
    let mut partial = FrameGraph::default();
    let temp = partial.resource("partial", image(Rgba8Unorm), false);
    partial.pass(
        "only one plane",
        Pipe::Graphics,
        [temp.at(1..2, Access::Color)],
        true,
    );
    assert_eq!(
        Image::gather(&partial, &partial.compile(false)?, d).len(),
        1
    );
    let mut arena = HeapArena::new(d, &g, None)?;
    let report = arena.report();
    println!(
        "layered {:?} {} -> {} bytes, {} aliases, {} split",
        d.adapter_info().backend,
        report.unaliased_bytes,
        report.heap_bytes,
        report.switches.len(),
        report.switches.iter().filter(|s| s.split()).count()
    );
    if cfg!(target_arch = "x86_64")
        && matches!(
            d.adapter_info().backend,
            wgpu::Backend::Vulkan | wgpu::Backend::Dx12
        )
    {
        assert_eq!(report.slots.len(), 2, "{report:?}");
        assert!(report.slots.iter().all(|s| s.mips == 3 && s.layers == 2));
        assert!(report.heap_bytes < report.unaliased_bytes);
        assert_eq!(report.switches.len(), 1);
        assert!(report.switches[0].split());
    }
    arena.import_buffer(dst, &read)?;
    let (submit, capture) = crate::rdg::capture(|| arena.submit_images(q, &ops));
    submit?;
    assert!(capture.issues.is_empty(), "{:?}", capture.issues);
    let (_, frame) = capture
        .graphs
        .iter()
        .find(|(scope, _)| scope == "frame attachments")
        .ok_or("missing traced planes")?;
    let draw = frame
        .passes
        .iter()
        .find(|p| p.name == "sample layer one to zero")
        .ok_or("missing sample")?;
    let source = draw
        .uses
        .iter()
        .find(|u| u.access == Access::Sample)
        .ok_or("missing sample input")?;
    let target = draw
        .uses
        .iter()
        .find(|u| u.access == Access::Color)
        .ok_or("missing sample target")?;
    assert_eq!(source.resource, target.resource);
    assert_eq!(source.range, 4..5);
    assert_eq!(target.range, 1..2);
    assert!(
        draw.dependencies
            .iter()
            .any(|&p| frame.passes[p].name == "layer one, mip one")
    );
    capture.save_test("heap-layers")?;
    let (tx, rx) = std::sync::mpsc::channel();
    read.slice(..).map_async(wgpu::MapMode::Read, move |v| {
        let _ = tx.send(v);
    });
    d.poll(wgpu::PollType::wait_indefinitely())?;
    rx.recv()??;
    let bytes = read.slice(..).get_mapped_range()?;
    for i in 0..12 {
        let expected = match i {
            1 => [0, 0, 255, 255],
            4 => [0, 255, 0, 255],
            0..=5 => [255, 0, 0, 255],
            11 => 0.75f32.to_le_bytes(),
            _ => 0.25f32.to_le_bytes(),
        };
        let row = (257usize >> (i % 3)) * 4;
        for y in 0..(131 >> (i % 3)) {
            let start = i * STRIDE as usize + y * row.next_multiple_of(256);
            assert!(
                bytes[start..start + row]
                    .chunks_exact(4)
                    .all(|p| p == expected),
                "plane {i}, row {y}"
            );
        }
    }
    drop(bytes);
    read.unmap();
    Ok(())
}
#[test]
#[ignore = "requires layered raster and MSAA readback"]
fn rdg_heap_auto_merges_loaded_targets_up_to_resolve_and_explicit_cuts()
-> Result<(), Box<dyn std::error::Error>> {
    let r = crate::rdg::tests::renderer()?;
    let (d, q) = (&r.device, &r.queue);
    use wgpu::TextureFormat::{Depth16Unorm, Depth32Float, Rgba8Unorm};
    for multisample in [false, true] {
        let mut g = FrameGraph::default();
        let image = Kind::Image {
            size: [64, 32],
            mips: 1,
            layers: 1,
            format: Rgba8Unorm,
        };
        let a = g.resource("source red", image, false);
        let b = g.resource("source green", image, false);
        let target = |format, samples| Kind::Attachment {
            size: [64, 32],
            format,
            samples,
        };
        let color = g.resource(
            "light",
            target(Rgba8Unorm, if multisample { 4 } else { 1 }),
            false,
        );
        let z = g.resource("z", target(Depth32Float, 4), false);
        let output = if multisample {
            g.resource("resolved", target(Rgba8Unorm, 1), false)
        } else {
            color
        };
        let readback = g.resource("read", Kind::Buffer { bytes: 8192 }, true);
        let later = g.resource("new owner", target(Depth16Unorm, 1), false);
        let pipe = rotation_pipeline(d, Rgba8Unorm, Some(multisample));
        let first = [(0, a)];
        let second = [(0, b)];
        let mut commands = vec![
            ImageCommand::Clear(wgpu::Color::RED),
            ImageCommand::Clear(wgpu::Color::GREEN),
        ];
        g.pass("red", Pipe::Graphics, [a.all(Access::Color)], true);
        g.pass("green", Pipe::Graphics, [b.all(Access::Color)], true);
        let mut draws = Vec::new();
        if !multisample {
            draws.push(g.pass("base", Pipe::Graphics, [color.all(Access::Color)], false));
            commands.push(ImageCommand::Clear(wgpu::Color::RED));
        }
        for (i, inputs) in [&first, &second].into_iter().enumerate() {
            let initial = multisample && i == 0;
            let mut uses = vec![
                inputs[0].1.all(Access::Sample),
                color.all(if initial {
                    Access::Color
                } else {
                    Access::ColorLoad
                }),
            ];
            if multisample {
                uses.push(z.all(if initial {
                    Access::DepthWrite
                } else {
                    Access::DepthLoad
                }));
            }
            draws.push(g.pass(format!("light {i}"), Pipe::Graphics, uses, false));
            commands.push(ImageCommand::Draw {
                pipeline: &pipe,
                images: inputs,
                sampler: None,
                clear: initial.then_some(wgpu::Color::RED),
                depth_clear: initial.then_some(0.5),
            });
        }
        if multisample {
            let last = *draws.last().ok_or("no draw")?;
            g.resolve_color(last, color, output)?;
            g.discard_after(last, color)?;
            g.discard_after(last, z)?;
        }
        g.pass(
            "copy",
            Pipe::Copy,
            [output.all(Access::CopySrc), readback.all(Access::CopyDst)],
            true,
        );
        commands.push(ImageCommand::Readback);
        g.pass(
            "change owner",
            Pipe::Graphics,
            [later.all(Access::DepthWrite)],
            true,
        );
        commands.push(ImageCommand::ClearDepth(0.5));
        let read = d.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 8192,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        for split in [true, false] {
            let mut arena = HeapArena::new(d, &g, None)?;
            assert!(arena.cut_before(usize::MAX).is_err());
            for change in &arena.report().switches {
                assert!(change.last_use <= change.release && change.release < change.acquire);
                let end = &arena.plan().passes[change.release];
                // Releases must not straddle a later owner's activation.
                assert!(
                    arena
                        .report()
                        .switches
                        .iter()
                        .all(|next| next.previous != change.previous
                            || change.release < next.acquire)
                );
                if change.last_use < change.release {
                    assert_eq!(end.name, "light 1");
                }
            }
            if split {
                for &index in &draws[1..] {
                    arena.cut_before(index)?;
                }
            }
            arena.import_buffer(readback, &read)?;
            let (result, trace) = crate::rdg::capture(|| arena.submit_images(q, &commands));
            result?;
            assert!(trace.issues.is_empty(), "{:?}", trace.issues);
            let (_, frame) = trace
                .graphs
                .iter()
                .find(|(n, _)| n == "frame attachments")
                .ok_or("missing frame graph")?;
            let count = frame
                .passes
                .iter()
                .filter(|p| p.name == "base" || p.name.starts_with("light "))
                .count();
            if !split {
                trace.save_test(if multisample {
                    "heap-merged-msaa"
                } else {
                    "heap-merged"
                })?;
            }
            let expected = if split { draws.len() } else { 1 };
            println!(
                "heap draws msaa={multisample} split={split} logical={} physical={count}",
                draws.len()
            );
            assert_eq!(count, expected, "{:?}", trace.events);
            assert_eq!(
                trace.events.iter().any(|e| e["type"] == "batch"
                    && e["logical"] == draws.len()
                    && e["physical"] == 1),
                !split
            );
            let (tx, rx) = std::sync::mpsc::channel();
            read.slice(..).map_async(wgpu::MapMode::Read, move |v| {
                let _ = tx.send(v);
            });
            d.poll(wgpu::PollType::wait_indefinitely())?;
            rx.recv()??;
            let bytes = read.slice(..).get_mapped_range()?;
            // The red clear plus additive green and blue draws must give white.
            assert!(bytes.iter().all(|&n| n == 255), "{:?}", &bytes[..4]);
            drop(bytes);
            read.unmap();
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires a native graphics adapter"]
fn rdg_heap_partial_plane_and_sparse_storage_activation_replay() -> Result<(), String> {
    let renderer = super::super::tests::renderer()?;
    let mut graph = FrameGraph::default();
    let image = |format, layers, mips| Kind::Image {
        size: [256, 256],
        format,
        layers,
        mips,
    };
    let old = graph.resource(
        "prior frame image",
        image(wgpu::TextureFormat::Rgba16Float, 1, 1),
        false,
    );
    let partial = graph.resource(
        "one uploaded mip",
        image(wgpu::TextureFormat::Rgba8Unorm, 2, 3),
        false,
    );
    let sparse = graph.resource(
        "sparse store",
        image(wgpu::TextureFormat::R32Uint, 1, 1),
        false,
    );
    graph.upload_image("old", old.plane(0, 0), vec![0xc5; 256 * 256 * 8])?;
    let previous = graph.read_image("retire", old.plane(0, 0))?;
    let next = graph.upload_image(
        "replace mip",
        partial.plane(1, 1),
        [25, 52, 11, 88].repeat(128 * 128),
    )?;
    graph.depends_on(next, previous)?;
    let mip = graph.read_image("check selected mip", partial.plane(1, 1))?;
    let shader = "@group(0) @binding(0) var dst:texture_storage_2d<r32uint,write>;
        @compute @workgroup_size(1) fn mark(){textureStore(dst,vec2i(7,8),vec4u(41));}";
    let fill = graph.dispatch_shader(
        "single store",
        shader,
        "mark",
        &[(0, 0, ShaderInput::Resource(sparse))],
        Grid::Direct([1; 3]),
    )?;
    graph.depends_on(fill, mip)?;
    let pixel = graph.read_image("check storage", sparse.plane(0, 0))?;
    let mut exec = renderer.prepare_graph(&graph, GraphBudget::with_compute(0))?;
    let report = exec.heap_report();
    if cfg!(target_arch = "x86_64")
        && crate::RenderOptimizer::configured() != crate::RenderOptimizer::Native
        && matches!(
            renderer.device.adapter_info().backend,
            wgpu::Backend::Vulkan | wgpu::Backend::Dx12
        )
    {
        assert_eq!(report.slots.len(), 3, "{report:?}");
        assert_eq!(report.switches.len(), 2);
        assert!(
            report
                .slots
                .iter()
                .any(|s| s.layers == 2 && s.initialize == [0..4, 5..6])
        );
        assert!(
            report
                .slots
                .iter()
                .any(|s| s.format == wgpu::TextureFormat::R32Uint && s.initialize == [0..1])
        );
        assert!(report.heap_bytes < report.unaliased_bytes);
        println!(
            "placed images {:?} bytes={} heap={} switches={}",
            renderer.device.adapter_info().backend,
            report.unaliased_bytes,
            report.heap_bytes,
            report.switches.len()
        );
    }
    for i in 0..3 {
        let (submitted, trace) = capture(|| exec.submit_managed(QueuePolicy::Serial));
        submitted?;
        let bytes = exec.take_readback().ok_or("no alias output")?.wait()?;
        assert!(bytes[&previous].iter().all(|x| *x == 0xc5));
        assert!(bytes[&mip].chunks_exact(4).all(|v| v == [25, 52, 11, 88]));
        for (i, v) in bytes[&pixel].chunks_exact(4).enumerate() {
            let expected = if i == 8 * 256 + 7 { 41u32 } else { 0u32 };
            assert_eq!(v, expected.to_ne_bytes(), "stale image data at {i}");
        }
        if i == 1 {
            trace.save_test("heap-activation")?;
        }
    }
    Ok(())
}
