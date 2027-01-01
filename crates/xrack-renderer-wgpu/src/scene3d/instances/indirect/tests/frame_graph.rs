//! Render actual viewport textures into linked filter regions without a CPU copy.
use super::*;
use crate::rdg::{Access, FrameGraph, ImageCommand, ImageInput, Kind, Pipe, QueuePolicy};
use std::sync::Arc;

#[test]
#[ignore = "requires a render device with offscreen readback"]
fn rdg_offscreen_frame_lease_tracks_a_real_view_and_its_post_chain() -> Result<()> {
    let gpu = pollster::block_on(crate::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let lane = gpu.compute_lane().clone();
    let (d, _) = lane.gpu();
    const WIDTH: u32 = 320;
    const HEIGHT: u32 = 192;
    const BYTES: u64 = (WIDTH * HEIGHT * 4) as u64;
    let mut renderer = Renderer::with_device(gpu)?;
    renderer.set_render_quality(crate::RenderQuality::Native);
    let mut scene = super::screen::lit_scene(WIDTH, HEIGHT, true)?;
    let style = |view: &mut Node, shade: u32| {
        view.write_inputs([
            (
                "render-mode",
                xrack_runtime::PropertyValue::String(std::rc::Rc::new("offscreen".into())),
            ),
            ("cache-rendering", xrack_runtime::PropertyValue::Bool(true)),
            (
                "scene-background",
                xrack_runtime::PropertyValue::Color(Color(shade)),
            ),
            ("multisampling", xrack_runtime::PropertyValue::Bool(false)),
            ("bloom", xrack_runtime::PropertyValue::Bool(true)),
            ("lens-flare", xrack_runtime::PropertyValue::Bool(true)),
            ("bloom-levels", xrack_runtime::PropertyValue::Int(4)),
            (
                "lens-flare-blur-levels",
                xrack_runtime::PropertyValue::Int(2),
            ),
        ]);
    };
    let fallback = d.create_texture(&wgpu::TextureDescriptor {
        label: Some("offscreen presentation"),
        size: wgpu::Extent3d {
            width: WIDTH,
            height: HEIGHT,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let buffer = || {
        d.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: BYTES,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        })
    };
    let reference = buffer();
    let output = buffer();
    let input = Interaction::default();
    let mut graph = FrameGraph::default();
    let image = Kind::Image {
        size: [WIDTH, HEIGHT],
        format: fallback.format(),
        mips: 1,
        layers: 1,
    };
    let src = graph.resource("offscreen frame", image, true);
    let mut snapshot = FrameGraph::default();
    let snapshot_input = snapshot.resource("view", image, true);
    let snapshot_output = snapshot.resource("readback", Kind::Buffer { bytes: BYTES }, true);
    snapshot.pass(
        "snapshot",
        Pipe::Copy,
        [
            snapshot_input.all(Access::CopySrc),
            snapshot_output.all(Access::CopyDst),
        ],
        false,
    );
    let mut illegal = FrameGraph::default();
    let overwrite = illegal.resource("view", image, true);
    illegal.pass(
        "bad clear",
        Pipe::Graphics,
        [overwrite.all(Access::Color)],
        false,
    );
    let mut previous = src;
    for (label, source) in [
        (
            "swap channels",
            "fn filter_pixel(p:vec2u)->vec4f {return load_pixel(vec2i(p)).bgra;}",
        ),
        (
            "grade",
            "fn filter_pixel(p:vec2u)->vec4f {let c=load_pixel(vec2i(p));return vec4f(1.-c.r,c.gba);}",
        ),
    ] {
        let mut local = FrameGraph::default();
        let scene = local.resource("color", image, true);
        let target = local.resource("graded", image, false);
        local.image_filter(label, scene.plane(0, 0), target.plane(0, 0), source)?;
        local.export(target)?;
        previous = graph
            .link(label, &local, &[(scene, previous)])?
            .resource(target)?;
    }
    let independent = graph.resource("UI layer", image, false);
    for _ in 0..2 {
        graph.pass(
            "independent draw",
            Pipe::Graphics,
            [independent.all(Access::Color)],
            true,
        );
    }
    let dst = graph.resource("readback", Kind::Buffer { bytes: BYTES }, true);
    graph.pass(
        "finish",
        Pipe::Copy,
        [previous.all(Access::CopySrc), dst.all(Access::CopyDst)],
        true,
    );
    let (program, preparation) = crate::rdg::capture(|| {
        renderer.prepare_graph(&graph, crate::rdg::GraphBudget::with_compute(2 * BYTES))
    });
    let mut exec = program?;
    let fused =
        cfg!(xrg_live) && crate::RenderOptimizer::configured() != crate::RenderOptimizer::Native;
    assert_eq!(
        preparation
            .events
            .iter()
            .any(|e| e["name"] == "XRG image filters" && e["before"] == 2 && e["after"] == 1),
        fused
    );
    exec.import_buffer(dst, &output)?;
    println!(
        "default renderer compute lane={} scheduled={}",
        lane.independent(),
        exec.independent()
    );
    let copy = |enc: &mut wgpu::CommandEncoder, texture: &wgpu::Texture, out: &wgpu::Buffer| {
        enc.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: out,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(WIDTH * 4),
                    rows_per_image: Some(HEIGHT),
                },
            },
            texture.size(),
        );
    };
    let mut last: Option<Vec<u8>> = None;
    let mut leased = 0;
    for i in 0..6 {
        let shade = if i % 2 == 0 { 0x152f67ff } else { 0x944321ff };
        style(&mut scene.children_mut()[0], shade);
        camera(&mut scene, i as f64 * 4.0 - 10., true);
        let policy = [
            QueuePolicy::Serial,
            QueuePolicy::Overlap,
            QueuePolicy::GraphicsFirst,
        ][i % 3];
        let (run, insights) = crate::rdg::capture(|| -> Result<()> {
            let (_, frame) = renderer.draw_offscreen(&scene, &fallback, 1., &input)?;
            let current = frame.texture().clone();
            assert!(
                renderer
                    .submit_image_graph(
                        &illegal,
                        &[ImageInput::Frame(overwrite, &frame)],
                        &[ImageCommand::Clear(wgpu::Color::RED)],
                        None
                    )
                    .is_err()
            );
            renderer.submit_image_graph(
                &snapshot,
                &[
                    ImageInput::Frame(snapshot_input, &frame),
                    ImageInput::Buffer(snapshot_output, &reference),
                ],
                &[ImageCommand::Readback],
                None,
            )?;
            let before = frame._reader.as_ref().map(Arc::strong_count);
            assert!(exec.import_frame(previous, &frame).is_err());
            exec.import_frame(src, &frame)?;
            let borrowed = before.is_some();
            if let Some(count) = before {
                assert_eq!(
                    frame._reader.as_ref().map(Arc::strong_count),
                    Some(count + 1)
                );
                leased += 1;
            }
            drop(frame);
            if borrowed && i >= 3 {
                // Render a new image before using the first one. The graph
                // must still see the old frame through its own read lease.
                camera(&mut scene, 24. + i as f64, true);
                let (_, next) = renderer.draw_offscreen(&scene, &fallback, 1., &input)?;
                assert_ne!(next.texture(), &current);
            }
            exec.submit(policy, |p, b, e| {
                if p.pipe == Pipe::Graphics {
                    let view = b.texture(independent)?.create_view(&Default::default());
                    drop(e.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("independent draw"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &view,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        ..Default::default()
                    }));
                } else {
                    assert_eq!(p.name, "finish");
                    copy(e, b.texture(previous)?, b.buffer(dst)?);
                }
                Ok(())
            })?;
            d.poll(wgpu::PollType::wait_indefinitely())?;
            exec.poll();
            Ok(())
        });
        run?;
        assert!(insights.issues.is_empty(), "{:?}", insights.issues);
        if crate::viewport_gpu_timing::deferred::available() && i == 1 {
            let linked = insights
                .graphs
                .iter()
                .find(|(s, _)| s == "planned submission")
                .ok_or("no retained plan")?;
            assert!(
                linked
                    .1
                    .passes
                    .iter()
                    .any(|p| p.name.ends_with("/Forward") && !p.recorded)
            );
            assert!(
                insights
                    .events
                    .iter()
                    .any(|e| e["type"] == "display_handoff"
                        && e["late_scene"] == true
                        && e["revision"].as_u64().is_some_and(|r| r > 0))
            );
        }
        let (_, joined) = insights
            .graphs
            .iter()
            .find(|(s, _)| s == "frame submissions")
            .ok_or("missing cross-submission graph")?;
        let reference_read = joined
            .passes
            .iter()
            .find(|p| p.name == "batch 1/snapshot")
            .ok_or("missing viewport readback")?;
        assert!(!reference_read.dependencies.is_empty());
        let ingress = joined
            .passes
            .iter()
            .find(|p| p.name == "batch 2/swap channels/swap channels read image")
            .ok_or("missing external read")?;
        assert!(
            ingress
                .dependencies
                .iter()
                .any(|&id| !joined.passes[id].name.starts_with("batch ")),
            "missing dependency on the physical view {:?}",
            joined
                .passes
                .iter()
                .map(|p| (&p.name, &p.dependencies))
                .collect::<Vec<_>>()
        );
        assert_eq!(
            joined.passes.iter().filter(|p| p.on_compute).count(),
            if exec.used_independent() {
                2 - usize::from(fused)
            } else {
                0
            }
        );
        if i == 1 {
            insights.save_test("view-chain")?;
        }
        for b in [&reference, &output] {
            let (tx, rx) = std::sync::mpsc::channel();
            b.slice(..).map_async(wgpu::MapMode::Read, move |v| {
                let _ = tx.send(v);
            });
            d.poll(wgpu::PollType::wait_indefinitely())?;
            rx.recv()??;
        }
        let original = reference.slice(..).get_mapped_range()?;
        let processed = output.slice(..).get_mapped_range()?;
        if let Some(ref prior) = last {
            assert!(
                &processed[..] != prior.as_slice(),
                "image unchanged on frame {i}"
            );
        }
        assert!(original.chunks_exact(4).any(|v| v != &original[..4]));
        for (index, (rgba, actual)) in original
            .chunks_exact(4)
            .zip(processed.chunks_exact(4))
            .enumerate()
        {
            assert_eq!(
                actual,
                &[255 - rgba[2], rgba[1], rgba[0], rgba[3]],
                "frame {i} pixel {index}"
            );
        }
        last = Some(processed.to_vec());
        drop(processed);
        drop(original);
        reference.unmap();
        output.unmap();
        assert!(
            exec.submit(QueuePolicy::Serial, |_, _, _| Ok(())).is_err(),
            "a frame cannot silently carry over"
        );
        println!(
            "view chain {:?} frame={i} passes={} inputs={:?} native={}",
            d.adapter_info().backend,
            joined.passes.len(),
            ingress.dependencies,
            policy != QueuePolicy::Serial && lane.independent()
        );
    }
    assert!(
        leased >= 4,
        "test did not exercise retained viewport output"
    );
    Ok(())
}
