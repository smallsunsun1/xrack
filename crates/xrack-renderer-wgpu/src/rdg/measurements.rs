//! Balanced, hardware-timed queue comparisons. Keep readback and all CPU
//! waits outside the GPU timestamps. No absolute performance assertions.
use super::*;
use std::time::Instant;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const SIZE: [u32; 2] = [1280, 720];
const FILTER: &str = r#"
@group(0) @binding(3) var src:texture_2d<f32>;
@group(0) @binding(2) var filt:sampler;
@group(0) @binding(0) var dst:texture_storage_2d<rgba8unorm,write>;

@compute @workgroup_size(8,8)
fn resolve(@builtin(global_invocation_id) id:vec3u){
    let dim=textureDimensions(dst);
    if any(id.xy>=dim){return;}
    let scale=1./vec2f(dim);
    let uv=(vec2f(id.xy)+0.5)*scale;
    var rgb=vec3f(0.);
    var total=0.;
    for(var j=-2;j<=2;j++){
        for(var k=-2;k<=2;k++){
            let dr=vec2f(f32(j),f32(k));
            let v=textureSampleLevel(src,filt,uv+dr*scale*1.25,0.);
            let weight=1./(1.+dot(dr,dr));
            rgb+=v.rgb*weight;
            total+=weight;
        }
    }
    textureStore(dst,id.xy,vec4f(rgb/total,1.));
}
"#;
const DRAW: &str = r#"
@vertex fn v(@builtin(vertex_index)i:u32)->@builtin(position) vec4f{
    return vec4f(array<vec2f,3>(vec2f(-1.,-1.),vec2f(3.,-1.),vec2f(-1.,3.))[i],0.,1.);
}
@fragment fn material(@builtin(position)p:vec4f)->@location(0) vec4f{
    var uv=p.xy/720.-vec2f(0.88,0.5);
    var value=0.;
    var amp=0.5;
    for(var i=0;i<20;i++){
        value+=amp*sin(dot(uv,vec2f(2.5,0.8)));
        uv=vec2f(uv.x-uv.y,uv.x+uv.y)*1.05+0.3*value;
        amp*=0.81;
    }
    return vec4f(vec3f(0.1,0.23,0.6)+abs(value)*vec3f(0.74,0.40,0.28),1.);
}
@group(0) @binding(0) var color:texture_2d<f32>;
@group(0) @binding(1) var blurred:texture_2d<f32>;
@fragment fn finish(@builtin(position)p:vec4f)->@location(0)vec4f{
    return mix(textureLoad(color,vec2i(p.xy),0),textureLoad(blurred,vec2i(p.xy),0),0.32);
}
"#;
fn graph() -> Result<(FrameGraph, Resource, Resource)> {
    let mut g = FrameGraph::default();
    let image = Kind::Image {
        size: SIZE,
        mips: 1,
        layers: 1,
        format: wgpu::TextureFormat::Rgba8Unorm,
    };
    let input = g.resource("history", image, true);
    let blurred = g.resource("filtered history", image, false);
    let color = g.resource("material", image, false);
    let target = g.resource("viewport", image, true);
    let filter = wgpu::SamplerDescriptor {
        min_filter: wgpu::FilterMode::Linear,
        mag_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    };
    g.dispatch_shader(
        "filter",
        FILTER,
        "resolve",
        &[
            (0, 0, ShaderInput::Resource(blurred)),
            (0, 2, ShaderInput::Sampler(filter)),
            (0, 3, ShaderInput::Resource(input)),
        ],
        Grid::Direct([SIZE[0].div_ceil(8), SIZE[1].div_ceil(8), 1]),
    )?;
    let output = |t: Resource| {
        [ColorOutput {
            plane: t.plane(0, 0),
            clear: Some(wgpu::Color::BLACK),
            blend: None,
            resolve: None,
        }]
    };
    g.raster(
        "material",
        Raster::fullscreen(DRAW, "v", "material", &output(color)),
    )?;
    let layers = [
        (0, 0, ShaderInput::Resource(color)),
        (0, 1, ShaderInput::Resource(blurred)),
    ];
    let outputs = output(target);
    let mut composite = Raster::fullscreen(DRAW, "v", "finish", &outputs);
    composite.bindings = &layers;
    g.raster("composite", composite)?;
    Ok((g, input, target))
}
fn summarize(mut samples: Vec<u64>) -> Result<(u64, u64)> {
    if samples.len() < 24 {
        return Err(format!("too few comparable frames: {}", samples.len()).into());
    }
    samples.sort_unstable();
    let q = |pct: usize| samples[(samples.len() * pct).div_ceil(100) - 1];
    Ok((q(50), q(95)))
}
#[test]
#[ignore = "requires hardware timestamps, two queues and a release build"]
fn rdg_benchmark_sampled_feature_sets() -> Result<()> {
    sampled(false)
}

#[test]
#[ignore = "requires hardware timestamps, two queues and a release build"]
fn rdg_benchmark_sampled_output_handoff() -> Result<()> {
    sampled(true)
}

fn sampled(compare_copy: bool) -> Result<()> {
    use wgpu::TextureUsages as U;
    let r = super::tests::renderer()?;
    let d = &r.device;
    let (g, input, target) = graph()?;
    let make = |usage| {
        d.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: SIZE[0],
                height: SIZE[1],
                depth_or_array_layers: 1,
            },
            format: wgpu::TextureFormat::Rgba8Unorm,
            dimension: wgpu::TextureDimension::D2,
            sample_count: 1,
            mip_level_count: 1,
            usage,
            view_formats: &[],
        })
    };
    let src = make(U::TEXTURE_BINDING | U::COPY_SRC | U::COPY_DST);
    let dst = make(U::RENDER_ATTACHMENT | U::COPY_SRC);
    let pixels = (0..SIZE[0] * SIZE[1])
        .flat_map(|i| [(i % 211) as u8, ((i / SIZE[0]) % 207) as u8, 93, 255])
        .collect::<Vec<_>>();
    r.queue.write_texture(
        src.as_image_copy(),
        &pixels,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4 * SIZE[0]),
            rows_per_image: None,
        },
        src.size(),
    );
    let mut exec = r.prepare_graph(&g, GraphBudget::default())?;
    exec.import_texture(input, &src)?;
    exec.import_texture(target, &dst)?;
    if !exec.independent() {
        return Err("no independent hardware path for this graph".into());
    }
    let adapter = d.adapter_info();
    println!(
        "sampled_device,{:?},{},{}x{},private={},transfers={:?}",
        adapter.backend,
        adapter.name,
        SIZE[0],
        SIZE[1],
        exec.private_bytes(),
        exec.transfer_bytes()
    );
    if compare_copy {
        return handoff(&mut exec, d, &r.queue, &dst);
    }
    let policies = [
        QueuePolicy::Serial,
        QueuePolicy::Overlap,
        QueuePolicy::GraphicsFirst,
    ];
    let orders = [
        [0, 1, 2],
        [2, 1, 0],
        [1, 2, 0],
        [0, 2, 1],
        [2, 0, 1],
        [1, 0, 2],
    ];
    let mut reference = None;
    let mut gpu = [const { Vec::new() }; 3];
    let mut cpu = gpu.clone();
    let mut overlap = gpu.clone();
    for round in 0..36 {
        for i in orders[round % 6] {
            let policy = policies[i];
            let begin = Instant::now();
            let index = exec.submit_managed(policy)?;
            let host = begin.elapsed().as_nanos() as u64;
            d.poll(wgpu::PollType::Wait {
                submission_index: Some(index),
                timeout: None,
            })?;
            let sample = exec.poll();
            if round == 0 || round == 35 {
                let image = crate::PixelReadback::begin(d, &r.queue, &dst).wait(d)?;
                if let Some(expected) = &reference {
                    if &image != expected {
                        return Err(format!("differing output for {policy:?}").into());
                    }
                } else {
                    assert!(image.windows(4).step_by(4).any(|c| c != &image[..4]));
                    reference = Some(image)
                }
            }
            if let Some(s) = sample
                && round >= 6
            {
                assert_eq!(s.policy, policy);
                gpu[i].push(s.gpu_ns);
                cpu[i].push(host);
                overlap[i].push(s.overlap_ns);
                println!(
                    "sampled_frame,{policy:?},{round},{},{},{}",
                    s.gpu_ns, host, s.overlap_ns
                );
            }
        }
    }
    for (i, mode) in policies.iter().enumerate() {
        let (median, tail) = summarize(gpu[i].clone())?;
        let (encode, high) = summarize(cpu[i].clone())?;
        let (overlap, _) = summarize(overlap[i].clone())?;
        println!(
            "sampled_result,{mode:?},samples={},gpu_p50_ns={median},gpu_p95_ns={tail},host_p50_ns={encode},host_p95_ns={high},overlap_p50_ns={overlap}",
            gpu[i].len()
        );
    }
    exec.set_workload("sampled-720p-benchmark");
    let mut attempts = 0;
    for _ in 0..80 {
        attempts += 1;
        exec.submit_managed(QueuePolicy::Auto)?;
        d.poll(wgpu::PollType::wait_indefinitely())?;
        exec.poll();
        if exec.settled() {
            break;
        }
    }
    println!(
        "sampled_auto,settled={},winner={:?},median_ns={:?}",
        exec.settled(),
        exec.preferred(),
        exec.medians_ns()
    );
    let state = exec.feedback();
    println!(
        "sampled_profile,attempts={attempts},restored={},accepted={},rejected={},retests={}",
        state.restored, state.accepted, state.rejected, state.retests
    );
    if let Ok(replay) = std::env::var("XRACK_TEST_REPLAY") {
        assert!(exec.settled(), "no settled queue policy");
        assert_eq!(state.restored, replay == "1", "unexpected queue profile");
    }
    // A capture between automatic probes must not supply samples to the race.
    if exec.settled() {
        let (work, report) = capture(|| exec.submit_managed(QueuePolicy::Auto));
        work?;
        d.poll(wgpu::PollType::wait_indefinitely())?;
        exec.poll();
        if let Some(ticket) = exec.submitted_timing()
            && let Ok(Some(measured)) = ticket.poll()
            && !measured.commands.is_empty()
        {
            let after = exec.feedback();
            assert_eq!(
                (after.accepted, after.rejected),
                (state.accepted, state.rejected)
            );
            assert_eq!(
                measured
                    .commands
                    .iter()
                    .map(|c| c.passes.len())
                    .sum::<usize>(),
                3
            );
            report.save_test("sampled-policy")?;
        }
    }
    let image = crate::PixelReadback::begin(d, &r.queue, &dst).wait(d)?;
    if reference.as_deref() != Some(image.as_slice()) {
        return Err("automatic queue changed frame pixels".into());
    }
    if std::env::var_os("XRACK_XRG_PROFILE_CACHE").is_some() {
        crate::scene3d::xrs_profile::drain();
    }
    Ok(())
}

/// Alternate copied and borrowed outputs on one executor. Each arm occupies
/// every position once in four rounds. Drop the whole round on a clock miss.
fn handoff(
    exec: &mut OverlapArena,
    d: &wgpu::Device,
    q: &wgpu::Queue,
    dst: &wgpu::Texture,
) -> Result<()> {
    let bytes = u64::from(SIZE[0]) * u64::from(SIZE[1]) * 4;
    assert_eq!(exec.transfer_bytes(), (bytes, 0));
    let orders = [[0, 1, 3, 2], [2, 3, 1, 0], [1, 0, 2, 3], [3, 2, 0, 1]];
    let mut results = [const { Vec::new() }; 4];
    let mut reference = None;
    for round in 0..128 {
        let mut row = [0u64; 4];
        for arm in orders[round % 4] {
            exec.bridge = arm % 2 == 0;
            let policy = if arm < 2 {
                QueuePolicy::Overlap
            } else {
                QueuePolicy::GraphicsFirst
            };
            let index = exec.submit_managed(policy)?;
            assert!(exec.used_independent());
            assert_eq!(exec.used_direct(), !exec.bridge);
            d.poll(wgpu::PollType::Wait {
                submission_index: Some(index),
                timeout: None,
            })?;
            if let Some(sample) = exec.poll() {
                assert_eq!(sample.policy, policy);
                row[arm] = sample.gpu_ns;
            }
            if round == 0 || round == 127 {
                let image = crate::PixelReadback::begin(d, q, dst).wait(d)?;
                if let Some(expected) = &reference {
                    if &image != expected {
                        return Err(format!("forwarding changed output of arm {arm}").into());
                    }
                } else {
                    assert!(image.windows(4).step_by(4).any(|v| v != &image[..4]));
                    reference = Some(image);
                }
            }
        }
        if round >= 8 && !row.contains(&0) {
            println!(
                "sampled_pair,{round},{},{},{},{}",
                row[0], row[1], row[2], row[3]
            );
            for (out, value) in results.iter_mut().zip(row) {
                out.push(value);
            }
        }
    }
    for (arm, values) in results.into_iter().enumerate() {
        let n = values.len();
        let (p50, p95) = summarize(values)?;
        println!("sampled_ab,arm={arm},samples={n},gpu_p50_ns={p50},gpu_p95_ns={p95}");
    }
    Ok(())
}
