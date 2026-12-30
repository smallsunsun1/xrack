use super::*;

const RIGHT: &str = "fn filter_pixel(p:vec2u)->vec4f{return load_pixel(vec2i(p)+vec2i(1,0));}";
const DOWN: &str = "fn filter_pixel(p:vec2u)->vec4f{return load_pixel(vec2i(p)+vec2i(0,1));}";
const W: u32 = 35;
const H: u32 = 17;
const PLANE: u64 = 3;
fn image(format: wgpu::TextureFormat) -> Kind {
    Kind::Image {
        size: [2 * W, 2 * H],
        mips: 2,
        layers: 2,
        format,
    }
}
struct Example {
    graph: FrameGraph,
    input: Resource,
    temporary: Resource,
    result: Resource,
    graphics: Resource,
    dst: Resource,
    stride: u32,
}

fn chain(format: wgpu::TextureFormat) -> Result<Example, String> {
    let mut graph = FrameGraph::default();
    let input = graph.resource("source", image(format), true);
    let mut source = input;
    let mut colors = Vec::new();
    let color = if format == wgpu::TextureFormat::Depth32Float {
        wgpu::TextureFormat::R32Float
    } else {
        format
    };
    for (name, wgsl) in [("horizontal", RIGHT), ("vertical", DOWN)] {
        let mut part = FrameGraph::default();
        let src_format = if source == input { format } else { color };
        let tex = part.resource("pixels", image(src_format), true);
        let result = part.resource("filtered", image(color), false);
        part.image_filter("translate", tex.plane(1, 1), result.plane(1, 1), wgsl)?;
        part.export(result)?;
        let region = graph.link(name, &part, &[(tex, source)])?;
        source = region.resource(result)?;
        colors.push(source);
    }
    let graphics = graph.resource(
        "color",
        Kind::Attachment {
            size: [32, 32],
            format: wgpu::TextureFormat::Rgba8Unorm,
            samples: 1,
        },
        false,
    );
    for _ in 0..2 {
        graph.pass(
            "independent",
            Pipe::Graphics,
            [graphics.all(Access::Color)],
            true,
        );
    }
    let stride = if format == wgpu::TextureFormat::Rgba16Float {
        512
    } else {
        256
    };
    let dst = graph.resource(
        "readback",
        Kind::Buffer {
            bytes: u64::from(stride * H),
        },
        true,
    );
    graph.pass(
        "readback",
        Pipe::Copy,
        [
            source.at(PLANE..PLANE + 1, Access::CopySrc),
            dst.all(Access::CopyDst),
        ],
        true,
    );
    Ok(Example {
        graph,
        input,
        temporary: colors[0],
        result: source,
        graphics,
        dst,
        stride,
    })
}

#[test]
fn rdg_filter_link_preserves_observable_versions_and_subresources() -> Result<(), String> {
    use wgpu::TextureFormat as T;
    let Example {
        graph, temporary, ..
    } = chain(T::Rgba8Unorm)?;
    assert_eq!(graph.compile(false)?.passes.len(), 9);
    let mut linked = graph.clone();
    assert_eq!(linked.apply_row_plan()?, 1);
    let plan = linked.compile(false)?;
    assert_eq!(plan.passes.len(), 7);
    assert!(plan.lifetime(temporary).is_none());
    assert_eq!(plan.culled.iter().map(|x| x.0).collect::<Vec<_>>(), [2, 3]);
    let mut pinned = graph.clone();
    pinned.dedicate(temporary)?;
    assert_eq!(pinned.apply_row_plan()?, 0);
    assert_eq!(pinned.compile(false)?.passes.len(), 9);
    let mut retained = graph.clone();
    retained.export(temporary)?;
    assert_eq!(retained.apply_row_plan()?, 0);
    let mut explicit = graph.clone();
    explicit.depends_on(3, 2)?;
    assert_eq!(explicit.apply_row_plan()?, 0);
    let mut retained_write = graph.clone();
    retained_write.tasks[2].keep = true;
    assert_eq!(retained_write.apply_row_plan()?, 0);
    let mut fanout = graph.clone();
    fanout.pass(
        "inspect",
        Pipe::Copy,
        [temporary.at(PLANE..PLANE + 1, Access::CopySrc)],
        true,
    );
    assert_eq!(fanout.apply_row_plan()?, 1);
    assert!(fanout.compile(false)?.lifetime(temporary).is_some());
    let mut other_layer = graph.clone();
    other_layer.pass(
        "other layer",
        Pipe::Graphics,
        [temporary.at(0..1, Access::Color)],
        true,
    );
    other_layer.tasks[3..].rotate_right(1);
    assert_eq!(other_layer.apply_row_plan()?, 1);
    let mut stale = graph.clone();
    let rows = stale.tasks[2].uses[0].resource;
    stale.pass(
        "overwrite rows",
        Pipe::Copy,
        [rows.all(Access::CopyDst)],
        true,
    );
    stale.tasks[3..].rotate_right(1);
    assert_eq!(stale.apply_row_plan()?, 0);
    let mut changed = graph.clone();
    changed.tasks[3].uses[0].range = 1..2;
    assert_eq!(changed.apply_row_plan()?, 0);
    assert!(changed.compile(false).is_err());
    let mut overwritten = FrameGraph::default();
    let a = overwritten.resource("input", image(T::Rgba8Unorm), true);
    let b = overwritten.resource("temp", image(T::Rgba8Unorm), false);
    let c = overwritten.resource("output", image(T::Rgba8Unorm), true);
    overwritten.image_filter("first", a.plane(0, 0), b.plane(0, 0), RIGHT)?;
    overwritten.pass("replace", Pipe::Graphics, [b.at(0..1, Access::Color)], true);
    overwritten.image_filter("second", b.plane(0, 0), c.plane(0, 0), DOWN)?;
    assert_eq!(overwritten.apply_row_plan()?, 0);
    let plan = overwritten.compile(false)?;
    assert!(plan.passes.iter().any(|p| p.name == "replace"));
    assert!(!plan.passes.iter().any(|p| p.name == "first"));
    Ok(())
}

#[test]
fn rdg_image_filter_rejects_invalid_planes_and_shader_without_partial_declarations()
-> Result<(), String> {
    use wgpu::TextureFormat as T;
    let mut g = FrameGraph::default();
    let a = g.resource("input", image(T::Rgba8Unorm), true);
    let b = g.resource("output", image(T::Rgba8Unorm), false);
    let z = g.resource("depth", image(T::Depth32Float), false);
    let srgb = g.resource("srgb", image(T::Rgba8UnormSrgb), false);
    let count = g.resources.len();
    for (src, dst, code) in [
        (a.plane(2, 0), b.plane(0, 0), RIGHT),
        (a.plane(0, 0), b.plane(1, 2), RIGHT),
        (a.plane(0, 0), z.plane(0, 0), RIGHT),
        (a.plane(0, 0), srgb.plane(0, 0), RIGHT),
        (a.plane(0, 0), b.plane(0, 0), "invalid"),
    ] {
        assert!(g.image_filter("bad", src, dst, code).is_err());
        assert!(g.tasks.is_empty());
        assert_eq!(g.resources.len(), count);
    }
    Ok(())
}

fn pixel(format: wgpu::TextureFormat, x: u32, y: u32, frame: u32) -> [u8; 8] {
    if x >= W || y >= H {
        return [0; 8];
    }
    let v = x + 53 * y + 119 * frame;
    let mut bytes = [0; 8];
    use wgpu::TextureFormat as T;
    match format {
        T::Depth32Float => bytes[..4].copy_from_slice(&depth(frame).to_le_bytes()),
        T::R32Float => bytes[..4].copy_from_slice(&(v as f32 + 0.25).to_le_bytes()),
        T::Rgba16Float | T::Rg16Float => {
            for (channel, c) in bytes.chunks_exact_mut(2).enumerate() {
                c.copy_from_slice(
                    &(0x3c00u16 | ((v + 97 * channel as u32) as u16 & 1023)).to_le_bytes(),
                );
            }
        }
        _ => bytes[..4].copy_from_slice(&v.wrapping_mul(0x12d677ab).to_le_bytes()),
    }
    bytes
}

fn depth(frame: u32) -> f32 {
    (frame + 1) as f32 / 16.0
}

// WebGPU supports reading depth into a buffer but disallows initializing
// Depth32Float through write_texture. Clear only the selected subresource.
fn write_depth(d: &wgpu::Device, q: &wgpu::Queue, t: &wgpu::Texture, frame: u32) {
    let view = t.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2),
        aspect: wgpu::TextureAspect::DepthOnly,
        base_mip_level: 1,
        mip_level_count: Some(1),
        base_array_layer: 1,
        array_layer_count: Some(1),
        ..Default::default()
    });
    let mut e = d.create_command_encoder(&Default::default());
    drop(e.begin_render_pass(&wgpu::RenderPassDescriptor {
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: &view,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(depth(frame)),
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        ..Default::default()
    }));
    q.submit([e.finish()]);
}

#[test]
#[ignore = "requires a GPU with texture readback"]
fn rdg_image_filters_cross_queues_and_preserve_odd_layer_rows()
-> Result<(), Box<dyn std::error::Error>> {
    let (_device, lane) = pollster::block_on(crate::RenderDevice::request_with_compute(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let (d, q) = lane.gpu();
    use wgpu::TextureFormat as T;
    for format in [
        T::Rgba8Unorm,
        T::Bgra8Unorm,
        T::Rg16Float,
        T::Rgba16Float,
        T::R32Float,
        T::Depth32Float,
    ] {
        let Example {
            graph,
            input,
            temporary,
            result,
            graphics,
            dst,
            stride,
        } = chain(format)?;
        let bpp = if format == T::Rgba16Float { 8 } else { 4 };
        let bytes = u64::from(stride * H);
        let data = d.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: bytes,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let inputs = [0, 1].map(|_| {
            d.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width: 2 * W,
                    height: 2 * H,
                    depth_or_array_layers: 2,
                },
                dimension: wgpu::TextureDimension::D2,
                mip_level_count: 2,
                sample_count: 1,
                format,
                usage: wgpu::TextureUsages::COPY_SRC
                    | if format == T::Depth32Float {
                        wgpu::TextureUsages::RENDER_ATTACHMENT
                    } else {
                        wgpu::TextureUsages::COPY_DST
                    },
                view_formats: &[],
            })
        });
        let mut a = TimedArena::new(d, q, &graph, None)?;
        a.import_buffer(dst, &data)?;
        let mut exec = a.into_automatic(&lane, 2 * bytes)?;
        assert!(exec.arena().plan().lifetime(temporary).is_none());
        assert_eq!(exec.transfers.len(), 2);
        if lane.independent() {
            assert!(exec.independent());
            assert_eq!(exec.region.image_sources.len(), 1);
            assert_eq!(exec.region.logical_bytes, 3 * bytes);
            assert_eq!(exec.private_bytes(), 2 * bytes);
            assert_eq!(exec.compute_candidates().count(), 2);
            assert_eq!(exec.transfer_bytes(), (bytes, 0));
        }
        d.poll(wgpu::PollType::wait_indefinitely())?;
        let mut native = 0;
        for frame in 0..9 {
            let texture = &inputs[frame as usize % 2];
            let size = wgpu::Extent3d {
                width: W,
                height: H,
                depth_or_array_layers: 1,
            };
            if format == T::Depth32Float {
                write_depth(d, q, texture, frame);
            } else {
                let pixels = (0..H)
                    .flat_map(|y| {
                        (0..W).flat_map(move |x| pixel(format, x, y, frame).into_iter().take(bpp))
                    })
                    .collect::<Vec<_>>();
                let mut sub = texture.as_image_copy();
                sub.origin.z = 1;
                sub.mip_level = 1;
                q.write_texture(
                    sub,
                    &pixels,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(W * bpp as u32),
                        rows_per_image: Some(H),
                    },
                    size,
                );
            }
            exec.import_texture(input, texture)?;
            let policy = [
                QueuePolicy::Serial,
                QueuePolicy::Overlap,
                QueuePolicy::GraphicsFirst,
            ][frame as usize % 3];
            let mut calls = 0;
            let (submitted, report) = crate::rdg::capture(|| {
                exec.submit(policy, |p, b, e| {
                    calls += 1;
                    if p.pipe == Pipe::Graphics {
                        let color = b.texture(graphics)?.create_view(&Default::default());
                        drop(e.begin_render_pass(&wgpu::RenderPassDescriptor {
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: &color,
                                depth_slice: None,
                                resolve_target: None,
                                ops: wgpu::Operations {
                                    load: wgpu::LoadOp::Clear(wgpu::Color::RED),
                                    store: wgpu::StoreOp::Store,
                                },
                            })],
                            ..Default::default()
                        }));
                    } else {
                        assert_eq!(p.name, "readback");
                        let mut src = b.texture(result)?.as_image_copy();
                        src.origin.z = 1;
                        src.mip_level = 1;
                        e.copy_texture_to_buffer(
                            src,
                            wgpu::TexelCopyBufferInfo {
                                buffer: b.buffer(dst)?,
                                layout: wgpu::TexelCopyBufferLayout {
                                    offset: 0,
                                    bytes_per_row: Some(stride),
                                    rows_per_image: Some(H),
                                },
                            },
                            size,
                        );
                    }
                    Ok(())
                })
            });
            submitted?;
            assert_eq!(calls, 3);
            let split = lane.independent() && policy != QueuePolicy::Serial;
            assert_eq!(exec.used_independent(), split);
            assert_eq!(exec.used_direct(), split);
            native += usize::from(split);
            assert!(report.issues.is_empty());
            if frame == 1
                && format == T::Rgba16Float
                && let Some(dir) = std::env::var_os("XRACK_RDG_CAPTURE_DIR")
            {
                let root = std::path::PathBuf::from(dir);
                std::fs::write(root.join("pixels.html"), report.html())?;
                std::fs::write(root.join("pixels.json"), report.json().to_string())?;
            }
            let (tx, rx) = std::sync::mpsc::channel();
            data.slice(..).map_async(wgpu::MapMode::Read, move |v| {
                let _ = tx.send(v);
            });
            d.poll(wgpu::PollType::wait_indefinitely())?;
            rx.recv()??;
            let view = data.slice(..).get_mapped_range()?;
            for y in 0..H {
                for x in 0..W {
                    let pos = y as usize * stride as usize + x as usize * bpp;
                    assert_eq!(
                        &view[pos..pos + bpp],
                        &pixel(format, x + 1, y + 1, frame)[..bpp],
                        "frame={frame} x={x} y={y} {format:?}"
                    );
                }
            }
            drop(view);
            data.unmap();
            exec.poll();
        }
        println!(
            "pixel chain backend={:?} format={format:?} row={stride} independent={native}",
            d.adapter_info().backend
        );
    }
    Ok(())
}
