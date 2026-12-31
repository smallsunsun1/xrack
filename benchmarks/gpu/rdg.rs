//! Paired offscreen RDG measurements. No presentation or CPU polling time
//! is included in the submit or GPU columns. Output equality is checked
//! before and after each timed series.
use clap::{Parser, ValueEnum};
use serde_json::json;
use std::time::Instant;
use xrack_renderer_wgpu::{
    RenderDevice, Renderer,
    rdg::{
        ColorOutput, ComputeLane, Downloads, FrameGraph, GraphBudget, Kind, OverlapArena,
        QueuePolicy, Raster, Resource,
    },
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Clone, Copy, Debug, ValueEnum)]
enum Scenario {
    Fusion,
    Heap,
    Queues,
    QueueImages,
}

#[derive(Parser)]
struct Options {
    #[arg(value_enum)]
    scenario: Scenario,
    #[arg(long,default_value_t=1280,value_parser=clap::value_parser!(u32).range(64..=4096))]
    width: u32,
    #[arg(long,default_value_t=720,value_parser=clap::value_parser!(u32).range(64..=4096))]
    height: u32,
    #[arg(long, default_value_t = 8)]
    warmup: u32,
    #[arg(long,default_value_t=64,value_parser=clap::value_parser!(u32).range(8..=4096))]
    pairs: u32,
    #[arg(long)]
    reverse: bool,
}

struct Arm {
    exec: OverlapArena,
    policy: QueuePolicy,
    evict: bool,
}
impl Arm {
    fn serial(exec: OverlapArena) -> Self {
        Self {
            exec,
            policy: QueuePolicy::Serial,
            evict: false,
        }
    }
}

fn image(size: [u32; 2], format: wgpu::TextureFormat) -> Kind {
    Kind::Image {
        size,
        format,
        mips: 1,
        layers: 1,
    }
}

fn filters(r: &Renderer, lane: &ComputeLane, size: [u32; 2]) -> Result<[Arm; 2]> {
    use wgpu::TextureFormat::Rgba8Unorm;
    let (d, q) = lane.gpu();
    let source = d.create_texture(&wgpu::TextureDescriptor {
        label: Some("benchmark image"),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: Rgba8Unorm,
        usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let data = (0..size[0] * size[1])
        .flat_map(|i| i.wrapping_mul(0x15df82cd).to_le_bytes())
        .collect::<Vec<_>>();
    q.write_texture(
        source.as_image_copy(),
        &data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size[0] * 4),
            rows_per_image: None,
        },
        source.size(),
    );
    let build = |pin: bool| -> Result<Arm> {
        let mut g = FrameGraph::default();
        let kind = image(size, Rgba8Unorm);
        let src = g.resource("source", kind, true);
        let a = g.resource("branch A", kind, false);
        let b = g.resource("branch B", kind, false);
        let x = g.resource("out A", kind, false);
        let y = g.resource("out B", kind, false);
        let map = "fn filter_pixel(p:vec2u)->vec4f{let v=load_pixel(vec2i(p));return vec4f(v.r*0.5+0.05,v.g,v.b*0.7,v.a);}";
        let grade = "fn filter_pixel(p:vec2u)->vec4f{let v=load_pixel(vec2i(p));return vec4f(1.-v.z,v.x,v.y,v.w);}";
        let mut link = |name: &str, from: Resource, to: Resource, body: &str| -> Result<usize> {
            let mut child = FrameGraph::default();
            let input = child.resource("raw", kind, true);
            let output = child.resource("color", kind, true);
            let pass =
                child.image_filter("process", input.plane(0, 0), output.plane(0, 0), body)?;
            Ok(g.link(name, &child, &[(input, from), (output, to)])?
                .pass(pass)?)
        };
        let a0 = link("first A", src, a, map)?;
        let b0 = link("first B", src, b, grade)?;
        let a1 = link("second A", a, x, grade)?;
        let b1 = link("second B", b, y, map)?;
        if pin {
            g.depends_on(a1, a0)?;
            g.depends_on(b1, b0)?;
        }
        g.read_image("A", x.plane(0, 0))?;
        g.read_image("B", y.plane(0, 0))?;
        let mut exec = r.prepare_graph(&g, GraphBudget::with_compute(0))?;
        exec.import_texture(src, &source)?;
        let expected = if pin { 4 } else { 2 };
        if exec.primary_kernels().count() != expected {
            return Err("expected live XRG interleaved fusion".into());
        }
        Ok(Arm::serial(exec))
    };
    Ok([build(true)?, build(false)?])
}

const SHADE: &str = r#"
@vertex fn v(@builtin(vertex_index)i:u32)->@builtin(position)vec4f{
    return vec4f(array<vec2f,3>(vec2f(-1.,-1.),vec2f(3.,-1.),vec2f(-1.,3.))[i],0.,1.);
}
@fragment fn f(@builtin(position)p:vec4f)->@location(0) vec4f{
    var x=p.xy*0.01;
    for(var i=0u;i<32u;i++){x=fract(x.yx*vec2f(1.21,1.77)+0.02431);}
    return vec4f(x,0.5,1.);
}"#;

fn draw(g: &mut FrameGraph, target: Resource) -> Result<usize> {
    let outputs = [ColorOutput {
        plane: target.plane(0, 0),
        clear: Some(wgpu::Color::BLACK),
        blend: None,
        resolve: None,
    }];
    Ok(g.raster("material", Raster::fullscreen(SHADE, "v", "f", &outputs))?)
}

fn heaps(r: &Renderer, size: [u32; 2]) -> Result<[Arm; 2]> {
    let mut g = FrameGraph::default();
    let a = g.resource("LDR", image(size, wgpu::TextureFormat::Rgba8Unorm), false);
    let b = g.resource("HDR", image(size, wgpu::TextureFormat::Rgba16Float), false);
    draw(&mut g, a)?;
    let read = g.read_image("first", a.plane(0, 0))?;
    let next = draw(&mut g, b)?;
    g.depends_on(next, read)?;
    g.read_image("second", b.plane(0, 0))?;
    let build = || -> Result<Arm> {
        let exec = r.prepare_graph(&g, GraphBudget::with_compute(0))?;
        if exec.heap_report().heap_bytes == 0 {
            return Err("no native alias block".into());
        }
        Ok(Arm::serial(exec))
    };
    let mut cold = build()?;
    cold.evict = true;
    Ok([cold, build()?])
}

fn queues(r: &Renderer, lane: &ComputeLane, size: [u32; 2]) -> Result<[Arm; 2]> {
    if !lane.independent() {
        return Err("requires a second compute queue".into());
    }
    let mut g = FrameGraph::default();
    let n = size[0] * size[1] / 4;
    let bytes = u64::from(n) * 4;
    let a = g.resource("short", Kind::Buffer { bytes }, false);
    let b = g.resource("long", Kind::Buffer { bytes }, false);
    let color = g.resource("cover", image(size, wgpu::TextureFormat::Rgba8Unorm), false);
    let kernel = |count| {
        format!(
            "@group(0) @binding(0) var<storage,read_write> out:array<u32>;
    @compute @workgroup_size(64) fn main(@builtin(global_invocation_id)i:vec3u){{
        if i.x>=arrayLength(&out){{return;}}
        var x=i.x;
        for(var j=0u;j<{count}u;j++){{x=(x^(x>>13u))*16777619u+j;}}
        out[i.x]=x;
    }}"
        )
    };
    g.storage_kernel("first", &kernel(1), &[a], [n.div_ceil(64), 1, 1])?;
    g.storage_kernel("second", &kernel(256), &[b], [n.div_ceil(64), 1, 1])?;
    draw(&mut g, color)?;
    g.export(color)?;
    g.read_buffer("short output", a, 0..bytes)?;
    g.read_buffer("long output", b, 0..bytes)?;
    let build = || r.prepare_graph(&g, GraphBudget::with_compute(bytes));
    let reference = build()?;
    let mut learned = build()?;
    if !learned.independent() {
        return Err("no compatible producer".into());
    }
    let mut steps = 0;
    while steps < 160 {
        learned.submit_managed(QueuePolicy::Auto)?;
        lane.gpu().0.poll(wgpu::PollType::wait_indefinitely())?;
        learned.poll();
        steps += 1;
        if learned.settled() {
            break;
        }
    }
    let schedule = learned.schedule_feedback().ok_or("no schedule feedback")?;
    if !learned.settled() || schedule.candidates.len() < 2 || schedule.profiles == 0 {
        return Err(format!("incomplete GPU calibration {schedule:?}").into());
    }
    let policy = learned.preferred();
    let expected = if policy == QueuePolicy::Serial {
        0
    } else {
        schedule.winner
    };
    if schedule.active != Some(expected) {
        return Err("settled queue selected the wrong compute set".into());
    }
    println!(
        "{}",
        json!({"calibration":steps,"candidates":schedule.candidates,
        "selected":schedule.winner,"active":schedule.active,"set_medians":schedule.medians_ns,
        "policy":format!("{policy:?}"),"policy_medians":learned.medians_ns(),
        "rejected":schedule.rejected})
    );
    Ok([
        Arm {
            exec: reference,
            policy,
            evict: false,
        },
        Arm {
            exec: learned,
            policy,
            evict: false,
        },
    ])
}

/// Keep the kernel set, graphics cover, input and return path fixed.
/// The dedicated first image prevents only the final slot reassignment.
fn queue_images(r: &Renderer, lane: &ComputeLane, size: [u32; 2]) -> Result<[Arm; 2]> {
    use xrack_renderer_wgpu::rdg::{Grid, ShaderInput};
    if !lane.independent() {
        return Err("requires a second compute queue".into());
    }
    let build = |dedicated: bool| -> Result<Arm> {
        let mut g = FrameGraph::default();
        let kind = image(size, wgpu::TextureFormat::Rgba8Unorm);
        let a = g.resource("source", kind, false);
        let b = g.resource("filtered", kind, false);
        let c = g.resource("final", kind, false);
        if dedicated {
            g.dedicate(a)?;
        }
        let grid = Grid::Direct([size[0].div_ceil(8), size[1].div_ceil(8), 1]);
        let seed = r#"
            @group(0) @binding(0) var dst:texture_storage_2d<rgba8unorm,write>;
            @compute @workgroup_size(8,8) fn seed(@builtin(global_invocation_id) p:vec3u){
                if any(p.xy>=textureDimensions(dst)){return;}
                textureStore(dst,vec2i(p.xy),vec4f(vec2f(p.xy%vec2u(191u))/191.,0.2,1.));
            }"#;
        let rotate = r#"
            @group(0) @binding(0) var src:texture_2d<f32>;
            @group(0) @binding(1) var dst:texture_storage_2d<rgba8unorm,write>;
            @compute @workgroup_size(8,8) fn rotate(@builtin(global_invocation_id) p:vec3u){
                if any(p.xy>=textureDimensions(dst)){return;}
                textureStore(dst,vec2i(p.xy),textureLoad(src,vec2i(p.xy),0).gbra);
            }"#;
        let mut expected = vec![g.dispatch_shader(
            "seed",
            seed,
            "seed",
            &[(0, 0, ShaderInput::Resource(a))],
            grid,
        )?];
        for (input, output) in [(a, b), (b, c)] {
            expected.push(g.dispatch_shader(
                "rotate",
                rotate,
                "rotate",
                &[
                    (0, 0, ShaderInput::Resource(input)),
                    (0, 1, ShaderInput::Resource(output)),
                ],
                grid,
            )?);
        }
        for _ in 0..3 {
            let color = g.resource("graphics cover", kind, false);
            draw(&mut g, color)?;
            g.export(color)?;
        }
        g.read_image("last result", c.plane(0, 0))?;
        let exec = r.prepare_graph(&g, GraphBudget::default())?;
        let required = u64::from(size[0]) * u64::from(size[1]) * 4 * if dedicated { 3 } else { 2 };
        if !exec.independent()
            || exec.compute_candidates().collect::<Vec<_>>() != expected
            || exec.private_bytes() != required
        {
            return Err(format!(
                "unexpected queue image placement, {} bytes, tasks {:?}",
                exec.private_bytes(),
                exec.compute_candidates().collect::<Vec<_>>()
            )
            .into());
        }
        Ok(Arm {
            exec,
            policy: QueuePolicy::Overlap,
            evict: false,
        })
    };
    Ok([build(true)?, build(false)?])
}

#[derive(Clone, Copy)]
struct Timing {
    cpu: u64,
    gpu: u64,
}

fn submit(
    lane: &ComputeLane,
    arm: &mut Arm,
    check: bool,
) -> Result<(Option<Timing>, Option<Downloads>)> {
    if arm.evict {
        let old = lane.heap_cache_stats().capacity;
        lane.set_heap_cache_limit(0);
        lane.set_heap_cache_limit(old);
    }
    let start = Instant::now();
    arm.exec.submit_managed(arm.policy)?;
    let cpu = start.elapsed().as_nanos() as u64;
    lane.gpu().0.poll(wgpu::PollType::wait_indefinitely())?;
    let value = arm
        .exec
        .poll()
        .filter(|s| s.policy == arm.policy && s.gpu_ns != 0)
        .map(|s| Timing { cpu, gpu: s.gpu_ns });
    let output = arm.exec.take_readback().ok_or("missing output")?;
    let data = if check { Some(output.wait()?) } else { None };
    Ok((value, data))
}
fn verify(lane: &ComputeLane, arms: &mut [Arm; 2]) -> Result<()> {
    let outputs = arms
        .iter_mut()
        .map(|arm| submit(lane, arm, true)?.1.ok_or_else(|| "no pixels".into()))
        .collect::<Result<Vec<_>>>()?;
    // Equivalent branches can have different pass numbers after lowering.
    if outputs[0].len() != outputs[1].len() || outputs[0].is_empty() {
        return Err("unmatched output counts".into());
    }
    for ((id, a), b) in outputs[0].iter().zip(outputs[1].values()) {
        if a.len() != b.len() {
            return Err(format!("output {id} changed length").into());
        }
        let changed = a.iter().zip(b).enumerate().filter(|(_, (x, y))| x != y);
        if let Some((i, (x, y))) = changed.clone().next() {
            let peak = changed
                .clone()
                .map(|(_, (x, y))| x.abs_diff(*y))
                .max()
                .unwrap_or(0);
            return Err(format!("output {id} differs in {} of {} bytes, maximum delta {peak}, first change at {i} from {x} to {y}",changed.count(),a.len()).into());
        }
    }
    Ok(())
}

fn percentile(mut values: Vec<u64>, rank: usize) -> u64 {
    values.sort_unstable();
    values[(rank * values.len()).div_ceil(100) - 1]
}

fn main() -> Result<()> {
    let options = Options::parse();
    let size = [options.width, options.height];
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let device = pollster::block_on(RenderDevice::request(instance, None))?;
    let lane = device.compute_lane().clone();
    let gpu = lane.gpu().0.adapter_info();
    let r = Renderer::with_device(device)?;
    let mut arms = match options.scenario {
        Scenario::Fusion => filters(&r, &lane, size)?,
        Scenario::Heap => heaps(&r, size)?,
        Scenario::Queues => queues(&r, &lane, size)?,
        Scenario::QueueImages => queue_images(&r, &lane, size)?,
    };
    verify(&lane, &mut arms)?;
    for _ in 0..options.warmup {
        for arm in &mut arms {
            submit(&lane, arm, false)?;
        }
    }
    let mut discarded = 0;
    let mut rows = Vec::new();
    while rows.len() < options.pairs as usize && discarded < options.pairs {
        let order = (rows.len() & 1) ^ usize::from(options.reverse);
        let mut pair = [None, None];
        for i in [order, 1 - order] {
            pair[i] = submit(&lane, &mut arms[i], false)?.0;
            if matches!(options.scenario, Scenario::Heap) {
                let heap = arms[i].exec.heap_report();
                if heap.recycled_bytes != if i == 1 { heap.heap_bytes } else { 0 } {
                    return Err("unexpected heap cache state".into());
                }
            }
        }
        if let [Some(a), Some(b)] = pair {
            rows.push([a, b]);
        } else {
            discarded += 1;
        }
    }
    if rows.len() != options.pairs as usize {
        return Err("too few complete pairs".into());
    }
    verify(&lane, &mut arms)?;
    let summary=[0usize,1].map(|i|{
        let exec=&arms[i].exec;
        let quantiles=|metric:fn(Timing)->u64|[50,95].map(|p|percentile(rows.iter().map(|v|metric(v[i])).collect(),p));
        json!({"cpu_ns":quantiles(|t|t.cpu),"gpu_ns":quantiles(|t|t.gpu),
            "passes":exec.arena().plan().passes.len(),"primary":exec.primary_kernels().collect::<Vec<_>>(),
            "compute_set":exec.compute_candidates().collect::<Vec<_>>(),"independent":exec.used_independent(),
            "allocation":exec.allocation().total(),"private_bytes":exec.private_bytes(),"heap":exec.heap_report().heap_bytes,
            "recycled":exec.heap_report().recycled_bytes})
    });
    println!(
        "{}",
        json!({"scenario":format!("{:?}",options.scenario),"device":gpu.name,
        "backend":format!("{:?}",gpu.backend),"size":size,"warmup":options.warmup,"reverse":options.reverse,
        "pairs":rows.len(),"discarded":discarded,"quantiles":[50,95],"output_equal":true,
        "arms":summary,"raw_ns":rows.iter().map(|p|[p[0].cpu,p[1].cpu,p[0].gpu,p[1].gpu]).collect::<Vec<_>>()})
    );
    Ok(())
}
