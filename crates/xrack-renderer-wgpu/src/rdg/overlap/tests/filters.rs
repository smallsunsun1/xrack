//! GPU comparison of linked and materialized image regions. The graphics
//! load is identical for all schedules. Output comparison and mapping are
//! outside the measured submission.
use super::*;
use std::time::Instant;

const FILTERS: [(&str, &str); 3] = [
    (
        "horizontal",
        r#"
fn filter_pixel(p:vec2u)->vec4f{
    let i=vec2i(p);
    return (load_pixel(i-vec2i(1,0))+2.*load_pixel(i)+load_pixel(i+vec2i(1,0)))*0.25;
}"#,
    ),
    (
        "vertical",
        r#"
fn filter_pixel(p:vec2u)->vec4f{
    let i=vec2i(p);
    return (load_pixel(i-vec2i(0,1))+2.*load_pixel(i)+load_pixel(i+vec2i(0,1)))*0.25;
}"#,
    ),
    (
        "grade",
        r#"
fn filter_pixel(p:vec2u)->vec4f{
    let rgb=load_pixel(vec2i(p));
    return vec4f(1.-rgb.z,rgb.x,1.-rgb.y,rgb.a);
}"#,
    ),
];

struct Workload {
    exec: OverlapArena,
    display: Resource,
    output: Resource,
    other: Resource,
    pipeline: wgpu::RenderPipeline,
    result: wgpu::Texture,
}

fn prepare(
    lane: &ComputeLane,
    size: [u32; 2],
    source: &wgpu::Texture,
    materialize: bool,
    graphics_load: u32,
) -> Result<Workload, String> {
    let (d, q) = lane.gpu();
    let mut graph = FrameGraph::default();
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let kind = Kind::Image {
        size,
        format,
        mips: 1,
        layers: 1,
    };
    let input = graph.resource("scene color", kind, true);
    // In the isolated comparison retain the same forwarded rows in both
    // arms. An explicit kernel edge pins the reference dispatch boundary.
    let isolate = std::env::var_os("XRACK_TEST_FILTER_ROWS").is_some();
    let rows_only = materialize && isolate;
    let mut producer = None;
    let mut previous = input;
    for (i, (name, body)) in FILTERS.into_iter().enumerate() {
        let mut local = FrameGraph::default();
        let src = local.resource("raw", kind, true);
        let target = local.resource("filtered", kind, false);
        let shader = local.image_filter(name, src.plane(0, 0), target.plane(0, 0), body)?;
        local.export(target)?;
        let linked = graph.link(name, &local, &[(src, previous)])?;
        previous = linked.resource(target)?;
        if rows_only && let Some(before) = producer {
            graph.depends_on(linked.pass(shader)?, before)?;
        }
        producer = Some(linked.pass(shader)?);
        if materialize && !rows_only && i + 1 < FILTERS.len() {
            graph.dedicate(previous)?;
        }
    }
    let other = graph.resource("side branch", kind, false);
    for _ in 0..3 {
        graph.pass(
            "raster work",
            Pipe::Graphics,
            [other.all(Access::Color)],
            true,
        );
    }
    let output = graph.resource("presentation copy", kind, true);
    graph.pass(
        "present",
        Pipe::Copy,
        [previous.all(Access::CopySrc), output.all(Access::CopyDst)],
        true,
    );
    let result = d.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: source.size(),
        dimension: wgpu::TextureDimension::D2,
        format,
        mip_level_count: 1,
        sample_count: 1,
        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let mut a = TimedArena::new(d, q, &graph, None)?;
    a.import_texture(input, source)?;
    a.import_texture(output, &result)?;
    let bytes = 4 * u64::from(size[0]) * u64::from(size[1]);
    let mut exec = a.into_automatic(lane, if materialize || isolate { 0 } else { 2 * bytes })?;
    exec.set_workload(("filter-side-raster-v1", graphics_load));
    assert_eq!(
        exec.transfers.len(),
        if materialize && !rows_only { 6 } else { 2 }
    );
    if rows_only {
        assert_eq!(exec.arena().plan().passes.len(), 9);
    } else if !materialize {
        assert_eq!(
            exec.arena().plan().passes.len(),
            if cfg!(xrg_live) { 8 } else { 9 }
        );
    }
    if lane.independent() && !materialize && !isolate {
        assert!(exec.independent());
        let expected = if cfg!(xrg_live) { 2 } else { 3 };
        assert_eq!(exec.compute_candidates().count(), expected);
        assert_eq!(exec.private_bytes(), 2 * bytes);
        assert_eq!(exec.transfer_bytes(), (bytes, 0));
    }
    println!(
        "filter plan arm={} passes={} payload={} private={} image_copies={}",
        u8::from(!materialize),
        exec.arena().plan().passes.len(),
        exec.arena().plan().allocated_bytes,
        exec.private_bytes(),
        exec.transfers.len()
    );
    Ok(Workload {
        exec,
        display: previous,
        output,
        other,
        pipeline: graphics(d, graphics_load),
        result,
    })
}

struct Outcome {
    timing: Option<QueueSample>,
    elapsed: u128,
    submitted: u128,
}
impl Workload {
    fn render(
        &mut self,
        d: &wgpu::Device,
        policy: QueuePolicy,
    ) -> Result<Outcome, Box<dyn std::error::Error>> {
        let start = Instant::now();
        let mut calls = 0;
        self.exec.submit(policy, |p, b, e| {
            calls += 1;
            if p.pipe == Pipe::Graphics {
                let view = b.texture(self.other)?.create_view(&Default::default());
                let mut draw = e.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("independent work"),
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
                draw.set_pipeline(&self.pipeline);
                draw.draw(0..3, 0..1);
            } else {
                assert_eq!(p.name, "present");
                let image = b.texture(self.display)?;
                e.copy_texture_to_texture(
                    image.as_image_copy(),
                    b.texture(self.output)?.as_image_copy(),
                    image.size(),
                );
            }
            Ok(())
        })?;
        let submitted = start.elapsed().as_nanos();
        assert_eq!(calls, 4);
        d.poll(wgpu::PollType::wait_indefinitely())?;
        Ok(Outcome {
            timing: self.exec.poll(),
            elapsed: start.elapsed().as_nanos(),
            submitted,
        })
    }

    fn capture(&self, lane: &ComputeLane) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let (d, q) = lane.gpu();
        let size = self.result.size();
        let row = size.width * 4;
        assert!(row.is_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT));
        let read = d.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(row) * u64::from(size.height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = d.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            self.result.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &read,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(size.height),
                },
            },
            size,
        );
        q.submit([enc.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        read.slice(..).map_async(wgpu::MapMode::Read, move |v| {
            let _ = tx.send(v);
        });
        d.poll(wgpu::PollType::wait_indefinitely())?;
        rx.recv()??;
        let data = read.slice(..).get_mapped_range()?.to_vec();
        read.unmap();
        Ok(data)
    }
}

#[test]
#[ignore = "requires an adapter with transfer and timestamp support"]
fn rdg_benchmark_linked_filter_regions() -> Result<(), Box<dyn std::error::Error>> {
    let (_device, lane) = pollster::block_on(crate::RenderDevice::request_with_compute(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let (d, q) = lane.gpu();
    let height = std::env::var("XRACK_RDG_FILTER_HEIGHT")
        .ok()
        .map(|h| h.parse::<u32>())
        .transpose()?
        .unwrap_or(180);
    let size = match height {
        180 => [320, 180],
        720 => [1280, 720],
        1080 => [1920, 1080],
        2160 => [3840, 2160],
        _ => return Err("unsupported filter benchmark extent".into()),
    };
    let rotation = std::env::var("XRACK_EFFECT_ROUND")
        .ok()
        .map(|v| v.parse::<usize>())
        .transpose()?
        .unwrap_or(0);
    let load = std::env::var("XRACK_TEST_QUEUE_SCALE")
        .ok()
        .map(|v| v.parse::<u32>())
        .transpose()?
        .unwrap_or(1)
        .clamp(1, 8);
    let [w, h] = size;
    let src = d.create_texture(&wgpu::TextureDescriptor {
        label: Some("filter benchmark"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
        mip_level_count: 1,
        sample_count: 1,
        view_formats: &[],
    });
    let pixels = (0..w * h)
        .flat_map(|i| {
            let x = i % w;
            let y = i / w;
            [
                ((x % 16) * 16) as u8,
                ((y % 16) * 16) as u8,
                (((x ^ y) % 16) * 16) as u8,
                240,
            ]
        })
        .collect::<Vec<_>>();
    q.write_texture(
        src.as_image_copy(),
        &pixels,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(w * 4),
            rows_per_image: Some(h),
        },
        src.size(),
    );
    let mut base = prepare(&lane, size, &src, true, load)?;
    let mut linked = prepare(&lane, size, &src, false, load)?;
    let automatic = linked.exec.can_compare();
    let separate = linked.exec.independent();
    let isolate = std::env::var_os("XRACK_TEST_FILTER_ROWS").is_some();
    if isolate && !cfg!(xrg_live) {
        return Err("isolating dynamic fusion requires the live MLIR compiler".into());
    }
    let reference = if isolate { "rows" } else { "materialized" };
    let pipeline = if cfg!(xrg_live) { "live" } else { "aot" };
    println!(
        "filter device={} api={:?} size={w}x{h} load={load} reference={reference} pipeline={pipeline} independent={separate} timed={automatic}",
        d.adapter_info().name,
        d.adapter_info().backend
    );
    d.poll(wgpu::PollType::wait_indefinitely())?;
    let mut calibrated = 0;
    if automatic {
        for i in 1..=192 {
            linked.render(d, QueuePolicy::Auto)?;
            if linked.exec.settled() {
                calibrated = i;
                break;
            }
        }
        assert!(calibrated > 0, "queue calibration did not converge");
    }
    let selected = match linked.exec.preferred() {
        QueuePolicy::Overlap => 2,
        QueuePolicy::GraphicsFirst => 3,
        _ => 1,
    };
    println!("filter decision={selected} calibration={calibrated}");
    let feedback = linked.exec.feedback();
    println!(
        "filter profile={:016x} restored={} samples={} times={:?}",
        feedback.workload,
        feedback.restored,
        feedback.accepted,
        linked.exec.medians_ns()
    );
    if automatic {
        assert!(linked.exec.medians_ns().iter().all(Option::is_some));
        assert_eq!(feedback.size, size);
        if std::env::var_os("XRACK_TEST_REPLAY").is_some() {
            assert!(
                feedback.restored && feedback.accepted == 0,
                "did not reuse queue decision {feedback:?}"
            );
        }
    }
    // After calibration, replay the selected policy alongside all other
    // arms. Rotate the order. Exclude warm-up and compare entire frames,
    // including both copies, clears, queue waits and the presentation copy.
    let mut expected: Option<Vec<u8>> = None;
    // A second run can isolate the chosen arm from unrelated submissions.
    // Keep its original ID so the log proves which policy was replayed.
    let paired = std::env::var("XRACK_RDG_FILTER_PAIRS")
        .ok()
        .map(|v| v.parse::<usize>())
        .transpose()?;
    if paired.is_some_and(|n| {
        !(automatic || isolate && linked.exec.timed && base.exec.timed)
            || !(150..=10_000).contains(&n)
    }) {
        return Err("paired filters need queue timing and 150 to 10000 rounds".into());
    }
    let rounds = paired.unwrap_or(if height == 180 { 12 } else { 150 });
    let arms = if separate && paired.is_none() && !isolate {
        6
    } else {
        2
    };
    let rotation = rotation % arms;
    let mut sets = 0;
    for round in 0..rounds {
        let mut valid = true;
        for visit in 0..arms {
            let arm = if round == 0 {
                visit
            } else {
                (round + rotation + visit) % arms
            };
            let arm = if paired.is_some() && arm == 1 && !isolate {
                selected
            } else {
                arm
            };
            let workload = if arm == 0 { &mut base } else { &mut linked };
            workload.exec.bridge = arm == 4;
            workload.exec.separate = arm == 5;
            let policy = match arm {
                2 | 4 | 5 => QueuePolicy::Overlap,
                3 => QueuePolicy::GraphicsFirst,
                _ => QueuePolicy::Serial,
            };
            let outcome = workload.render(d, policy)?;
            assert_eq!(workload.exec.used_independent(), arm >= 2);
            assert_eq!(workload.exec.used_direct(), matches!(arm, 2 | 3 | 5));
            if let Some(t) = outcome.timing {
                println!(
                    "filter,{round},{arm},{},{},{},{},{},{}",
                    t.gpu_ns,
                    t.compute_ns,
                    t.graphics_ns,
                    t.overlap_ns,
                    outcome.submitted,
                    outcome.elapsed
                );
            } else {
                println!("filter-missing,{round},{arm}");
                valid = false;
            }
            if round == 0 || round + 1 == rounds {
                let data = workload.capture(&lane)?;
                if let Some(reference) = &expected {
                    assert_eq!(data.len(), reference.len());
                    let delta = data
                        .iter()
                        .zip(reference)
                        .map(|(a, b)| a.abs_diff(*b))
                        .max()
                        .unwrap_or(0);
                    println!("filter-check,{round},{arm},{delta}");
                    assert_eq!(
                        delta, 0,
                        "filter arm {arm} differs from materialized output"
                    );
                } else {
                    assert!(data.chunks_exact(4).any(|v| v != &data[..4]));
                    expected = Some(data);
                }
            }
        }
        if valid {
            sets += 1;
        }
    }
    println!("filter complete={sets} rounds={rounds} arms={arms}");
    if height != 180 && (automatic || isolate) {
        assert!(sets >= rounds * 9 / 10);
    }
    Ok(())
}
