use super::*;

#[test]
fn rdg_batch_barriers_and_load_ops_preserve_pass_boundaries() -> Result<(), String> {
    let mut graph = FrameGraph::default();
    let color = graph.resource(
        "target",
        Kind::Attachment {
            size: [16, 16],
            format: wgpu::TextureFormat::Rgba8Unorm,
            samples: 1,
        },
        true,
    );
    let dst = graph.resource("written", Kind::Buffer { bytes: 16 }, true);
    for (i, op) in [
        Access::Color,
        Access::ColorLoad,
        Access::Color,
        Access::ColorLoad,
    ]
    .into_iter()
    .enumerate()
    {
        graph.pass(format!("draw {i}"), Pipe::Graphics, [color.all(op)], false);
    }
    graph.pass(
        "side effect",
        Pipe::Graphics,
        [color.all(Access::ColorLoad), dst.all(Access::StorageWrite)],
        true,
    );
    graph.pass(
        "load",
        Pipe::Graphics,
        [color.all(Access::ColorLoad)],
        false,
    );
    for name in ["one", "two", "three"] {
        graph.pass(
            name,
            Pipe::Compute,
            [dst.all(Access::StorageReadWrite)],
            false,
        );
    }
    let plan = graph.compile(false)?;
    assert_eq!(graph.recording_plan(&plan, &[])?.physical_count(), 5);
    assert_eq!(graph.recording_plan(&plan, &[1, 7])?.physical_count(), 7);
    assert!(graph.recording_plan(&plan, &[9]).is_err());
    Ok(())
}

fn interleaved(boundary: bool) -> Result<FrameGraph, String> {
    let mut g = FrameGraph::default();
    let kind = Kind::Attachment {
        size: [64, 16],
        format: wgpu::TextureFormat::Rgba8Unorm,
        samples: 1,
    };
    let a = g.resource("left", kind, false);
    let b = g.resource("right", kind, false);
    g.pass("init left", Pipe::Graphics, [a.all(Access::Color)], false);
    g.pass(
        "init right",
        Pipe::Graphics,
        [b.all(Access::Color)],
        boundary,
    );
    let mut overlays = FrameGraph::default();
    let l = overlays.resource("first", kind, true);
    let r = overlays.resource("second", kind, true);
    for id in [l, r] {
        overlays.pass(
            "overlay",
            Pipe::Graphics,
            [id.all(Access::ColorLoad)],
            false,
        );
    }
    g.link("HUD", &overlays, &[(l, a), (r, b)])?;
    g.export(a)?;
    g.export(b)?;
    Ok(g)
}

#[test]
fn rdg_batch_coalesces_across_regions_at_the_storage_floor() -> Result<(), String> {
    let graph = interleaved(false)?;
    let before = graph.compile(false)?;
    let plan = graph.compile_packed(false, None)?;
    let order = |p: &Plan| p.passes.iter().map(|p| p.index).collect::<Vec<_>>();
    assert!(plan.minimum_storage_proven());
    assert_eq!(plan.allocated_bytes, before.allocated_bytes);
    assert_eq!(order(&plan), [0, 2, 1, 3]);
    assert_eq!(graph.recording_plan(&before, &[])?.physical_count(), 4);
    assert_eq!(graph.recording_plan(&plan, &[])?.physical_count(), 2);
    assert_eq!(plan.json()["metrics"]["recording_groups"], 2);
    assert_eq!(graph.recording_plan(&plan, &[2, 3])?.physical_count(), 4);
    let mut pinned = interleaved(true)?;
    assert_eq!(order(&pinned.compile_packed(false, None)?), [0, 1, 2, 3]);
    pinned.depends_on(2, 1)?;
    assert_eq!(order(&pinned.compile_packed(false, None)?), [0, 1, 2, 3]);
    let mut ordered = interleaved(false)?;
    ordered.depends_on(2, 1)?;
    assert_eq!(order(&ordered.compile_packed(false, None)?), [0, 1, 2, 3]);
    Ok(())
}

#[cfg(not(target_family = "wasm"))]
#[test]
#[ignore = "requires an adapter"]
fn rdg_batch_color_matches_split_and_preserves_contents() -> Result<(), Box<dyn std::error::Error>>
{
    let renderer = crate::rdg::tests::renderer()?;
    let (d, q) = (&renderer.device, &renderer.queue);
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let image = || {
        d.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 64,
                height: 16,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        })
    };
    let target = image();
    let view = target.create_view(&Default::default());
    let shader = d.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(
            r#"
@vertex fn vs(@builtin(vertex_index) i:u32)->@builtin(position) vec4f{
    let p=vec2f(f32((i<<1u)&2u),f32(i&2u));
    return vec4f(p*2.0-1.0,0.0,1.0);
}
@fragment fn fs()->@location(0) vec4f{return vec4f(0.25,0.125,0.0,0.5);}
"#
            .into(),
        ),
    });
    let pipeline = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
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
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        depth_stencil: None,
        primitive: Default::default(),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    let mut graph = FrameGraph::default();
    let color = graph.resource(
        "color",
        Kind::Attachment {
            size: [64, 16],
            format,
            samples: 1,
        },
        true,
    );
    for (name, access) in [
        ("init", Access::Color),
        ("load", Access::ColorLoad),
        ("load again", Access::ColorLoad),
    ] {
        graph.pass(name, Pipe::Graphics, [color.all(access)], false);
    }
    let batches = graph.recording_plan(&graph.compile(false)?, &[])?;
    assert_eq!(batches.physical_count(), 1);
    let targets = [Some(wgpu::Color::BLUE), None, None].map(|clear| {
        [ColorTarget {
            view: &view,
            clear,
            resolve: None,
        }]
    });
    let packet = targets.each_ref().map(|target| {
        Command::Color(Draw {
            pipeline: &pipeline,
            depth: None,
            groups: &[],
            targets: target,
            vertices: 0..3,
            instances: 0..1,
        })
    });
    let read = d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 8192,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut enc = d.create_command_encoder(&Default::default());
    assert!(batches.encode(&mut enc, &packet[..2], true).is_err());
    for (i, merge) in [false, true].into_iter().enumerate() {
        let counts = batches.encode(&mut enc, &packet, merge)?;
        assert_eq!(counts.raster, [3, 1][i]);
        enc.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &read,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 4096 * i as u64,
                    bytes_per_row: Some(256),
                    rows_per_image: Some(16),
                },
            },
            target.size(),
        );
    }
    q.submit([enc.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    read.slice(..).map_async(wgpu::MapMode::Read, move |v| {
        let _ = tx.send(v);
    });
    d.poll(wgpu::PollType::wait_indefinitely())?;
    rx.recv()??;
    let bytes = read.slice(..).get_mapped_range()?;
    assert_eq!(&bytes[..4096], &bytes[4096..]);
    assert!(bytes[0] > 100 && bytes[2] < 35);
    drop(bytes);
    read.unmap();

    // The packet is always indexed by declaration, including after the
    // overlay region has been interleaved with the first region.
    let right = image();
    let other = right.create_view(&Default::default());
    let colors = [
        (&view, Some(wgpu::Color::BLUE)),
        (&other, Some(wgpu::Color::GREEN)),
        (&view, None),
        (&other, None),
    ]
    .map(|(view, clear)| {
        [ColorTarget {
            view,
            clear,
            resolve: None,
        }]
    });
    let commands = colors.each_ref().map(|targets| {
        Command::Color(Draw {
            pipeline: &pipeline,
            depth: None,
            groups: &[],
            targets,
            vertices: 0..3,
            instances: 0..1,
        })
    });
    let graph = interleaved(false)?;
    let mut reference = Vec::new();
    for (count, plan) in [
        (4, graph.compile(false)?),
        (2, graph.compile_packed(false, None)?),
    ] {
        let mut enc = d.create_command_encoder(&Default::default());
        let groups = graph
            .recording_plan(&plan, &[])?
            .encode(&mut enc, &commands, true)?;
        assert_eq!(groups.raster, count);
        for (i, image) in [&target, &right].into_iter().enumerate() {
            enc.copy_texture_to_buffer(
                image.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &read,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 4096 * i as u64,
                        bytes_per_row: Some(256),
                        rows_per_image: Some(16),
                    },
                },
                image.size(),
            );
        }
        q.submit([enc.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        read.slice(..).map_async(wgpu::MapMode::Read, move |v| {
            let _ = tx.send(v);
        });
        d.poll(wgpu::PollType::wait_indefinitely())?;
        rx.recv()??;
        let bytes = read.slice(..).get_mapped_range()?.to_vec();
        read.unmap();
        assert_ne!(&bytes[..4], &bytes[4096..4100]);
        if count == 4 {
            reference = bytes;
        } else {
            assert!(bytes == reference);
        }
    }
    Ok(())
}

#[test]
#[cfg(not(target_family = "wasm"))]
#[ignore = "requires an adapter with 4x MSAA"]
fn rdg_batch_depth_and_final_resolve_match_split_draws() -> Result<(), Box<dyn std::error::Error>> {
    let renderer = crate::rdg::tests::renderer()?;
    let (d, q) = (&renderer.device, &renderer.queue);
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let z = wgpu::TextureFormat::Depth32Float;
    let mut g = FrameGraph::default();
    let attachment = |format, samples| Kind::Attachment {
        size: [64, 16],
        format,
        samples,
    };
    let color = g.resource("color", attachment(format, 4), false);
    let depth = g.resource("depth", attachment(z, 4), false);
    let dst = g.resource("resolve", attachment(format, 1), false);
    g.pass(
        "draw",
        Pipe::Graphics,
        [color.all(Access::Color), depth.all(Access::DepthWrite)],
        false,
    );
    let last = g.pass(
        "blend",
        Pipe::Graphics,
        [color.all(Access::ColorLoad), depth.all(Access::DepthLoad)],
        false,
    );
    g.resolve_color(last, color, dst)?;
    assert!(g.resolve_color(last, color, dst).is_err());
    g.discard_after(last, color)?;
    g.discard_after(last, depth)?;
    g.export(dst)?;
    let image = g.resource("readback", Kind::Buffer { bytes: 4096 }, true);
    g.pass(
        "copy",
        Pipe::Copy,
        [dst.all(Access::CopySrc), image.all(Access::CopyDst)],
        true,
    );
    let shader = d.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(
            r#"
@vertex fn vs(@builtin(vertex_index) i:u32)->@builtin(position) vec4f{
let p=vec2f(f32((i<<1u)&2u),f32(i&2u));return vec4f(p*2.-1.,0.5,1.);
}
@fragment fn fs()->@location(0) vec4f{return vec4f(.25,.125,0.,.5);}"#
                .into(),
        ),
    });
    let pipeline = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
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
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: z,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        primitive: Default::default(),
        multisample: wgpu::MultisampleState {
            count: 4,
            ..Default::default()
        },
        multiview_mask: None,
        cache: None,
    });
    let arena = Arena::new(d, &g)?;
    let views =
        [color, depth, dst].map(|id| arena.texture(id).unwrap().create_view(&Default::default()));
    let colors = [
        [ColorTarget {
            view: &views[0],
            clear: Some(wgpu::Color::BLACK),
            resolve: None,
        }],
        [ColorTarget {
            view: &views[0],
            clear: None,
            resolve: Some(&views[2]),
        }],
    ];
    let commands = [0, 1].map(|i| {
        Command::Color(Draw {
            pipeline: &pipeline,
            groups: &[],
            targets: &colors[i],
            depth: Some(DepthTarget {
                view: &views[1],
                clear: (i == 0).then_some(1.),
            }),
            vertices: 0..3,
            instances: 0..1,
        })
    });
    // The readback is external to the typed raster section. Keep its
    // declaration in the allocation graph so the image has COPY_SRC usage.
    let mut draws = g.clone();
    draws.tasks.truncate(2);
    let plan = draws.recording_plan(&draws.compile(false)?, &[])?;
    assert_eq!(plan.physical_count(), 1);
    let read = d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 8192,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut enc = d.create_command_encoder(&Default::default());
    for (i, merge) in [false, true].into_iter().enumerate() {
        assert_eq!(plan.encode(&mut enc, &commands, merge)?.raster, 2 - i);
        enc.copy_texture_to_buffer(
            arena.texture(dst)?.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &read,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 4096 * i as u64,
                    bytes_per_row: Some(256),
                    rows_per_image: Some(16),
                },
            },
            wgpu::Extent3d {
                width: 64,
                height: 16,
                depth_or_array_layers: 1,
            },
        );
    }
    q.submit([enc.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    read.slice(..).map_async(wgpu::MapMode::Read, move |v| {
        let _ = tx.send(v);
    });
    d.poll(wgpu::PollType::wait_indefinitely())?;
    rx.recv()??;
    let pixels = read.slice(..).get_mapped_range()?;
    assert_eq!(&pixels[..4096], &pixels[4096..]);
    assert!(pixels[0] > 90 && pixels[0] < 100);
    Ok(())
}
