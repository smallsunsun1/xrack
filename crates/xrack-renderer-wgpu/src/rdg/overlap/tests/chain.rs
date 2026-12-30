use super::*;

const SIZE: u64 = 4096;
const GATHER: &str = r#"
@group(0) @binding(0) var<storage,read_write> out:array<u32>;
@group(0) @binding(1) var<storage,read> source:array<u32>;
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) i:vec3u) {
    out[i.x]=source[i.x]*3u+17u;
}
"#;
const COMBINE: &str = r#"
@group(0) @binding(2) var<storage,read> source:array<u32>;
@group(0) @binding(0) var<storage,read_write> out:array<u32>;
@group(0) @binding(1) var<storage,read> input:array<u32>;
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) i:vec3u) {
    out[i.x]=(input[i.x]*source[i.x]) ^ 0x1367u;
}
"#;
const ADJUST: &str = r#"
@group(0) @binding(0) var<storage,read_write> dst:array<u32>;
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) i:vec3u) {
    if i.x%3u==1u { dst[i.x]=dst[i.x]*7u+13u; }
}
"#;

struct Example {
    graph: FrameGraph,
    src: Resource,
    dst: Resource,
    scratch: Resource,
    result: Resource,
    color: Resource,
    ids: [usize; 3],
    dead: usize,
    consumer: usize,
}

fn example() -> Result<Example, String> {
    let kind = Kind::Buffer { bytes: SIZE };
    let mut g = FrameGraph::default();
    let src = g.resource("source", kind, true);
    let dst = g.resource("readback", kind, true);
    let mut a = FrameGraph::default();
    let incoming = a.resource("source", kind, true);
    let tmp = a.resource("temporary", kind, false);
    let unused = a.resource("spare", kind, false);
    // The graph must retain its own shader even after dropping the source
    // string and the independently authored region.
    let first = a.storage_kernel("scale", &GATHER.to_string(), &[tmp, incoming], [16, 1, 1])?;
    let dead = a.storage_kernel("unused", GATHER, &[unused, incoming], [16, 1, 1])?;
    a.export(tmp)?;
    a.export(unused)?;
    let a_link = g.link("gather", &a, &[(incoming, src)])?;
    let scratch = a_link.resource(tmp)?;
    let mut b = FrameGraph::default();
    let from = b.resource("scaled", kind, true);
    let original = b.resource("source", kind, true);
    let out = b.resource("result", kind, false);
    let second = b.storage_kernel("fold", COMBINE, &[out, from, original], [16, 1, 1])?;
    let third = b.storage_kernel("adjust", ADJUST, &[out], [16, 1, 1])?;
    b.export(out)?;
    let b_link = g.link("reduce", &b, &[(from, scratch), (original, src)])?;
    let result = b_link.resource(out)?;
    let color = g.resource(
        "independent color",
        Kind::Attachment {
            size: [64, 64],
            format: wgpu::TextureFormat::Rgba8Unorm,
            samples: 1,
        },
        false,
    );
    for _ in 0..3 {
        g.pass(
            "independent graphics",
            Pipe::Graphics,
            [color.all(Access::Color)],
            true,
        );
    }
    let consumer = g.pass(
        "publish",
        Pipe::Copy,
        [result.all(Access::CopySrc), dst.all(Access::CopyDst)],
        false,
    );
    Ok(Example {
        graph: g,
        src,
        dst,
        scratch,
        result,
        color,
        ids: [
            a_link.pass(first)?,
            b_link.pass(second)?,
            b_link.pass(third)?,
        ],
        dead: a_link.pass(dead)?,
        consumer,
    })
}

#[test]
fn rdg_linked_kernels_share_inputs_and_publish_only_final_versions() -> Result<(), String> {
    let Example {
        graph: g,
        src,
        ids,
        consumer,
        dead,
        scratch,
        ..
    } = example()?;
    let serial = g.compile(false)?;
    let parallel = g.compile(true)?;
    let catalogue = g.kernels().collect::<Vec<_>>();
    assert_eq!(catalogue.len(), 4);
    let choose = |budget| {
        automatic::choose(
            &g,
            &serial,
            Some(&parallel),
            &catalogue,
            None,
            serial.allocated_bytes,
            budget,
        )
    };
    let all = choose(3 * SIZE)?;
    assert_eq!(
        all.async_kernels.iter().map(|s| s.pass).collect::<Vec<_>>(),
        ids
    );
    assert_eq!(all.plan.culled, [(dead, "gather/unused".into())]);
    let fork = schedule::Fork::inspect(&g, &all.plan, &all.async_kernels)?;
    assert_eq!(fork.snapshots, BTreeSet::from([src]));
    assert_eq!(fork.publish, BTreeSet::from([2]));
    assert_eq!(fork.internal_reads, 2);
    assert!(!fork.snapshots.contains(&scratch));
    assert_eq!(fork.bytes, 3 * SIZE);
    assert_eq!(fork.upload_bytes, SIZE);
    assert_eq!(fork.return_bytes, SIZE);
    let joined = all
        .plan
        .passes
        .iter()
        .find(|p| p.index == consumer)
        .ok_or("missing consumer")?;
    assert_eq!(joined.waits, ids);
    assert!(all.primary.is_empty());
    let part = choose(SIZE)?;
    assert_eq!(part.async_kernels.len(), 1);
    assert_eq!(part.async_kernels[0].pass, ids[2]);
    assert_eq!(part.primary.len(), 2);
    assert_eq!(
        part.plan
            .passes
            .iter()
            .filter(|p| p.on_compute)
            .map(|p| p.index)
            .collect::<Vec<_>>(),
        [ids[2]]
    );
    let small = choose(SIZE - 1)?;
    assert!(small.async_kernels.is_empty());
    assert_eq!(small.primary.len(), 3);
    assert!(
        small
            .plan
            .passes
            .iter()
            .all(|p| !p.on_compute && p.waits.is_empty())
    );
    Ok(())
}

fn paint(enc: &mut wgpu::CommandEncoder, view: &wgpu::TextureView) {
    drop(enc.begin_render_pass(&wgpu::RenderPassDescriptor {
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            resolve_target: None,
            depth_slice: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::BLUE),
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    }));
}

#[test]
#[ignore = "requires independent compute and GPU readback"]
fn rdg_linked_chain_forwards_storage_across_shader_and_region_boundaries()
-> Result<(), Box<dyn std::error::Error>> {
    let (_device, lane) = pollster::block_on(crate::RenderDevice::request_with_compute(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let (d, q) = lane.gpu();
    let Example {
        graph: g,
        src,
        dst,
        color,
        ids,
        consumer,
        result,
        ..
    } = example()?;
    let allocate = |usage| {
        d.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            usage,
            size: SIZE,
            mapped_at_creation: false,
        })
    };
    use wgpu::BufferUsages as U;
    let input = allocate(U::STORAGE | U::COPY_SRC | U::COPY_DST);
    let restricted = allocate(U::STORAGE | U::COPY_DST);
    let output = allocate(U::MAP_READ | U::COPY_DST);
    let make = |budget| {
        let mut a = TimedArena::new(d, q, &g, None)?;
        a.import_buffer(src, &input)?;
        a.import_buffer(dst, &output)?;
        a.into_automatic(&lane, budget)
    };
    let mut full = make(3 * SIZE)?;
    let mut partial = make(SIZE)?;
    let mut serial = make(SIZE - 1)?;
    if lane.independent() {
        assert_eq!(full.compute_candidates().collect::<Vec<_>>(), ids);
        assert_eq!(full.join_points().collect::<Vec<_>>(), [(consumer, 3)]);
        assert_eq!(full.private_bytes(), 3 * SIZE);
        assert_eq!(full.transfer_bytes(), (SIZE, SIZE));
        assert_eq!(partial.compute_candidates().collect::<Vec<_>>(), [ids[2]]);
    }
    assert!(!serial.independent());
    d.poll(wgpu::PollType::wait_indefinitely())?;
    let mut native = 0;
    for frame in 0..24u32 {
        let exec = match frame % 6 {
            3 => &mut partial,
            4 => &mut serial,
            _ => &mut full,
        };
        let ordinary = frame % 6 == 5;
        let source = if ordinary { &restricted } else { &input };
        exec.import_buffer(src, source)?;
        let data = (0..1024u32).map(|i| i + 100003 * frame).collect::<Vec<_>>();
        q.write_buffer(
            source,
            0,
            &data
                .iter()
                .flat_map(|v| v.to_le_bytes())
                .collect::<Vec<_>>(),
        );
        let policy = match frame % 6 {
            0 => QueuePolicy::Serial,
            1 => QueuePolicy::GraphicsFirst,
            _ => QueuePolicy::Overlap,
        };
        let mut calls = 0;
        let (submit, report) = crate::rdg::capture(|| {
            exec.submit(policy, |p, b, e| {
                calls += 1;
                if p.index == consumer {
                    e.copy_buffer_to_buffer(b.buffer(result)?, 0, b.buffer(dst)?, 0, SIZE);
                } else {
                    assert_eq!(p.pipe, Pipe::Graphics);
                    paint(e, &b.texture(color)?.create_view(&Default::default()));
                }
                Ok(())
            })
        });
        submit?;
        assert_eq!(calls, 4);
        let independent = exec.independent() && !ordinary && policy != QueuePolicy::Serial;
        assert_eq!(exec.used_independent(), independent);
        native += usize::from(independent);
        let (_, plan) = report
            .graphs
            .iter()
            .find(|(n, _)| n == "queue submission")
            .ok_or("missing queue capture")?;
        assert_eq!(
            plan.passes.iter().filter(|p| p.on_compute).count(),
            if independent {
                exec.compute_candidates().count()
            } else {
                0
            }
        );
        if !independent {
            assert!(plan.passes.iter().all(|p| p.waits.is_empty()));
        }
        let (tx, rx) = std::sync::mpsc::channel();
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
            let x = data[i];
            let fold = (x * 3 + 17).wrapping_mul(x) ^ 0x1367;
            let value = if i % 3 == 1 {
                fold.wrapping_mul(7).wrapping_add(13)
            } else {
                fold
            };
            assert_eq!(u32::from_le_bytes(*word), value, "frame {frame} word {i}");
        }
        output.unmap();
        exec.poll();
    }
    println!(
        "chain backend={:?} private={} upload={} return={} native={native}",
        d.adapter_info().backend,
        full.private_bytes(),
        full.transfer_bytes().0,
        full.transfer_bytes().1
    );
    if lane.independent() {
        assert_eq!(native, 12);
    }
    Ok(())
}
const UNPACK: &str = r#"
fn shade(p:vec2u)->vec4f {
    let v=state[p.y*64u+p.x];
    return vec4f(f32(v&255u),f32((v>>8u)&255u),f32((v>>16u)&255u),f32(v>>24u))/255.;
}
"#;

#[test]
#[ignore = "requires queue timing and texture readback"]
fn rdg_linked_draws_bypass_only_the_private_outputs_and_preserve_rebindings()
-> Result<(), Box<dyn std::error::Error>> {
    let (_device, lane) = pollster::block_on(crate::RenderDevice::request_with_compute(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let (d, q) = lane.gpu();
    use wgpu::BufferUsages as U;
    let input = |label| {
        d.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: SIZE,
            usage: U::STORAGE | U::COPY_DST | U::COPY_SRC,
            mapped_at_creation: false,
        })
    };
    let sources = [input("even"), input("odd")];
    let out = d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 3 * SIZE,
        usage: U::MAP_READ | U::COPY_DST,
        mapped_at_creation: false,
    });
    for raw in [false, true] {
        let mut frame = FrameGraph::default();
        let Example {
            mut graph,
            src,
            dst,
            scratch,
            result,
            color,
            consumer,
            ..
        } = example()?;
        graph.export(scratch)?;
        graph.export(result)?;
        let kind = Kind::Buffer { bytes: SIZE };
        let dropped = frame.resource("unused readback", kind, false);
        let scene = frame.link("simulation", &graph, &[(dst, dropped)])?;
        let src = scene.resource(src)?;
        let scratch = scene.resource(scratch)?;
        let result = scene.resource(result)?;
        let color = scene.resource(color)?;
        let read = frame.resource("pixels", Kind::Buffer { bytes: 3 * SIZE }, true);
        let mut outputs = Vec::new();
        for (k, source) in [scratch, result, result].into_iter().enumerate() {
            if raw && k == 0 {
                frame.pass(
                    "opaque reader",
                    Pipe::Copy,
                    [
                        scratch.all(Access::CopySrc),
                        read.at(0..SIZE, Access::CopyDst),
                    ],
                    true,
                );
                outputs.push(None);
                continue;
            }
            let mut display = FrameGraph::default();
            let state = display.resource("input", kind, true);
            let target = display.resource(
                "display",
                Kind::Image {
                    size: [64, 16],
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    mips: 1,
                    layers: 1,
                },
                false,
            );
            display.storage_draw("unpack", state, target, UNPACK)?;
            display.export(target)?;
            let linked = frame.link(&format!("display {k}"), &display, &[(state, source)])?;
            let target = linked.resource(target)?;
            let offset = k as u64 * SIZE;
            frame.pass(
                "pixels to host",
                Pipe::Copy,
                [
                    target.all(Access::CopySrc),
                    read.at(offset..offset + SIZE, Access::CopyDst),
                ],
                true,
            );
            outputs.push(Some(target));
        }
        let mut base = TimedArena::new(d, q, &frame, None)?;
        base.import_buffer(read, &out)?;
        let mut exec = base.into_automatic(&lane, 3 * SIZE)?;
        assert!(
            exec.arena()
                .plan()
                .culled
                .iter()
                .any(|p| p.0 == scene.pass(consumer).unwrap())
        );
        if lane.independent() {
            assert!(exec.independent());
            assert_eq!(exec.transfer_bytes(), (SIZE, if raw { SIZE } else { 0 }));
            assert_eq!(exec.region.direct.len(), if raw { 1 } else { 2 });
        }
        d.poll(wgpu::PollType::wait_indefinitely())?;
        let mut direct_frames = 0;
        for round in 0..12 {
            let storage = &sources[round % 2];
            exec.import_buffer(src, storage)?;
            let initial = round as u32 * 9301;
            let data = (0..1024u32)
                .flat_map(|i| (i + initial).to_le_bytes())
                .collect::<Vec<_>>();
            q.write_buffer(storage, 0, &data);
            exec.bridge = round % 4 == 1;
            let policy = match round % 4 {
                0 => QueuePolicy::Serial,
                3 => QueuePolicy::GraphicsFirst,
                _ => QueuePolicy::Overlap,
            };
            let mut calls = 0;
            let (work, report) =
                crate::rdg::capture(|| -> Result<(), Box<dyn std::error::Error>> {
                    exec.submit(policy, |pass, b, e| {
                        calls += 1;
                        if pass.name.ends_with("independent graphics") {
                            paint(e, &b.texture(color)?.create_view(&Default::default()));
                        } else if pass.name == "opaque reader" {
                            e.copy_buffer_to_buffer(
                                b.buffer(scratch)?,
                                0,
                                b.buffer(read)?,
                                0,
                                SIZE,
                            );
                        } else {
                            assert_eq!(pass.name, "pixels to host");
                            let copy = pass
                                .uses
                                .iter()
                                .find(|u| u.access == Access::CopyDst)
                                .ok_or("missing readback")?;
                            let index = (copy.range.start / SIZE) as usize;
                            let image = b.texture(outputs[index].ok_or("missing image")?)?;
                            e.copy_texture_to_buffer(
                                image.as_image_copy(),
                                wgpu::TexelCopyBufferInfo {
                                    buffer: b.buffer(read)?,
                                    layout: wgpu::TexelCopyBufferLayout {
                                        offset: copy.range.start,
                                        bytes_per_row: Some(256),
                                        rows_per_image: Some(16),
                                    },
                                },
                                image.size(),
                            );
                        }
                        Ok(())
                    })?;
                    d.poll(wgpu::PollType::wait_indefinitely())?;
                    exec.poll();
                    Ok(())
                });
            work?;
            assert_eq!(calls, 6);
            let split = lane.independent() && policy != QueuePolicy::Serial;
            assert_eq!(exec.used_independent(), split);
            let direct = split && !exec.bridge;
            direct_frames += usize::from(direct);
            assert_eq!(exec.used_direct(), direct);
            assert!(report.issues.is_empty(), "{:?}", report.issues);
            let info = report
                .events
                .iter()
                .find(|v| v["type"] == "queue_plan")
                .ok_or("missing decision")?;
            let copied = if !split {
                0
            } else if !direct {
                2 * SIZE
            } else if raw {
                SIZE
            } else {
                0
            };
            assert_eq!(info["return_bytes"], copied);
            if round == 2
                && let Some(dir) = std::env::var_os("XRACK_RDG_CAPTURE_DIR")
            {
                let root = std::path::PathBuf::from(dir);
                let name = if raw { "mixed-chain" } else { "direct-chain" };
                std::fs::write(root.join(format!("{name}.json")), report.json().to_string())?;
                std::fs::write(root.join(format!("{name}.html")), report.html())?;
            }
            let (tx, rx) = std::sync::mpsc::channel();
            out.slice(..).map_async(wgpu::MapMode::Read, move |v| {
                let _ = tx.send(v);
            });
            d.poll(wgpu::PollType::wait_indefinitely())?;
            rx.recv()??;
            for (offset, word) in out
                .slice(..)
                .get_mapped_range()?
                .as_chunks::<4>()
                .0
                .iter()
                .enumerate()
            {
                let i = (offset % 1024) as u32;
                let v = i + initial;
                let a = v * 3 + 17;
                let b = a.wrapping_mul(v) ^ 0x1367;
                let expected = if offset < 1024 {
                    a
                } else if i % 3 == 1 {
                    b.wrapping_mul(7).wrapping_add(13)
                } else {
                    b
                };
                assert_eq!(
                    u32::from_le_bytes(*word),
                    expected,
                    "word {offset} on frame {round}"
                );
            }
            out.unmap();
        }
        println!(
            "chain backend={:?} draw raw={raw} direct={direct_frames} copies={:?}",
            d.adapter_info().backend,
            exec.transfer_bytes()
        );
        if lane.independent() {
            assert_eq!(direct_frames, 6);
        }
    }
    Ok(())
}
