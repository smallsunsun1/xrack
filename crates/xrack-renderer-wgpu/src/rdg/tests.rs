use super::*;

/// Keep one standard offscreen device for graph tests. Resource graphs,
/// encoders and renderers are per case. Tests of device creation, native
/// queue negotiation and explicit device shutdown use their own devices.
#[cfg(not(target_family = "wasm"))]
pub(super) fn renderer() -> Result<crate::Renderer, String> {
    static DEVICE: std::sync::OnceLock<Result<crate::RenderDevice, String>> =
        std::sync::OnceLock::new();
    let gpu = DEVICE
        .get_or_init(|| {
            pollster::block_on(crate::RenderDevice::request(
                wgpu::Instance::new(
                    wgpu::InstanceDescriptor::new_without_display_handle_from_env(),
                ),
                None,
            ))
        })
        .clone()?;
    crate::Renderer::with_device(gpu)
}
fn image() -> Kind {
    Kind::Image {
        size: [64, 64],
        layers: 2,
        mips: 2,
        format: wgpu::TextureFormat::Rgba8Unorm,
    }
}
#[test]
fn rdg_versions_hazards_culling_and_invalid_ranges() -> Result<(), String> {
    use Access::*;
    let mut g = FrameGraph::default();
    let a = g.resource("A", image(), false);
    let b = g.resource("B", image(), false);
    let old = g.pass("overwritten", Pipe::Graphics, [a.all(Color)], false);
    let first = g.pass("geometry", Pipe::Graphics, [a.all(Color)], false);
    let reader = g.pass(
        "filter",
        Pipe::Compute,
        [a.at(0..1, Sample), b.all(StorageWrite)],
        false,
    );
    let layer = g.pass("different layer", Pipe::Graphics, [a.at(2..3, Color)], true);
    let next = g.pass("rewrite", Pipe::Graphics, [a.at(0..1, Color)], true);
    g.export(b)?;
    let plan = g.compile(true)?;
    let task = |id| plan.passes.iter().find(|p| p.index == id).unwrap();
    assert!(!plan.passes.iter().any(|p| p.index == old));
    assert_eq!(task(reader).waits, [first]);
    assert!(task(layer).waits.is_empty());
    assert_eq!(task(next).waits, [reader]);
    assert!(task(next).dependencies.contains(&first));
    assert!(
        task(reader)
            .barriers
            .iter()
            .any(|t| t.from == Some(Color) && t.to == Sample && t.range == (0..1))
    );
    assert!(g.depends_on(first, next).is_err());
    let mut bad = g.clone();
    bad.pass("bad index", Pipe::Compute, [a.at(3..5, Sample)], true);
    assert!(bad.compile(false).is_err());
    let mut bad = g.clone();
    bad.pass(
        "conflict",
        Pipe::Compute,
        [a.at(0..2, Sample), a.at(1..2, StorageWrite)],
        true,
    );
    assert!(bad.compile(false).is_err());
    let mut bad = FrameGraph::default();
    let partial = bad.resource("partial", Kind::Buffer { bytes: 256 }, false);
    bad.pass("fill", Pipe::Copy, [partial.at(0..32, CopyDst)], false);
    bad.pass(
        "gap",
        Pipe::Compute,
        [partial.at(24..48, StorageRead)],
        true,
    );
    assert!(bad.compile(false).is_err());
    Ok(())
}
#[test]
fn rdg_aot_submission_masks_and_imports() -> Result<(), String> {
    for mask in 0..512 {
        let schedule = submit::order(mask);
        let stages = schedule.map_or_else(|| submission_order(), SubmissionOrder::stages);
        assert_eq!(submit::frame(stages, mask)?.passes.len(), 9);
    }
    Ok(())
}
#[test]
#[cfg(not(target_family = "wasm"))]
#[ignore = "requires an adapter"]
fn rdg_parallel_recording_reuses_transients_and_matches_one_encoder()
-> Result<(), Box<dyn std::error::Error>> {
    let renderer = crate::rdg::tests::renderer()?;
    let (d, q) = (&renderer.device, &renderer.queue);
    let mut g = FrameGraph::default();
    let [src, a, b, c, dst] = ["src", "a", "b", "c", "dst"]
        .map(|n| g.resource(n, Kind::Buffer { bytes: 1024 }, n == "src" || n == "dst"));
    let edges = [(src, a), (a, b), (b, c), (c, dst)];
    for (i, (x, y)) in edges.iter().enumerate() {
        g.pass(
            format!("copy {i}"),
            Pipe::Copy,
            [x.all(Access::CopySrc), y.all(Access::CopyDst)],
            false,
        );
    }
    let mut arena = Arena::new(d, &g)?;
    assert_eq!(
        (arena.plan().logical_bytes, arena.plan().allocated_bytes),
        (3072, 2048)
    );
    assert_eq!(
        arena.plan().lifetime(a).unwrap().slot,
        arena.plan().lifetime(c).unwrap().slot
    );
    let create = |usage| {
        d.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 1024,
            usage,
            mapped_at_creation: false,
        })
    };
    let input = create(wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST);
    let read = create(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ);
    arena.import_buffer(src, &input)?;
    assert!(arena.import_buffer(dst, &input).is_err());
    arena.import_buffer(dst, &read)?;
    let record = |p: &Scheduled, bindings: Bindings<'_>, cmd: &mut wgpu::CommandEncoder| {
        let (x, y) = edges[p.index];
        cmd.copy_buffer_to_buffer(bindings.buffer(x)?, 0, bindings.buffer(y)?, 0, 1024);
        Ok::<(), String>(())
    };
    for n in [1, 2, 4] {
        let pattern = vec![n as u8; 1024];
        q.write_buffer(&input, 0, &pattern);
        if n == 1 {
            let mut encoder = d.create_command_encoder(&Default::default());
            arena.encode(&mut encoder, record)?;
            q.submit([encoder.finish()]);
        } else {
            q.submit(arena.record_parallel(n, record)?);
        }
        let (tx, rx) = std::sync::mpsc::channel();
        read.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        d.poll(wgpu::PollType::wait_indefinitely())?;
        rx.recv()??;
        assert_eq!(&read.slice(..).get_mapped_range()?[..], &pattern);
        read.unmap();
    }
    println!(
        "RDG scratch logical={} allocated={} parallel=1,2,4",
        arena.plan().logical_bytes,
        arena.plan().allocated_bytes
    );
    Ok(())
}

#[cfg(not(target_family = "wasm"))]
#[test]
#[ignore = "requires a graphics adapter"]
fn rdg_compute_lane_matches_serial_and_waits_for_result() -> Result<(), Box<dyn std::error::Error>>
{
    let (gpu, lane) = pollster::block_on(crate::RenderDevice::request_with_compute(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let renderer = crate::Renderer::with_device(gpu)?;
    let (device, queue) = (&renderer.device, &renderer.queue);
    let mut graph = FrameGraph::default();
    let data = graph.resource("generated", Kind::Buffer { bytes: 4096 }, false);
    let producer = graph.pass(
        "fill",
        Pipe::Compute,
        [data.all(Access::StorageWrite)],
        false,
    );
    graph.pass("independent graphics", Pipe::Graphics, [], true);
    graph.pass("readback", Pipe::Copy, [data.all(Access::CopySrc)], true);
    let serial = ComputeLane::serial(device, queue);
    let shader = "@group(0) @binding(0) var<storage,read_write> result: array<u32>;
        @compute @workgroup_size(64) fn main(@builtin(global_invocation_id) id:vec3u) {
            result[id.x]=id.x*7u+3u;
        }";
    for engine in [&serial, &lane] {
        let plan = graph.compile(engine.independent())?;
        let job = engine.launch(&plan, producer, shader, [16, 1, 1])?;
        assert_eq!(job.independent(), engine.independent());
        println!(
            "RDG backend={:?} secondary={} waits={:?}",
            device.adapter_info().backend,
            job.independent(),
            plan.passes[2].waits
        );
        // Submit unrelated work before joining the producer.
        let color = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 128,
                height: 128,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = color.create_view(&Default::default());
        let mut enc = device.create_command_encoder(&Default::default());
        drop(enc.begin_render_pass(&wgpu::RenderPassDescriptor {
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
        queue.submit([enc.finish()]);
        let original = job.allocation()?.clone();
        let output = job.join()?;
        assert_eq!(
            output, original,
            "a join must publish the producer allocation"
        );
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 4096,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&output, 0, &staging, 0, 4096);
        queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        staging.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        device.poll(wgpu::PollType::wait_indefinitely())?;
        rx.recv()??;
        for (n, bytes) in staging
            .slice(..)
            .get_mapped_range()?
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
        {
            assert_eq!(u32::from_ne_bytes(*bytes), n as u32 * 7 + 3);
        }
    }
    Ok(())
}

#[test]
fn rdg_rejects_foreign_resources_and_preserves_imported_writes() -> Result<(), String> {
    let mut graph = FrameGraph::default();
    let a = graph.resource("a", Kind::Buffer { bytes: 32 }, true);
    let mut other = FrameGraph::default();
    let b = other.resource("b", Kind::Buffer { bytes: 32 }, true);
    assert!(graph.export(b).is_err());
    graph.pass("store", Pipe::Copy, [a.all(Access::CopyDst)], false);
    let p = graph.compile(false)?;
    assert_eq!(p.passes.len(), 1);
    assert!(p.lifetime(b).is_none());
    graph.pass("foreign", Pipe::Copy, [b.all(Access::CopySrc)], true);
    assert!(graph.compile(false).is_err());
    Ok(())
}
#[cfg(not(target_family = "wasm"))]
#[test]
#[ignore = "requires an adapter"]
fn rdg_capture_includes_submission_and_actual_images() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::{Color, Length, Node, Value};
    let mut renderer = crate::rdg::tests::renderer()?;
    let mut root = Node::new("Window", None);
    let mut scene = Node::new("SceneView3D", Some("capture"));
    scene.properties.insert("width", Length(640.).into());
    scene.properties.insert("height", Length(360.).into());
    scene
        .properties
        .insert("scene-background", Value::Color(Color(0xe08040ff)));
    let mut selected = Vec::new();
    let mut handles = Vec::new();
    for (name, source) in [
        (
            "gain",
            "fn scene_effect(uv:vec2f)->vec4f{return scene_color(uv)*vec4f(0.8,1.,1.,1.);}",
        ),
        (
            "swap",
            "fn scene_effect(uv:vec2f)->vec4f{return scene_color(uv).grba;}",
        ),
        (
            "mix",
            "fn scene_effect(uv:vec2f)->vec4f{return 0.5*scene_original_color(uv)+0.5*scene_color(uv).bgra;}",
        ),
    ] {
        let graph =
            crate::RenderFeature::new("out", [crate::RenderFeaturePass::new("out", source)])?;
        handles.push(crate::register_render_feature(name, graph)?);
        selected.push(name.to_owned());
    }
    scene
        .properties
        .insert("render-extensions", Value::StringList(selected));
    root.children.push(scene);
    let samples = crate::GpuPassCapture::default();
    samples.sample(&mut renderer, 1, 1);
    let (shot, mut report) =
        capture(|| renderer.snapshot(&root, 640, 360, 1., &Default::default()));
    assert_eq!(shot?.rgba.len(), 640 * 360 * 4);
    renderer.device.poll(wgpu::PollType::wait_indefinitely())?;
    renderer.poll_viewport_gpu_timing();
    let intervals = report.attach_gpu(&samples, 1);
    println!("RDG GPU intervals {intervals}");
    let names: Vec<_> = report.graphs.iter().map(|(s, _)| s.as_str()).collect();
    println!("RDG scopes {names:?}");
    assert!(names.contains(&"submission") && names.contains(&"recorded effect images"));
    let (_, frame) = report
        .graphs
        .iter()
        .find(|(name, _)| name == "frame attachments")
        .ok_or("missing frame graph")?;
    let effects = frame
        .passes
        .iter()
        .filter(|p| matches!(p.name.as_str(), "XRack scene effect" | "XRS neighborhood"))
        .collect::<Vec<_>>();
    assert!(
        !effects.is_empty() && effects.iter().all(|p| !p.dependencies.is_empty()),
        "{frame:?}"
    );
    assert!(!report.timings.samples.is_empty());
    assert_eq!(report.json()["format"], "xrack.rdg.v4");
    assert!(report.issues.is_empty(), "{:?}", report.issues);
    assert!(report.html().contains("recorded effect images"));
    report.save_test("insights")?;
    Ok(())
}

#[cfg(not(target_family = "wasm"))]
#[test]
#[ignore = "requires an adapter"]
fn rdg_mip_transitions_and_texture_slots() -> Result<(), Box<dyn std::error::Error>> {
    let renderer = crate::rdg::tests::renderer()?;
    let mut graph = FrameGraph::default();
    let a = graph.resource("a", image(), false);
    let b = graph.resource("b", image(), false);
    for id in [a, b] {
        for mip in 0..4 {
            graph.pass(
                format!("paint {mip}"),
                Pipe::Graphics,
                [id.at(mip..mip + 1, Access::Color)],
                true,
            );
        }
    }
    graph.export(b)?;
    let arena = Arena::new(&renderer.device, &graph)?;
    assert_eq!(arena.plan().slots.len(), 1);
    let mut enc = renderer.device.create_command_encoder(&Default::default());
    arena.encode(&mut enc, |pass, bindings, enc| {
        let id = if pass.index < 4 { a } else { b };
        let view = bindings
            .texture(id)?
            .create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_mip_level: (pass.index % 2) as u32,
                mip_level_count: Some(1),
                base_array_layer: ((pass.index % 4) / 2) as u32,
                array_layer_count: Some(1),
                ..Default::default()
            });
        drop(enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::RED),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        }));
        Ok(())
    })?;
    renderer.queue.submit([enc.finish()]);
    renderer.device.poll(wgpu::PollType::wait_indefinitely())?;
    assert!(arena.output_texture(a).is_none() && arena.output_texture(b).is_some());
    Ok(())
}

#[test]
fn rdg_two_lanes_need_a_proof_for_every_reader_and_new_owner() -> Result<(), String> {
    use Access::*;
    let mut graph = FrameGraph::default();
    let a = graph.resource("first", Kind::Buffer { bytes: 256 }, false);
    let b = graph.resource("second", Kind::Buffer { bytes: 256 }, false);
    graph.pass("produce", Pipe::Compute, [a.all(StorageWrite)], false);
    let left = graph.pass(
        "graphics reader",
        Pipe::Graphics,
        [a.all(StorageRead)],
        true,
    );
    graph.pass("compute reader", Pipe::Compute, [a.all(StorageRead)], true);
    let next = graph.pass("reuse", Pipe::Compute, [b.all(StorageWrite)], true);
    assert_eq!(graph.compile(true)?.slots.len(), 2);
    assert_eq!(graph.compile(false)?.slots.len(), 1);
    graph.depends_on(next, left)?;
    let plan = graph.compile(true)?;
    assert_eq!(plan.slots.len(), 1);
    assert_eq!(plan.passes[3].waits, [left]);
    assert_eq!(plan.passes[3].barriers[0].alias, Some(a));

    // The first new range has a causal predecessor but the second range
    // starts on an independent lane. Both must be safe before reusing A.
    let mut g = FrameGraph::default();
    let a = g.resource("a", Kind::Buffer { bytes: 256 }, false);
    let b = g.resource("b", Kind::Buffer { bytes: 256 }, false);
    let old = g.pass("prior", Pipe::Graphics, [a.all(StorageWrite)], true);
    g.pass("lo", Pipe::Graphics, [b.at(0..128, StorageWrite)], true);
    let hi = g.pass("hi", Pipe::Compute, [b.at(128..256, StorageWrite)], true);
    assert_eq!(g.compile(true)?.slots.len(), 2);
    g.depends_on(hi, old)?;
    assert_eq!(g.compile(true)?.slots.len(), 1);
    Ok(())
}

#[test]
fn rdg_packing_keeps_observable_boundaries_and_versions() -> Result<(), String> {
    let mut g = FrameGraph::default();
    let x = g.resource("history", Kind::Buffer { bytes: 64 }, true);
    let y = g.resource("scratch", Kind::Buffer { bytes: 64 }, false);
    let first = g.pass(
        "read old",
        Pipe::Compute,
        [x.all(Access::StorageRead), y.all(Access::StorageWrite)],
        false,
    );
    let second = g.pass(
        "external write",
        Pipe::Compute,
        [x.all(Access::StorageWrite)],
        false,
    );
    let third = g.pass(
        "finish",
        Pipe::Graphics,
        [y.all(Access::StorageRead), x.all(Access::StorageRead)],
        true,
    );
    let p = g.compile_packed(false, Some(64))?;
    assert_eq!(
        p.passes.iter().map(|v| v.index).collect::<Vec<_>>(),
        [first, second, third]
    );
    assert!(p.passes[1].dependencies.contains(&first));
    assert!(p.passes[2].dependencies.contains(&second));
    assert!(g.compile_packed(false, Some(63)).is_err());
    Ok(())
}

#[cfg(not(target_family = "wasm"))]
#[test]
#[ignore = "requires a graphics adapter"]
fn rdg_packed_gpu_branches_match_reference() -> Result<(), Box<dyn std::error::Error>> {
    let renderer = crate::rdg::tests::renderer()?;
    let (d, q) = (&renderer.device, &renderer.queue);
    const BLOCK: u64 = 1024 * 1024;
    let mut g = FrameGraph::default();
    let input = g.resource("input", Kind::Buffer { bytes: 4 * BLOCK }, true);
    let output = g.resource("readback", Kind::Buffer { bytes: 16 }, true);
    let mut temps = vec![];
    let mut sums = vec![];
    for i in 0..4 {
        let tmp = g.resource(format!("copy {i}"), Kind::Buffer { bytes: BLOCK }, false);
        g.pass(
            format!("produce {i}"),
            Pipe::Copy,
            [
                input.at(i * BLOCK..(i + 1) * BLOCK, Access::CopySrc),
                tmp.all(Access::CopyDst),
            ],
            false,
        );
        temps.push(tmp);
    }
    for (i, &t) in temps.iter().enumerate() {
        let sum = g.resource(format!("head {i}"), Kind::Buffer { bytes: 4 }, false);
        g.pass(
            format!("extract {i}"),
            Pipe::Copy,
            [t.at(0..4, Access::CopySrc), sum.all(Access::CopyDst)],
            false,
        );
        sums.push(sum);
    }
    g.pass(
        "join",
        Pipe::Copy,
        sums.iter()
            .map(|s| s.all(Access::CopySrc))
            .chain([output.all(Access::CopyDst)]),
        false,
    );
    let src = d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 4 * BLOCK,
        usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let dst = d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 16,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    for i in 0..4 {
        q.write_buffer(&src, i * BLOCK, &[i as u8 + 1; 4]);
    }
    let mut baseline = Arena::new(d, &g)?;
    let mut packed = Arena::packed(d, &g, Some(BLOCK + 16))?;
    if std::env::var_os("XRACK_RDG_PACK_REPORT").is_some() {
        let mut samples = [Vec::new(), Vec::new()];
        for round in 0..120 {
            for mode in [round % 2, 1 - round % 2] {
                let start = std::time::Instant::now();
                let candidate = if mode == 0 {
                    g.compile(false)?
                } else {
                    g.compile_packed(false, None)?
                };
                let ns = start.elapsed().as_nanos();
                std::hint::black_box(candidate);
                if round >= 20 {
                    samples[mode].push(ns);
                }
            }
        }
        for (mode, rows) in samples.iter_mut().enumerate() {
            rows.sort_unstable();
            println!(
                "packing_compile_ns,{mode},{},{}",
                (rows[49] + rows[50]) / 2,
                rows[94]
            );
        }
    }
    let plan = packed.plan();
    assert_eq!(baseline.plan().allocated_bytes, 4 * BLOCK + 16);
    assert_eq!(plan.baseline_bytes, baseline.plan().allocated_bytes);
    assert_eq!(plan.allocated_bytes, BLOCK + 16);
    assert_eq!(plan.lower_bound_bytes, Some(BLOCK + 16));
    assert!(plan.minimum_storage_proven());
    assert!(Arena::packed(d, &g, Some(BLOCK + 15)).is_err());
    println!(
        "RDG pack {} -> {} bytes, {} schedules, order {:?}",
        plan.baseline_bytes,
        plan.allocated_bytes,
        plan.schedules_tested,
        plan.passes.iter().map(|v| v.index).collect::<Vec<_>>()
    );
    if let Some(path) = std::env::var_os("XRACK_RDG_PACK_REPORT") {
        let (_, report) = capture(|| {
            observe("Original", baseline.plan());
            observe("Packed", plan)
        });
        std::fs::write(path, report.html())?;
    }
    for arena in [&mut baseline, &mut packed] {
        arena.import_buffer(input, &src)?;
        arena.import_buffer(output, &dst)?;
        let mut encoder = d.create_command_encoder(&Default::default());
        arena.encode(&mut encoder, |pass, bind, cmd| {
            let i = pass.index;
            if i < 4 {
                cmd.copy_buffer_to_buffer(
                    bind.buffer(input)?,
                    i as u64 * BLOCK,
                    bind.buffer(temps[i])?,
                    0,
                    BLOCK,
                );
            } else if i < 8 {
                cmd.copy_buffer_to_buffer(
                    bind.buffer(temps[i - 4])?,
                    0,
                    bind.buffer(sums[i - 4])?,
                    0,
                    4,
                );
            } else {
                for (k, &s) in sums.iter().enumerate() {
                    cmd.copy_buffer_to_buffer(
                        bind.buffer(s)?,
                        0,
                        bind.buffer(output)?,
                        k as u64 * 4,
                        4,
                    );
                }
            }
            Ok(())
        })?;
        q.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        dst.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        d.poll(wgpu::PollType::wait_indefinitely())?;
        rx.recv()??;
        assert_eq!(
            &dst.slice(..).get_mapped_range()?[..],
            &[1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4]
        );
        dst.unmap();
    }
    Ok(())
}

#[test]
fn rdg_one_way_queue_bound_releases_after_a_return_edge() -> Result<(), String> {
    for (producer, reader) in [
        (Pipe::Compute, Pipe::Graphics),
        (Pipe::Graphics, Pipe::Compute),
    ] {
        let mut g = FrameGraph::default();
        let kind = Kind::Buffer { bytes: 256 };
        let [a, b] = ["first", "second"].map(|name| g.resource(name, kind, false));
        g.pass(
            "first write",
            producer,
            [a.all(Access::StorageWrite)],
            false,
        );
        let first = g.pass("first read", reader, [a.all(Access::StorageRead)], true);
        let next = g.pass(
            "second write",
            producer,
            [b.all(Access::StorageWrite)],
            false,
        );
        g.pass("second read", reader, [b.all(Access::StorageRead)], true);
        let independent = g.compile_packed(true, None)?;
        assert_eq!(independent.lower_bound_bytes, Some(512));
        assert_eq!(independent.slots.len(), 2);
        assert_eq!(independent.schedules_tested, 1);
        assert_eq!(g.compile_packed(false, None)?.allocated_bytes, 256);
        g.depends_on(next, first)?;
        let joined = g.compile_packed(true, Some(256))?;
        assert_eq!(joined.lower_bound_bytes, Some(256));
        assert_eq!(joined.slots.len(), 1);
        assert_eq!(joined.passes[2].waits, [first]);
    }
    Ok(())
}

#[test]
fn rdg_storage_floor_is_a_bound_not_a_guessed_optimum() -> Result<(), String> {
    use Access::*;
    let kind = Kind::Buffer { bytes: 64 };
    let mut graph = FrameGraph::default();
    let [a, b, c] = ["a", "b", "c"].map(|name| graph.resource(name, kind, false));
    for id in [a, b, c] {
        graph.pass("producer", Pipe::Compute, [id.all(StorageWrite)], false);
    }
    for (x, y) in [(a, b), (b, c), (a, c)] {
        graph.pass(
            "consumer",
            Pipe::Graphics,
            [x.all(StorageRead), y.all(StorageRead)],
            true,
        );
    }
    let plan = graph.compile_packed(false, None)?;
    assert_eq!(plan.lower_bound_bytes, Some(128));
    assert_eq!(plan.allocated_bytes, 192);
    assert!(!plan.minimum_storage_proven());
    let separate = graph.compile_packed(true, None)?;
    assert_eq!(separate.lower_bound_bytes, Some(192));
    assert!(separate.minimum_storage_proven());
    assert_eq!(separate.schedules_tested, 1);
    assert!(
        graph
            .compile_packed(false, Some(128))
            .unwrap_err()
            .contains("best verified")
    );
    for id in [a, b, c] {
        graph.export(id)?;
    }
    let pinned = graph.compile_packed(false, None)?;
    assert!(pinned.minimum_storage_proven());
    assert_eq!(pinned.schedules_tested, 1);
    Ok(())
}

#[cfg(not(target_family = "wasm"))]
#[test]
#[ignore = "requires a native GPU"]
fn rdg_profiled_worker_recording_matches_serial() -> Result<(), Box<dyn std::error::Error>> {
    let renderer = crate::rdg::tests::renderer()?;
    let (d, q) = (&renderer.device, &renderer.queue);
    const PASSES: u64 = 24;
    let mut graph = FrameGraph::default();
    let source = graph.resource("input", Kind::Buffer { bytes: PASSES * 4 }, true);
    let result = graph.resource("out", Kind::Buffer { bytes: PASSES * 4 }, true);
    for i in 0..PASSES {
        let range = i * 4..i * 4 + 4;
        graph.pass(
            format!("span {i}"),
            Pipe::Copy,
            [
                source.at(range.clone(), Access::CopySrc),
                result.at(range, Access::CopyDst),
            ],
            false,
        );
    }
    let source_buf = d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: PASSES * 4,
        usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let output = d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: PASSES * 4,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut serial = Arena::new(d, &graph)?;
    let mut auto = Arena::new(d, &graph)?;
    for a in [&mut serial, &mut auto] {
        a.import_buffer(source, &source_buf)?;
        a.import_buffer(result, &output)?;
    }
    let commands = |pass: &Scheduled, b: Bindings<'_>, enc: &mut wgpu::CommandEncoder| {
        let off = 4 * pass.index as u64;
        // The first jobs deliberately cost more. The range partitioner
        // must keep their output order even when later jobs finish first.
        for _ in 0..if pass.index < 3 { 160 } else { 20 } {
            enc.copy_buffer_to_buffer(b.buffer(source)?, off, b.buffer(result)?, off, 4);
        }
        Ok::<(), String>(())
    };
    let mut trials = std::collections::BTreeSet::new();
    for i in 0..32 {
        for workers in if i % 2 == 0 { [1, 0] } else { [0, 1] } {
            let bytes = (0..PASSES as u32)
                .flat_map(|n| (n + 100 * i + workers as u32).to_le_bytes())
                .collect::<Vec<_>>();
            q.write_buffer(&source_buf, 0, &bytes);
            let arena = if workers == 0 { &auto } else { &serial };
            let start = std::time::Instant::now();
            let buffers = arena.record_parallel(workers, commands)?;
            let elapsed = start.elapsed().as_nanos();
            if workers == 0 {
                trials.insert(buffers.len());
            }
            println!("workers,{i},{workers},{},{elapsed}", buffers.len());
            q.submit(buffers);
            let (tx, rx) = std::sync::mpsc::channel();
            output.slice(..).map_async(wgpu::MapMode::Read, move |v| {
                let _ = tx.send(v);
            });
            d.poll(wgpu::PollType::wait_indefinitely())?;
            rx.recv()??;
            assert_eq!(&output.slice(..).get_mapped_range()?[..], &bytes);
            output.unmap();
        }
    }
    assert!(trials.contains(&1));
    println!("recording tested {trials:?}");
    Ok(())
}
