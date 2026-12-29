use super::*;
const SHADE: &str = r#"
fn shade(p:vec2u)->vec4f{
    let value=state[p.y*256u+p.x];
    return vec4f(f32(value&255u),f32((value>>8u)&255u),f32((value>>16u)&255u),f32(value>>24u))/255.;
}"#;

#[test]
#[ignore = "requires a graphics adapter"]
fn rdg_direct_storage_draw_matches_copy_and_serial() -> Result<(), Box<dyn std::error::Error>> {
    let (_device, lane) = pollster::block_on(crate::RenderDevice::request_with_compute(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let (d, q) = lane.gpu();
    let rotate = std::env::var("XRACK_EFFECT_ROUND")
        .ok()
        .and_then(|x| x.parse::<usize>().ok())
        .unwrap_or(0);
    let scale = std::env::var("XRACK_TEST_QUEUE_SCALE")
        .ok()
        .and_then(|x| x.parse::<u32>().ok())
        .unwrap_or(1)
        .clamp(1, 8);
    let source = COMPUTE.replace("512u", &format!("{}u", 512 * scale));
    let mut g = FrameGraph::default();
    const SIZE: u64 = 1024 * 1024;
    let buf = g.resource("state", Kind::Buffer { bytes: SIZE }, false);
    let color = |size| Kind::Image {
        size,
        format: wgpu::TextureFormat::Rgba8Unorm,
        layers: 1,
        mips: 1,
    };
    let other = g.resource("raster", color([1280, 720]), false);
    let target = g.resource("result", color([256, 256]), false);
    let output = g.resource("readback", Kind::Buffer { bytes: SIZE }, true);
    let root = g.pass(
        "producer",
        Pipe::Compute,
        [buf.all(Access::StorageWrite)],
        false,
    );
    g.pass("graphics", Pipe::Graphics, [other.all(Access::Color)], true);
    g.pass(
        "consume",
        Pipe::Graphics,
        [buf.all(Access::StorageRead), target.all(Access::Color)],
        false,
    );
    g.pass(
        "read",
        Pipe::Copy,
        [target.all(Access::CopySrc), output.all(Access::CopyDst)],
        true,
    );
    let stage = d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: SIZE,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let create = |g: &FrameGraph| -> Result<OverlapArena, String> {
        let mut a = TimedArena::new(d, q, g, None)?;
        a.import_buffer(output, &stage)?;
        a.into_overlap(&lane, root, &source, [(SIZE / 256) as u32, 1, 1], SIZE)?
            .with_storage_draw(SHADE)
    };
    let mut extra = g.clone();
    extra.pass(
        "another reader",
        Pipe::Copy,
        [buf.all(Access::CopySrc)],
        true,
    );
    assert!(create(&extra).is_err());
    let mut export = g.clone();
    export.export(buf)?;
    assert!(create(&export).is_err());
    let mut a = create(&g)?;
    let pipeline = graphics(d, scale);
    d.poll(wgpu::PollType::wait_indefinitely())?;
    println!(
        "device={} backend={:?} native={} timed={} scratch={}",
        d.adapter_info().name,
        d.adapter_info().backend,
        a.independent(),
        a.can_compare(),
        a.private_bytes()
    );
    let mut expected = None;
    let mut direct = 0;
    let mut bridged = 0;
    for round in 0..176 {
        let n = if round < 80 { 3 } else { 1 };
        for j in 0..n {
            let mode = if n == 1 { 3 } else { (j + round + rotate) % 3 };
            a.bridge = mode == 1;
            let policy = [
                QueuePolicy::Serial,
                QueuePolicy::Overlap,
                QueuePolicy::Overlap,
                QueuePolicy::Auto,
            ][mode];
            let mut calls = 0;
            let start = std::time::Instant::now();
            a.submit(policy, |p, b, e| {
                calls += 1;
                match p.index {
                    1 => {
                        let view = b.texture(other)?.create_view(&Default::default());
                        let mut draw = e.begin_render_pass(&wgpu::RenderPassDescriptor {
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
                        draw.set_pipeline(&pipeline);
                        draw.draw(0..3, 0..1);
                    }
                    3 => e.copy_texture_to_buffer(
                        b.texture(target)?.as_image_copy(),
                        wgpu::TexelCopyBufferInfo {
                            buffer: b.buffer(output)?,
                            layout: wgpu::TexelCopyBufferLayout {
                                offset: 0,
                                bytes_per_row: Some(1024),
                                rows_per_image: None,
                            },
                        },
                        wgpu::Extent3d {
                            width: 256,
                            height: 256,
                            depth_or_array_layers: 1,
                        },
                    ),
                    _ => return Err("executor leaked an internal pass".into()),
                }
                Ok(())
            })?;
            let cpu = start.elapsed();
            assert_eq!(calls, 2);
            let (tx, rx) = std::sync::mpsc::sync_channel(1);
            stage.slice(..).map_async(wgpu::MapMode::Read, move |s| {
                let _ = tx.send(s);
            });
            d.poll(wgpu::PollType::wait_indefinitely())?;
            let complete = start.elapsed();
            rx.recv()??;
            let bytes = stage.slice(..).get_mapped_range()?.to_vec();
            stage.unmap();
            if let Some(prev) = &expected {
                assert!(prev == &bytes, "draw result changed at {round} arm {mode}");
            } else {
                for i in [0, 1, 255, 256, 65535] {
                    let mut v = i as u32 + 3;
                    for _ in 0..512 * scale {
                        v = v.wrapping_mul(1664525).wrapping_add(1013904223) ^ (v >> 9);
                    }
                    assert_eq!(&bytes[i * 4..i * 4 + 4], &v.to_le_bytes());
                }
                expected = Some(bytes);
            }
            if mode < 3 {
                assert_eq!(a.used_independent(), a.independent() && mode != 0);
                assert_eq!(a.used_direct(), a.independent() && mode == 2);
                direct += usize::from(a.used_direct());
                bridged += usize::from(a.used_independent() && !a.used_direct());
            }
            if let Some(t) = a.poll() {
                println!(
                    "handoff,{round},{mode},{},{},{},{},{}",
                    t.gpu_ns,
                    t.overlap_ns,
                    cpu.as_nanos(),
                    complete.as_nanos(),
                    a.used_direct()
                );
            }
        }
        // A clock change can reopen the selector during the fixed holdout.
        // Keep the 80 forced triples fixed, then let the auto race complete.
        if round >= 103 && a.settled() {
            break;
        }
    }
    println!(
        "direct={direct} copied={bridged} settled={} preferred={:?}",
        a.settled(),
        a.preferred()
    );
    assert!(a.settled());
    Ok(())
}
