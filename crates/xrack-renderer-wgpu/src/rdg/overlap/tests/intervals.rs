use super::*;

const SIZE: u64 = 4096;
const FIRST: &str = "@group(0) @binding(0) var<storage,read_write> v:array<u32>; @compute @workgroup_size(64) fn main(@builtin(global_invocation_id) id:vec3u){v[id.x]=id.x*5u+11u;}";
const NEXT: &str = "@group(0) @binding(0) var<storage,read_write> v:array<u32>; @group(0) @binding(1) var<storage,read> input:array<u32>; @compute @workgroup_size(64) fn main(@builtin(global_invocation_id) id:vec3u){v[id.x]=input[id.x]*7u+3u;}";
struct Fixture {
    graph: FrameGraph,
    target: Resource,
    data: [Resource; 3],
    output: Resource,
}
fn build() -> Result<Fixture, String> {
    let mut graph = FrameGraph::default();
    let target = graph.resource(
        "independent work",
        Kind::Image {
            size: [128, 128],
            format: wgpu::TextureFormat::Rgba8Unorm,
            mips: 1,
            layers: 1,
        },
        false,
    );
    let buf = Kind::Buffer { bytes: SIZE };
    let first = graph.resource("first compute", buf, false);
    let handoff = graph.resource("graphics output", buf, true);
    let second = graph.resource("second compute", buf, false);
    let output = graph.resource("readback", buf, true);
    graph.storage_kernel("generate", FIRST, &[first], [16, 1, 1])?;
    graph.pass(
        "first raster",
        Pipe::Graphics,
        [target.all(Access::Color)],
        true,
    );
    graph.pass(
        "first consumer",
        Pipe::Copy,
        [first.all(Access::CopySrc), handoff.all(Access::CopyDst)],
        false,
    );
    graph.storage_kernel("transform", NEXT, &[second, handoff], [16, 1, 1])?;
    graph.pass(
        "second raster",
        Pipe::Graphics,
        [target.all(Access::Color)],
        true,
    );
    graph.pass(
        "last consumer",
        Pipe::Copy,
        [second.all(Access::CopySrc), output.all(Access::CopyDst)],
        true,
    );
    Ok(Fixture {
        graph,
        target,
        data: [first, handoff, second],
        output,
    })
}

#[test]
fn rdg_disjoint_compute_intervals_respect_joint_scratch_limits() -> Result<(), String> {
    let Fixture {
        mut graph, data, ..
    } = build()?;
    let select = |g: &FrameGraph, staging| -> Result<_, String> {
        let serial = g.compile(false)?;
        let parallel = g.compile(true)?;
        let programs = g.kernels().collect::<Vec<_>>();
        let chosen = automatic::choose(
            g,
            &serial,
            Some(&parallel),
            &programs,
            None,
            u64::MAX,
            staging,
        )?;
        let windows = schedule::Fork::windows(g, &chosen.plan, &chosen.async_kernels)?;
        let scratch = schedule::Scratch::new(g, &windows)?;
        Ok((
            chosen
                .async_kernels
                .iter()
                .map(|s| s.pass)
                .collect::<Vec<_>>(),
            scratch,
            chosen.plan,
        ))
    };
    let (kernels, scratch, plan) = select(&graph, SIZE * 2)?;
    assert_eq!(kernels, [0, 3]);
    assert_eq!(scratch.bytes, SIZE * 2);
    assert_eq!(scratch.kinds.len(), 2);
    assert_eq!(scratch.slots[0][0], scratch.slots[1][0]);
    assert_eq!(plan.passes[2].waits, [0]);
    assert_eq!(plan.passes[5].waits, [3]);
    assert_eq!(select(&graph, 2 * SIZE - 1)?.0, [0]);
    graph.dedicate(data[0])?;
    assert_eq!(select(&graph, 2 * SIZE)?.0.len(), 1);
    assert_eq!(select(&graph, 3 * SIZE)?.1.bytes, 3 * SIZE);
    Ok(())
}

#[test]
#[ignore = "requires a GPU"]
fn rdg_two_queue_forks_reuse_storage_and_preserve_the_primary_handoff()
-> Result<(), Box<dyn std::error::Error>> {
    let Fixture {
        graph,
        target,
        data: [first, handoff, second],
        output,
    } = build()?;
    let renderer = crate::rdg::tests::renderer()?;
    let families = renderer.compute.vulkan_families();
    let d = &renderer.device;
    let out = d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: SIZE,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let raster = graphics(d, 2);
    let scratch = d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: SIZE,
        usage: wgpu::BufferUsages::COPY_DST
            | wgpu::BufferUsages::COPY_SRC
            | wgpu::BufferUsages::STORAGE,
        mapped_at_creation: false,
    });
    renderer
        .queue
        .write_buffer(&scratch, 0, &[0xab; SIZE as usize]);
    let mut exec = renderer.prepare_graph(
        &graph,
        GraphBudget {
            transient: Some(1024 * 1024),
            compute: 2 * SIZE,
            ..Default::default()
        },
    )?;
    exec.import_buffer(output, &out)?;
    exec.import_buffer(handoff, &scratch)?;
    let independent = exec.independent();
    if renderer.compute.independent() {
        assert!(independent);
        assert_eq!(exec.forks().collect::<Vec<_>>(), [None, Some(2)]);
        assert_eq!(exec.join_points().collect::<Vec<_>>(), [(2, 1), (5, 1)]);
        assert_eq!(exec.compute_candidates().collect::<Vec<_>>(), [0, 3]);
        assert_eq!(exec.private_bytes(), SIZE * 2);
    }
    d.poll(wgpu::PollType::wait_indefinitely())?;
    // A callback failure in the last interval must submit no prefix.
    let aborted = exec.submit(QueuePolicy::Overlap, |p, b, e| {
        if p.index == 2 {
            e.clear_buffer(b.buffer(handoff)?, 0, None);
        }
        if p.index == 5 {
            return Err("abort last interval".into());
        }
        Ok(())
    });
    assert_eq!(aborted.err().as_deref(), Some("abort last interval"));
    let mut inspect = d.create_command_encoder(&Default::default());
    inspect.copy_buffer_to_buffer(&scratch, 0, &out, 0, SIZE);
    renderer.queue.submit([inspect.finish()]);
    let (tx, rx) = mpsc::sync_channel(1);
    out.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    d.poll(wgpu::PollType::wait_indefinitely())?;
    rx.recv()??;
    assert!(out.slice(..).get_mapped_range()?.iter().all(|b| *b == 0xab));
    out.unmap();
    let mut timed = 0;
    for iteration in 0..12 {
        let policy = [
            QueuePolicy::Serial,
            QueuePolicy::Overlap,
            QueuePolicy::GraphicsFirst,
        ][iteration % 3];
        let mut callbacks = vec![];
        let (submission, report) = crate::rdg::capture(|| {
            exec.submit(policy, |p, b, e| {
                callbacks.push(p.index);
                match p.index {
                    1 | 4 => {
                        draw_scene(e, b.texture(target)?, &raster);
                    }
                    2 => e.copy_buffer_to_buffer(b.buffer(first)?, 0, b.buffer(handoff)?, 0, SIZE),
                    5 => e.copy_buffer_to_buffer(b.buffer(second)?, 0, b.buffer(output)?, 0, SIZE),
                    _ => return Err("unexpected unmanaged kernel".into()),
                }
                Ok(())
            })
        });
        submission?;
        assert_eq!(callbacks, [1, 2, 4, 5]);
        assert_eq!(
            exec.used_independent(),
            independent && policy != QueuePolicy::Serial
        );
        if exec.used_independent() {
            assert!(
                report
                    .events
                    .iter()
                    .any(|v| v["type"] == "queue_plan" && v["compute_submissions"] == 2)
            );
        }
        let (tx, rx) = mpsc::sync_channel(1);
        out.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        d.poll(wgpu::PollType::wait_indefinitely())?;
        rx.recv()??;
        for (i, &word) in out
            .slice(..)
            .get_mapped_range()?
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
        {
            assert_eq!(u32::from_ne_bytes(word), (i as u32 * 5 + 11) * 7 + 3);
        }
        out.unmap();
        let (sample, later) = crate::rdg::capture(|| exec.poll());
        assert!(
            !later.json()["events"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["type"] == "queues")
        );
        if let Some(sample) = sample
            && independent
        {
            assert_eq!(exec.interval_samples().len(), 2);
            assert_eq!(
                sample.overlap_ns,
                exec.interval_samples()
                    .iter()
                    .map(|v| v.overlap_ns)
                    .sum::<u64>()
            );
            let json = report.json();
            let event = json["events"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["type"] == "queues")
                .ok_or("no queue event")?;
            assert_eq!(event["intervals"].as_array().unwrap().len(), 2);
            assert_eq!(event["gpu_ns"], sample.gpu_ns);
            assert_eq!(event["timing_id"], exec.submitted_timing().unwrap().id());
            if policy == QueuePolicy::Overlap {
                report.save_test("multi-queue")?;
            }
            timed += 1;
        }
    }
    println!(
        "multi-fork {:?} families={families:?} independent={independent} timed={timed}",
        d.adapter_info().backend
    );
    if exec.can_compare() {
        assert!(timed >= 3)
    }
    Ok(())
}
