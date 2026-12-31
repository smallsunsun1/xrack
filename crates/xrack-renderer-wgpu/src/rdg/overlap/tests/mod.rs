use super::*;
#[cfg(not(target_family = "wasm"))]
mod batch;
#[cfg(not(target_family = "wasm"))]
mod chain;
#[cfg(not(target_family = "wasm"))]
mod direct;
#[cfg(not(target_family = "wasm"))]
mod filters;
#[cfg(not(target_family = "wasm"))]
mod intervals;
#[cfg(not(target_family = "wasm"))]
mod pixels;

#[test]
fn rdg_intervals_count_only_the_intersection() {
    let sample = |values: &[u64], native, period| clock::sample(values, native, period, 0);
    let s = sample(&[30, 100, 150, 200], Some([10, 20, 80]), 1.).unwrap();
    assert_eq!(
        (s.gpu_ns, s.compute_ns, s.graphics_ns, s.overlap_ns),
        (190, 60, 70, 50)
    );
    assert_eq!(
        sample(&[70, 85, 100, 101], Some([5, 10, 60]), 1.)
            .unwrap()
            .overlap_ns,
        0
    );
    assert!(sample(&[30, 100, 150, 200], Some([10, 20, 210]), 1.).is_err());
    assert!(sample(&[30, 100, 150, 200], Some([10, 20, 160]), 1.).is_err());
    assert_eq!(
        sample(&[30, 100, 150, 200], Some([10, 20, 80]), 2.)
            .unwrap()
            .gpu_ns,
        380
    );
    assert_eq!(
        sample(&[1, 9, 30, 100, 150, 200], Some([10, 20, 80]), 1.)
            .unwrap()
            .gpu_ns,
        199
    );
    assert!(sample(&[10, 9, 30, 100, 150, 200], Some([10, 20, 80]), 1.).is_err());
    assert!(sample(&[30, 100, 150, 200], Some([10, 120, 80]), 1.).is_err());
    assert!(sample(&[30, 100, 150], None, 1.).is_err());
    let primary = sample(&[10, 20], None, 2.).unwrap();
    assert_eq!(primary.graphics_range, [0, 20]);
    assert_eq!(primary.compute_ns, 0);
    assert!(sample(&[10, 10], None, 2.).is_err());
    assert!(sample(&[10, 20], Some([1, 2, 3]), 2.).is_err());
}

#[cfg(not(target_family = "wasm"))]
const COMPUTE: &str = r#"
@group(0) @binding(0) var<storage,read_write> state:array<u32>;
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id:vec3u){
    var v=id.x+3u;
    for(var n=0u;n<512u;n++){
        v=((v*1664525u)+1013904223u)^(v>>9u);
    }
    state[id.x]=v;
}
"#;

#[cfg(not(target_family = "wasm"))]
fn graphics(d: &wgpu::Device, scale: u32) -> wgpu::RenderPipeline {
    let shader = d.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("RDG graphics branch"),
        source: crate::rdg::shader_values::source(
            d,
            wgpu::ShaderSource::Wgsl(
                r#"
        @vertex fn plane(@builtin(vertex_index) id:u32)->@builtin(position) vec4f{
            let p=array<vec2f,3>(vec2f(-1.,-1.),vec2f(3.,-1.),vec2f(-1.,3.));
            return vec4f(p[id],0.,1.);
        }
        @fragment fn paint(@builtin(position) p:vec4f)->@location(0) vec4f{
            var v=fract(p.xyz*0.0027);
            for(var i=0;i<64;i++){
                v=fract(v.zxy*1.325+v.yzx*0.612+0.011);
            }
            return vec4f(v,1.);
        }"#
                .replace("i<64", &format!("i<{}", 64 * scale))
                .into(),
            ),
        ),
    });
    d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("plane"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("paint"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::TextureFormat::Rgba8Unorm.into())],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

#[cfg(not(target_family = "wasm"))]
fn draw_scene(
    enc: &mut wgpu::CommandEncoder,
    target: &wgpu::Texture,
    pipeline: &wgpu::RenderPipeline,
) {
    // DX12 can complete a fast clear within one timestamp tick. Keep an
    // actual raster branch in every fixture that compares the two queues.
    let view = target.create_view(&Default::default());
    let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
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
    });
    pass.set_pipeline(pipeline);
    pass.draw(0..3, 0..1);
}

#[cfg(not(target_family = "wasm"))]
#[test]
#[ignore = "requires a GPU"]
fn rdg_overlap_real_dispatch_and_graphics() -> Result<(), Box<dyn std::error::Error>> {
    let (gpu, lane) = pollster::block_on(crate::RenderDevice::request_with_compute(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let _device = gpu;
    let (d, q) = lane.gpu();
    let scale = std::env::var("XRACK_TEST_QUEUE_SCALE")
        .ok()
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(1)
        .clamp(1, 16);
    let compute = COMPUTE.replace("512u", &format!("{}u", scale * 512));
    let rotate = std::env::var("XRACK_EFFECT_ROUND")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0);
    let mut g = FrameGraph::default();
    const SIZE: u64 = 1024 * 1024;
    let data = g.resource("state", Kind::Buffer { bytes: SIZE + 256 }, false);
    let color = g.resource(
        "scene",
        Kind::Image {
            size: [1280, 720],
            format: wgpu::TextureFormat::Rgba8Unorm,
            layers: 1,
            mips: 1,
        },
        false,
    );
    let out = g.resource("readback", Kind::Buffer { bytes: 768 }, true);
    let producer = g.pass(
        "simulation",
        Pipe::Compute,
        [data.all(Access::StorageWrite)],
        false,
    );
    g.pass("raster", Pipe::Graphics, [color.all(Access::Color)], false);
    g.pass(
        "join",
        Pipe::Copy,
        [
            data.all(Access::CopySrc),
            color.all(Access::CopySrc),
            out.all(Access::CopyDst),
        ],
        true,
    );
    let stage = d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 768,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let prepare = |bytes| -> Result<OverlapArena, String> {
        let mut a = TimedArena::new(d, q, &g, None)?;
        a.import_buffer(out, &stage)?;
        a.into_overlap(
            &lane,
            producer,
            &compute,
            [(SIZE / 256) as u32, 1, 1],
            bytes,
        )
    };
    let no_budget = prepare(0)?;
    assert!(!no_budget.independent());
    let mut a = prepare(SIZE + 256)?;
    assert_eq!(a.independent(), lane.independent());
    println!(
        "device={} backend={:?} independent={} timed={} scratch={}",
        d.adapter_info().name,
        d.adapter_info().backend,
        a.independent(),
        a.can_compare(),
        a.private_bytes()
    );
    let pipeline = graphics(d, scale);
    d.poll(wgpu::PollType::wait_indefinitely())?;
    assert!(
        a.submit(QueuePolicy::Overlap, |_, _, _| Err("cancelled".into()))
            .is_err()
    );
    let mut expected = None;
    let mut count = 0;
    let mut runs = 0;
    let mut calibrated = false;
    // The original 24 automatic rounds must still produce a complete
    // result. A clock change can trigger drift on the last draw. Allow a
    // bounded follow-up for that retest without shortening the pixel checks.
    for round in 0..152 {
        if round >= 104 && (!calibrated || a.settled()) {
            break;
        }
        let mut modes = [QueuePolicy::Auto; 3];
        if round < 80 {
            modes = [
                QueuePolicy::Serial,
                QueuePolicy::Overlap,
                QueuePolicy::GraphicsFirst,
            ];
            modes.rotate_left((round + rotate) % 3);
        }
        for mode in modes {
            let mut calls = 0;
            let start = std::time::Instant::now();
            a.submit(mode, |p, b, e| {
                calls += 1;
                if p.index == 1 {
                    let view = b.texture(color)?.create_view(&Default::default());
                    let mut pass = e.begin_render_pass(&wgpu::RenderPassDescriptor {
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &view,
                            resolve_target: None,
                            depth_slice: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        ..Default::default()
                    });
                    pass.set_pipeline(&pipeline);
                    pass.draw(0..3, 0..1);
                } else {
                    assert_eq!(p.index, 2);
                    e.copy_buffer_to_buffer(b.buffer(data)?, 0, b.buffer(out)?, 0, 256);
                    e.copy_buffer_to_buffer(b.buffer(data)?, SIZE, b.buffer(out)?, 256, 256);
                    e.copy_texture_to_buffer(
                        b.texture(color)?.as_image_copy(),
                        wgpu::TexelCopyBufferInfo {
                            buffer: b.buffer(out)?,
                            layout: wgpu::TexelCopyBufferLayout {
                                offset: 512,
                                bytes_per_row: Some(256),
                                rows_per_image: None,
                            },
                        },
                        wgpu::Extent3d {
                            width: 64,
                            height: 1,
                            depth_or_array_layers: 1,
                        },
                    );
                }
                Ok(())
            })?;
            let queued = start.elapsed();
            assert_eq!(calls, 2);
            let (tx, rx) = std::sync::mpsc::sync_channel(1);
            stage
                .slice(..)
                .map_async(wgpu::MapMode::Read, move |status| {
                    let _ = tx.try_send(status);
                });
            d.poll(wgpu::PollType::wait_indefinitely())?;
            let complete = start.elapsed();
            rx.recv()??;
            let row = stage.slice(..).get_mapped_range()?.to_vec();
            stage.unmap();
            if let Some(reference) = &expected {
                assert_eq!(&row, reference);
            } else {
                for (i, b) in row[..256].as_chunks::<4>().0.iter().enumerate() {
                    let mut v = i as u32 + 3;
                    for _ in 0..(512 * scale) {
                        v = v.wrapping_mul(1664525).wrapping_add(1013904223) ^ (v >> 9);
                    }
                    assert_eq!(u32::from_ne_bytes(*b), v);
                }
                assert!(row[256..512].iter().all(|&x| x == 0));
                assert!(row[512..].chunks_exact(4).all(|c| c[3] == 255));
                expected = Some(row);
            }
            if matches!(mode, QueuePolicy::Overlap | QueuePolicy::GraphicsFirst) && a.independent()
            {
                assert!(a.used_independent());
                runs += 1;
            }
            if let Some(t) = a.poll() {
                if t.independent && t.overlap_ns > 0 {
                    count += 1;
                }
                println!(
                    "queue,{round},{mode:?},{},{},{},{},{},{},{}",
                    t.independent,
                    t.gpu_ns,
                    t.compute_ns,
                    t.graphics_ns,
                    t.overlap_ns,
                    queued.as_nanos(),
                    complete.as_nanos()
                );
            }
            if mode == QueuePolicy::Auto
                && round < 104
                && a.settled()
                && a.medians_ns().iter().all(Option::is_some)
            {
                calibrated = true;
            }
        }
    }
    println!(
        "native={runs} overlapping={count} settled={} preferred={:?}",
        a.settled(),
        a.preferred()
    );
    if a.can_compare() {
        assert!(
            calibrated,
            "incomplete initial calibration {:?}",
            a.feedback()
        );
        assert!(
            a.settled() && a.medians_ns().iter().all(Option::is_some),
            "incomplete retest {:?}",
            a.feedback()
        );
    }
    Ok(())
}
