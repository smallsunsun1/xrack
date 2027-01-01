use super::super::tests::renderer;
use super::*;
const TRANSFORM: &str = r#"
@group(1) @binding(3) var src:texture_2d<f32>;
@group(1) @binding(5) var src_filter:sampler;
@group(0) @binding(0) var<uniform> arg:vec4u;
@group(0) @binding(4) var dst:texture_storage_2d<rgba8unorm,write>;
@compute @workgroup_size(8,8)
fn sample_image(@builtin(global_invocation_id) id:vec3u){
    let extent=textureDimensions(dst);
    if any(id.xy>=extent){return;}
    let p=(vec2f(id.xy)+0.5)/vec2f(extent);
    let v=textureSampleLevel(src,src_filter,p,0.);
    textureStore(dst,vec2i(id.xy),select(v,v.gbra,arg.x==1u));
}"#;
const COPY: &str = r#"
@group(0) @binding(0) var src:texture_2d<f32>;
@group(0) @binding(1) var dst:texture_storage_2d<rgba8unorm,write>;
@compute @workgroup_size(8,8) fn save(@builtin(global_invocation_id) id:vec3u){
    if any(id.xy>=textureDimensions(dst)){return;}
    textureStore(dst,id.xy,textureLoad(src,id.xy,0));
}"#;
const DRAW: &str = r#"
@group(0) @binding(1) var src:texture_2d<f32>;
@group(1) @binding(0) var<uniform> args:vec4u;
@vertex fn mesh(@location(0) position:vec2f)->@builtin(position) vec4f{
    return vec4f(position,0.5,f32(args.x));
}
struct Output { @location(0) first: vec4f, @location(1) second: vec4f }
@fragment fn paint(@builtin(position) pos:vec4f)->Output{
    let c=textureLoad(src,vec2i(pos.xy),0);
    return Output(c,c.bgra);
}"#;
fn image() -> Kind {
    Kind::Image {
        size: [13, 7],
        mips: 1,
        layers: 1,
        format: wgpu::TextureFormat::Rgba8Unorm,
    }
}
pub(super) fn words(v: &[u32]) -> Vec<u8> {
    v.iter().flat_map(|v| v.to_ne_bytes()).collect()
}

#[test]
#[ignore = "requires a GPU"]
fn rdg_primary_sparse_replay_clears_only_the_new_storage_plane() -> Result<(), String> {
    let r = renderer()?;
    for (format, name, red) in [
        (wgpu::TextureFormat::Rgba8Unorm, "rgba8unorm", 255),
        (wgpu::TextureFormat::Rgba8Snorm, "rgba8snorm", 127),
    ] {
        let mut g = FrameGraph::default();
        let params = g.resource("coordinate", Kind::Buffer { bytes: 4 }, false);
        let texture = g.resource(
            "two layers",
            Kind::Image {
                size: [26, 14],
                mips: 2,
                layers: 2,
                format,
            },
            false,
        );
        let neighbor = texture.plane(1, 0);
        let output = texture.plane(1, 1);
        let texels = 13 * 7;
        let sentinel = [3, 5, 7, 11].repeat(texels);
        g.upload_image("preserved layer", neighbor, sentinel.clone())?;
        let upload = g.upload_buffer("update", params, 0, words(&[1]))?;
        let source = format!(
            r#"
            @group(0) @binding(0) var<storage,read> src: array<u32>;
            @group(0) @binding(1) var dst: texture_storage_2d<{name},write>;
            @compute @workgroup_size(1) fn sparse() {{
                if src[0] < 13u {{ textureStore(dst, vec2u(src[0], 3), vec4f(1., 0., 0., 0.)); }}
            }}"#
        );
        g.dispatch_shader(
            "write one pixel",
            &source,
            "sparse",
            &[
                (0, 0, ShaderInput::Resource(params)),
                (0, 1, ShaderInput::Plane(output)),
            ],
            Grid::Direct([1; 3]),
        )?;
        let result = g.read_image("changed", output)?;
        let keep = g.read_image("neighbor", neighbor)?;
        let mut budget = GraphBudget::with_compute(0);
        let mut exec = r.prepare_graph(&g, budget)?;
        let (up, down) = exec.transfer_storage();
        budget.transfer = Some(up + down - 1);
        assert!(r.prepare_graph(&g, budget).is_err());
        for x in [1, 5, 13, 12] {
            exec.update_upload(upload, words(&[x]))?;
            exec.submit_managed(QueuePolicy::Serial)?;
            let pixels = exec
                .take_readback()
                .ok_or("missing sparse replay")?
                .wait()?;
            let mut expected = vec![0; texels * 4];
            if x < 13 {
                expected[(3 * 13 + x as usize) * 4] = red;
            }
            assert_eq!(pixels[&result], expected, "{format:?} x={x}");
            assert_eq!(pixels[&keep], sentinel);
            exec.poll();
        }
    }
    Ok(())
}

#[test]
fn rdg_shader_arguments_fail_before_publishing_a_bad_pass() -> Result<(), String> {
    let mut graph = FrameGraph::default();
    let a = graph.resource("texture", image(), true);
    let b = graph.resource("texture", image(), false);
    let input = ShaderInput::Resource(a);
    let output = ShaderInput::Resource(b);
    let grid = Grid::Direct([2, 1, 1]);
    assert!(
        graph
            .dispatch_shader("missing", COPY, "save", &[(0, 0, input.clone())], grid)
            .is_err()
    );
    assert!(
        graph
            .dispatch_shader(
                "repeated",
                COPY,
                "save",
                &[(0, 0, input.clone()), (0, 0, output.clone())],
                grid
            )
            .is_err()
    );
    assert!(
        graph
            .dispatch_shader(
                "bad grid",
                COPY,
                "save",
                &[(0, 0, input.clone()), (0, 1, output.clone())],
                Grid::Indirect {
                    buffer: a,
                    offset: 0
                }
            )
            .is_err()
    );
    let small = graph.resource("args", Kind::Buffer { bytes: 8 }, true);
    assert!(
        graph
            .dispatch_shader(
                "too short",
                COPY,
                "save",
                &[(0, 0, input.clone()), (0, 1, output.clone())],
                Grid::Indirect {
                    buffer: small,
                    offset: 0
                }
            )
            .is_err()
    );
    assert!(
        graph
            .dispatch_shader(
                "invalid view",
                COPY,
                "save",
                &[(0, 0, ShaderInput::Plane(a.plane(1, 0))), (0, 1, output)],
                grid
            )
            .is_err()
    );
    let wrong = graph.resource(
        "wrong format",
        Kind::Image {
            size: [13, 7],
            mips: 1,
            layers: 1,
            format: wgpu::TextureFormat::Rgba8Uint,
        },
        false,
    );
    for (src, dst) in [(wrong, b), (a, wrong)] {
        assert!(
            graph
                .dispatch_shader(
                    "mismatched format",
                    COPY,
                    "save",
                    &[
                        (0, 0, ShaderInput::Resource(src)),
                        (0, 1, ShaderInput::Resource(dst))
                    ],
                    grid
                )
                .is_err()
        );
    }
    let args = graph.resource("parameters", Kind::Buffer { bytes: 16 }, true);
    for sampler in [
        wgpu::SamplerDescriptor {
            compare: Some(wgpu::CompareFunction::Less),
            ..Default::default()
        },
        wgpu::SamplerDescriptor {
            anisotropy_clamp: 4,
            ..Default::default()
        },
        wgpu::SamplerDescriptor {
            lod_min_clamp: f32::NAN,
            ..Default::default()
        },
    ] {
        assert!(
            graph
                .dispatch_shader(
                    "sampler",
                    TRANSFORM,
                    "sample_image",
                    &[
                        (0, 0, ShaderInput::Resource(args)),
                        (0, 4, ShaderInput::Resource(b)),
                        (1, 3, ShaderInput::Resource(a)),
                        (1, 5, ShaderInput::Sampler(sampler))
                    ],
                    grid
                )
                .is_err()
        );
    }
    assert!(graph.tasks.is_empty());
    Ok(())
}

#[test]
#[ignore = "requires a GPU"]
fn rdg_reflected_sampler_mrt_indexed_and_indirect_use_one_graph() -> Result<(), String> {
    let r = renderer()?;
    let mut g = FrameGraph::default();
    let original = g.resource("pixels", image(), false);
    let scratch = g.resource("sampled", image(), false);
    let linear = g.resource("saved", image(), false);
    let destinations = ["color", "auxiliary"].map(|n| g.resource(n, image(), false));
    let depth = g.resource(
        "depth",
        Kind::Attachment {
            size: [13, 7],
            format: wgpu::TextureFormat::Depth32Float,
            samples: 1,
        },
        false,
    );
    let args = g.resource("arguments", Kind::Buffer { bytes: 48 }, false);
    let vertices = g.resource("positions", Kind::Buffer { bytes: 24 }, false);
    let indices = g.resource("indices", Kind::Buffer { bytes: 8 }, false);
    g.upload_image(
        "input",
        original.plane(0, 0),
        [17, 57, 143, 255].repeat(13 * 7),
    )?;
    g.upload_buffer(
        "parameters",
        args,
        0,
        words(&[1, 0, 0, 0, 2, 1, 1, 3, 1, 0, 0, 0]),
    )?;
    g.upload_buffer(
        "mesh",
        vertices,
        0,
        [-1f32, -1., 3., -1., -1., 3.]
            .into_iter()
            .flat_map(f32::to_ne_bytes)
            .collect::<Vec<_>>(),
    )?;
    g.upload_buffer(
        "indices",
        indices,
        0,
        [0u16, 1, 2, 0]
            .into_iter()
            .flat_map(u16::to_ne_bytes)
            .collect::<Vec<_>>(),
    )?;
    let sampler = wgpu::SamplerDescriptor::default();
    g.dispatch_shader(
        "sample",
        TRANSFORM,
        "sample_image",
        &[
            (1, 5, ShaderInput::Sampler(sampler)),
            (0, 4, ShaderInput::Resource(scratch)),
            (1, 3, ShaderInput::Plane(original.plane(0, 0))),
            (0, 0, ShaderInput::Range(args, 0..16)),
        ],
        Grid::Direct([2, 1, 1]),
    )?;
    g.dispatch_shader(
        "copy",
        COPY,
        "save",
        &[
            (0, 0, ShaderInput::Resource(scratch)),
            (0, 1, ShaderInput::Resource(linear)),
        ],
        Grid::Indirect {
            buffer: args,
            offset: 16,
        },
    )?;
    for first in [true, false] {
        let colors = destinations.map(|id| ColorOutput {
            plane: id.plane(0, 0),
            clear: first.then_some(wgpu::Color::BLACK),
            blend: None,
            resolve: None,
        });
        let streams = [VertexStream {
            buffer: vertices,
            range: 0..24,
            stride: 8,
            step: wgpu::VertexStepMode::Vertex,
            attributes: &[wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x2,
                offset: 0,
                shader_location: 0,
            }],
        }];
        let bindings = [
            (1, 0, ShaderInput::Range(args, 0..16)),
            (
                0,
                1,
                ShaderInput::Resource(if first { original } else { linear }),
            ),
        ];
        let mut cmd = Raster::fullscreen(DRAW, "mesh", "paint", &colors);
        cmd.bindings = &bindings;
        cmd.streams = &streams;
        cmd.indices = Some(IndexStream {
            buffer: indices,
            range: 0..6,
            format: wgpu::IndexFormat::Uint16,
            base_vertex: 0,
        });
        if !first {
            cmd.work = DrawWork::Indirect {
                buffer: args,
                offset: 28,
            };
        }
        cmd.depth = Some(DepthOutput {
            plane: depth.plane(0, 0),
            clear: first.then_some(1.),
            write: true,
            compare: if first {
                wgpu::CompareFunction::Less
            } else {
                wgpu::CompareFunction::Equal
            },
        });
        g.raster(if first { "geometry" } else { "overlay" }, cmd)?;
    }
    let a = g.read_image("a", destinations[0].plane(0, 0))?;
    let b = g.read_image("b", destinations[1].plane(0, 0))?;
    let mut exec = r.prepare_graph(&g, GraphBudget::with_compute(0))?;
    let stats = exec.shader_batches();
    assert_eq!(stats.logical, 4);
    let groups = if crate::RenderOptimizer::configured() == crate::RenderOptimizer::Native {
        2
    } else {
        1
    };
    assert_eq!((stats.raster, stats.compute), (groups, groups));
    exec.submit_managed(QueuePolicy::Serial)?;
    let data = exec.take_readback().ok_or("no readback")?.wait()?;
    assert_eq!(data[&a], [57, 143, 17, 255].repeat(13 * 7));
    assert_eq!(data[&b], [17, 143, 57, 255].repeat(13 * 7));
    let (submitted, report) = capture(|| exec.submit_parallel(QueuePolicy::Serial, 4));
    submitted?;
    let retry = exec
        .take_readback()
        .ok_or("missing parallel readback")?
        .wait()?;
    assert_eq!(data, retry);
    let ranges = exec.recording_ranges();
    if workers::pool().is_some() {
        assert!(ranges > 1 && ranges <= 4)
    }
    let event = report
        .events
        .iter()
        .find(|v| v["type"] == "recording")
        .ok_or("recording not reported")?;
    assert_eq!(event["ranges"].as_array().unwrap().len(), ranges);
    let spans = event["spans"].as_array().ok_or("missing CPU spans")?;
    assert_eq!(spans.len(), ranges);
    for span in spans {
        assert!(span["worker"].as_u64() < event["threads"].as_u64());
        assert!(
            span["start_ns"].as_u64() <= span["end_ns"].as_u64()
                && span["end_ns"].as_u64() <= event["elapsed_ns"].as_u64()
        );
    }
    if let Some(timing) = exec.submitted_timing() {
        let sample = timing.poll()?.ok_or("recording queries did not retire")?;
        assert!(sample.command_error.is_none(), "{:?}", sample.command_error);
        assert_eq!(sample.commands.len(), 6 + 2 * groups);
        assert_eq!(
            sample
                .commands
                .iter()
                .filter(|c| c.passes.len() == 2)
                .count(),
            if groups == 1 { 2 } else { 0 }
        );
        assert!(sample.commands.iter().all(|c| !c.independent
            && c.range[0] <= c.range[1]
            && c.range[1] <= sample.summary.gpu_ns));
        let graph = report
            .graphs
            .iter()
            .find(|(_, p)| p.timing_id == Some(timing.id()))
            .ok_or("missing timed graph")?;
        assert_eq!(graph.1.passes.len(), 10);
    }
    report.save_test("recording")?;
    if groups == 1 {
        for end in event["ranges"]
            .as_array()
            .ok_or("missing ranges")?
            .iter()
            .filter_map(|r| r[1].as_u64())
        {
            assert_ne!(end, 5, "worker split a compute group");
            assert_ne!(end, 7, "worker split a raster group");
        }
    }
    println!(
        "MRT {:?} {stats:?} CPU ranges={ranges}",
        r.device.adapter_info().backend
    );
    Ok(())
}

#[test]
#[ignore = "requires a GPU"]
fn rdg_structured_kernel_crosses_native_queues() -> Result<(), String> {
    let r = renderer()?;
    let mut g = FrameGraph::default();
    let a = g.resource("records", Kind::Buffer { bytes: 1024 }, false);
    let color = g.resource("other", image(), false);
    let fragment = "@vertex fn v(@builtin(vertex_index)i:u32)->@builtin(position) vec4f {return vec4f(array<vec2f,3>(vec2f(-1.,-1.),vec2f(3.,-1.),vec2f(-1.,3.))[i],0.,1.);}@fragment fn f()->@location(0)vec4f{return vec4f(1.);}";
    let compute = "struct Point{v:vec4u} @group(0) @binding(0) var<storage,read_write> data:array<Point>; @compute @workgroup_size(32) fn main(@builtin(global_invocation_id)n:vec3u){data[n.x].v=vec4u(n.x,n.x+1u,77u,1u);}";
    let task = g.dispatch_shader(
        "typed output",
        compute,
        "main",
        &[(0, 0, ShaderInput::Resource(a))],
        Grid::Direct([2, 1, 1]),
    )?;
    let colors = [ColorOutput {
        plane: color.plane(0, 0),
        clear: Some(wgpu::Color::BLACK),
        blend: None,
        resolve: None,
    }];
    g.raster(
        "independent",
        Raster::fullscreen(fragment, "v", "f", &colors),
    )?;
    g.export(color)?;
    let output = g.read_buffer("read", a, 0..1024)?;
    let mut graph = r.prepare_graph(&g, GraphBudget::with_compute(1024))?;
    let native = graph.independent();
    if native {
        assert_eq!(graph.compute_candidates().collect::<Vec<_>>(), [task]);
    }
    r.device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|e| e.to_string())?;
    for p in [
        QueuePolicy::Serial,
        QueuePolicy::Overlap,
        QueuePolicy::GraphicsFirst,
    ] {
        graph.submit_managed(p)?;
        let data = graph.take_readback().ok_or("no readback")?.wait()?;
        assert_eq!(graph.used_independent(), native && p != QueuePolicy::Serial);
        for (i, item) in data[&output].chunks_exact(16).enumerate() {
            assert_eq!(item, words(&[i as u32, i as u32 + 1, 77, 1]));
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires a GPU"]
fn rdg_crossing_consumers_retire_before_later_fork() -> Result<(), String> {
    let r = renderer()?;
    let mut g = FrameGraph::default();
    let kind = Kind::Buffer { bytes: 1024 };
    let a = g.resource("late consumer", kind, false);
    let b = g.resource("next output", kind, false);
    let make = |v| {
        format!("@group(0) @binding(0) var<storage,read_write> value:array<u32>;
    @compute @workgroup_size(64) fn main(@builtin(global_invocation_id)id:vec3u){{value[id.x]=id.x+{v}u;}}")
    };
    let first = g.storage_kernel("A", &make(1), &[a], [4, 1, 1])?;
    independent_color(&mut g)?;
    let gate = g.resource("gate", Kind::Buffer { bytes: 4 }, false);
    let ready = g.upload_buffer("required upload", gate, 0, words(&[17]))?;
    g.depends_on(ready, 1)?;
    let second = g.storage_kernel("B", &make(11), &[b], [4, 1, 1])?;
    g.depends_on(second, ready)?;
    independent_color(&mut g)?;
    let br = g.read_buffer("B first", b, 0..1024)?;
    let ar = g.read_buffer("A last", a, 0..1024)?;
    let mut exec = r.prepare_graph(&g, GraphBudget::with_compute(1024))?;
    if !r.compute.independent() {
        return Ok(());
    }
    assert_eq!(
        exec.compute_candidates().collect::<Vec<_>>(),
        [first, second]
    );
    assert_eq!(exec.private_bytes(), 1024);
    assert_eq!(
        exec.join_points().collect::<Vec<_>>(),
        [(second, 1), (br, 1)]
    );
    for policy in [
        QueuePolicy::Serial,
        QueuePolicy::Overlap,
        QueuePolicy::GraphicsFirst,
    ] {
        let (result, proof) = capture(|| exec.submit_managed(policy));
        result?;
        let data = exec.take_readback().ok_or("missing results")?.wait()?;
        if policy != QueuePolicy::Serial {
            proof.save_test("crossing-consumers")?;
            assert!(exec.used_independent());
            assert!(proof.events.iter().any(|e| e["type"] == "queue_plan"
                && e["boundary_joins"] == 1
                && e["return_bytes"] == 1024));
        }
        assert_eq!(data[&br], words(&(11..267).collect::<Vec<_>>()));
        assert_eq!(data[&ar], words(&(1..257).collect::<Vec<_>>()));
    }
    Ok(())
}

#[cfg(not(target_family = "wasm"))]
#[test]
#[ignore = "requires a GPU"]
fn rdg_record_inside_a_single_fork_keeps_merged_draws_and_waits() -> Result<(), String> {
    let r = renderer()?;
    let mut g = FrameGraph::default();
    let value = g.resource("producer", Kind::Buffer { bytes: 256 }, false);
    let shader = "@group(0) @binding(0) var<storage,read_write> v:array<u32>; @compute @workgroup_size(64) fn main(@builtin(global_invocation_id)i:vec3u){v[i.x]=i.x+101u;}";
    g.storage_kernel("generate", shader, &[value], [1; 3])?;
    let raster = "@vertex fn v(@builtin(vertex_index)i:u32)->@builtin(position)vec4f{
        return vec4f(array<vec2f,3>(vec2f(-1.,-1.),vec2f(3.,-1.),vec2f(-1.,3.))[i],0.,1.);
    } @fragment fn f()->@location(0) vec4f{return vec4f(0.);}";
    for _ in 0..8 {
        let color = g.resource("work", image(), false);
        for clear in [Some(wgpu::Color::BLACK), None] {
            let outputs = [ColorOutput {
                plane: color.plane(0, 0),
                clear,
                blend: None,
                resolve: None,
            }];
            g.raster("material", Raster::fullscreen(raster, "v", "f", &outputs))?;
        }
        g.export(color)?;
    }
    let read = g.read_buffer("first consumer", value, 0..256)?;
    let mut exec = r.prepare_graph(&g, GraphBudget::with_compute(256))?;
    if !exec.independent() || workers::pool().is_none() {
        return Ok(());
    }
    let stats = exec.shader_batches();
    assert_eq!(stats.raster, 8);
    for policy in [
        QueuePolicy::Serial,
        QueuePolicy::Overlap,
        QueuePolicy::GraphicsFirst,
    ] {
        let (submit, report) = capture(|| exec.submit_parallel(policy, 3));
        submit?;
        let data = exec.take_readback().ok_or("no results")?.wait()?;
        assert_eq!(data[&read], words(&(101..165).collect::<Vec<_>>()));
        assert!(exec.recording_ranges() > 1);
        assert!(
            report
                .events
                .iter()
                .any(|e| e.to_string().contains("graphics inside compute fork"))
        );
        assert_eq!(exec.used_independent(), policy != QueuePolicy::Serial);
    }
    Ok(())
}

#[test]
#[ignore = "requires GPU indirect draws"]
fn rdg_geometry_consumes_private_vertices_indices_and_arguments_from_one_buffer()
-> Result<(), String> {
    let r = renderer()?;
    let mut g = FrameGraph::default();
    let input = g.resource("visible", Kind::Buffer { bytes: 16 }, false);
    let mesh = g.resource("geometry stream", Kind::Buffer { bytes: 512 }, false);
    let kind = Kind::Image {
        size: [64, 32],
        mips: 1,
        layers: 1,
        format: wgpu::TextureFormat::Rgba8Unorm,
    };
    let color = g.resource("generated triangle", kind, false);
    let other = g.resource("unrelated branch", kind, false);
    let upload = g.upload_buffer("visibility", input, 0, words(&[1, 0, 0, 0]))?;
    let generate = r#"
        @group(0) @binding(0) var<storage,read_write> mesh:array<u32>;
        @group(1) @binding(1) var<uniform> visibility:vec4u;
        @compute @workgroup_size(1) fn build() {
            let points=array<f32,6>(-1.,-1.,3.,-1.,-1.,3.);
            for(var i=0u;i<6u;i++){mesh[i]=bitcast<u32>(points[i]);}
            mesh[8]=0u;mesh[9]=1u;mesh[10]=2u;
            mesh[12]=select(0u,3u,visibility.x!=0u);
            mesh[13]=1u;mesh[14]=0u;mesh[15]=0u;mesh[16]=0u;
        }"#;
    let producer = g.dispatch_shader(
        "emit geometry",
        generate,
        "build",
        &[
            (0, 0, ShaderInput::Range(mesh, 256..336)),
            (1, 1, ShaderInput::Resource(input)),
        ],
        Grid::Direct([1; 3]),
    )?;
    let draw = r#"
        @vertex fn full(@builtin(vertex_index)i:u32)->@builtin(position)vec4f{
            return vec4f(array<vec2f,3>(vec2f(-1.,-1.),vec2f(3.,-1.),vec2f(-1.,3.))[i],0.,1.);
        }
        @vertex fn mesh(@location(0) pos:vec2f)->@builtin(position)vec4f{return vec4f(pos,0.,1.);}
        @fragment fn paint()->@location(0)vec4f{return vec4f(0.,1.,0.,1.);}"#;
    let target = |r: Resource| {
        [ColorOutput {
            plane: r.plane(0, 0),
            clear: Some(wgpu::Color::RED),
            blend: None,
            resolve: None,
        }]
    };
    g.raster(
        "independent draw",
        Raster::fullscreen(draw, "full", "paint", &target(other)),
    )?;
    g.export(other)?;
    let streams = [VertexStream {
        buffer: mesh,
        range: 256..280,
        stride: 8,
        step: wgpu::VertexStepMode::Vertex,
        attributes: &[wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x2,
            offset: 0,
            shader_location: 0,
        }],
    }];
    let colors = target(color);
    let mut cmd = Raster::fullscreen(draw, "mesh", "paint", &colors);
    cmd.streams = &streams;
    cmd.indices = Some(IndexStream {
        buffer: mesh,
        range: 288..300,
        format: wgpu::IndexFormat::Uint32,
        base_vertex: 0,
    });
    cmd.work = DrawWork::Indirect {
        buffer: mesh,
        offset: 304,
    };
    let consumer = g.raster("draw generated mesh", cmd)?;
    let read = g.read_image("geometry result", color.plane(0, 0))?;
    let mut fast = r.prepare_graph(&g, GraphBudget::with_compute(96))?;
    g.dedicate(mesh)?;
    let mut reference = r.prepare_graph(&g, GraphBudget::with_compute(96))?;
    let available = r.compute.independent();
    if available {
        assert_eq!(fast.compute_candidates().collect::<Vec<_>>(), [producer]);
        assert_eq!(fast.join_points().collect::<Vec<_>>(), [(consumer, 1)]);
        assert_eq!(fast.transfer_bytes(), (0, 0));
        assert_eq!(reference.transfer_bytes(), (0, 80));
    }
    for (i, policy) in [
        QueuePolicy::Serial,
        QueuePolicy::Overlap,
        QueuePolicy::GraphicsFirst,
        QueuePolicy::Serial,
        QueuePolicy::GraphicsFirst,
        QueuePolicy::Overlap,
    ]
    .into_iter()
    .enumerate()
    {
        let visible = i % 2 == 1;
        for (direct, executor) in [(true, &mut fast), (false, &mut reference)] {
            executor.update_upload(upload, words(&[u32::from(visible), 0, 0, 0]))?;
            let (result, trace) = capture(|| executor.submit_managed(policy));
            result?;
            let pixels = executor
                .take_readback()
                .ok_or("missing geometry readback")?
                .wait()?;
            let expected = if visible {
                [0, 255, 0, 255]
            } else {
                [255, 0, 0, 255]
            };
            assert_eq!(pixels[&read].len(), 64 * 32 * 4);
            assert!(pixels[&read].chunks_exact(4).all(|color| color == expected));
            let independent = available && policy != QueuePolicy::Serial;
            assert_eq!(executor.used_independent(), independent);
            assert_eq!(executor.used_direct(), direct && independent);
            assert!(trace.issues.is_empty(), "{:?}", trace.issues);
            executor.poll();
            if direct && i == 5 {
                trace.save_test("geometry-handoff")?;
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires a GPU"]
fn rdg_shader_consumers_borrow_exact_texture_and_buffer_versions() -> Result<(), String> {
    let r = renderer()?;
    let mut g = FrameGraph::default();
    let seed = g.resource("seed", Kind::Buffer { bytes: 16 }, false);
    let payload = g.resource("material parameters", Kind::Buffer { bytes: 512 }, false);
    let plane = g
        .resource(
            "material array",
            Kind::Image {
                size: [64, 32],
                mips: 2,
                layers: 2,
                format: wgpu::TextureFormat::Rgba8Unorm,
            },
            false,
        )
        .plane(1, 1);
    let mut target = |name| {
        g.resource(
            name,
            Kind::Image {
                size: [32, 16],
                mips: 1,
                layers: 1,
                format: wgpu::TextureFormat::Rgba8Unorm,
            },
            false,
        )
    };
    let light = target("lighting");
    let output = target("window");
    let upload = g.upload_buffer("seed", seed, 0, words(&[7, 0, 0, 0]))?;
    let producer = r#"
        @group(0) @binding(1) var<uniform> seed:vec4u;
        @group(0) @binding(2) var dst:texture_storage_2d<rgba8unorm,write>;
        @group(0) @binding(3) var<storage,read_write> data:array<u32>;
        @compute @workgroup_size(8,8) fn build(@builtin(global_invocation_id) p:vec3u) {
            textureStore(dst,p.xy,vec4f(f32(seed.x+p.x)/255.,0.,0.,1.));
            if all(p.xy==vec2u(0)){ data[0]=seed.x+11u; data[1]=seed.x+17u; data[3]=seed.x+23u; }
        }"#;
    let fields = || ShaderInput::Range(payload, 256..272);
    let id = g.dispatch_shader(
        "material",
        producer,
        "build",
        &[
            (0, 1, ShaderInput::Resource(seed)),
            (0, 2, ShaderInput::Plane(plane)),
            (0, 3, fields()),
        ],
        Grid::Direct([4, 2, 1]),
    )?;
    let source = r#"
        @vertex fn v(@builtin(vertex_index)i:u32)->@builtin(position) vec4f{
            return vec4f(array<vec2f,3>(vec2f(-1.,-1.),vec2f(3.,-1.),vec2f(-1.,3.))[i],0.,1.);
        }
        @fragment fn light()->@location(0)vec4f{return vec4f(0.,0.,1.,1.);}
        @group(0) @binding(4) var tex:texture_2d<f32>;
        @group(1) @binding(3) var<uniform> data:vec4u;
        @group(1) @binding(2) var lit:texture_2d<f32>;
        @fragment fn compose(@builtin(position)p:vec4f)->@location(0)vec4f{
            let x=vec2i(p.xy);
            return vec4f(textureLoad(tex,x,0).r,f32(data.x)/255.,textureLoad(lit,x,0).b,1.);
        }"#;
    let colors = |id: Resource| {
        [ColorOutput {
            plane: id.plane(0, 0),
            clear: Some(wgpu::Color::BLACK),
            blend: None,
            resolve: None,
        }]
    };
    g.raster(
        "lighting",
        Raster::fullscreen(source, "v", "light", &colors(light)),
    )?;
    let outputs = colors(output);
    let mut composite = Raster::fullscreen(source, "v", "compose", &outputs);
    let inputs = [
        (0, 4, ShaderInput::Plane(plane)),
        (1, 3, fields()),
        (1, 2, ShaderInput::Resource(light)),
    ];
    composite.bindings = &inputs;
    g.raster("compose", composite)?;
    let pixels = g.read_image("frame", output.plane(0, 0))?;
    let mut native = r.prepare_graph(&g, GraphBudget::with_compute(2080))?;
    if r.compute.independent() {
        assert!(native.independent());
        assert_eq!(native.compute_candidates().collect::<Vec<_>>(), [id]);
        assert_eq!(native.transfer_bytes(), (0, 0));
    }
    // Exact readbacks can borrow both results. Pinning one allocation
    // restores just its publication, including the original byte offset.
    let inspect = g.read_buffer("inspect parameters", payload, 256..272)?;
    let view = g.read_image("inspect material", plane)?;
    let copied_params = g.resource("parameter copy", Kind::Buffer { bytes: 32 }, false);
    let copied_image = g.resource(
        "image copy",
        Kind::Image {
            size: [32, 16],
            format: wgpu::TextureFormat::Rgba8Unorm,
            mips: 1,
            layers: 1,
        },
        false,
    );
    g.copy_buffer("copy suffix", payload, 260..272, copied_params, 8)?;
    g.copy_image("copy material", plane, copied_image.plane(0, 0))?;
    let suffix = g.read_buffer("copied suffix", copied_params, 8..20)?;
    let clone = g.read_image("copied plane", copied_image.plane(0, 0))?;
    let mut observed = r.prepare_graph(&g, GraphBudget::with_compute(2080))?;
    g.dedicate(payload)?;
    let mut mixed = r.prepare_graph(&g, GraphBudget::with_compute(2080))?;
    g.dedicate(plane.image)?;
    g.dedicate(seed)?;
    let mut copied = r.prepare_graph(&g, GraphBudget::with_compute(2080))?;
    if r.compute.independent() {
        assert_eq!(observed.transfer_bytes(), (0, 0));
        assert_eq!(mixed.transfer_bytes(), (0, 16));
        assert_eq!(copied.transfer_bytes(), (16, 2064));
    }
    for (i, mode) in [
        QueuePolicy::Overlap,
        QueuePolicy::Serial,
        QueuePolicy::GraphicsFirst,
        QueuePolicy::Overlap,
        QueuePolicy::Serial,
    ]
    .into_iter()
    .enumerate()
    {
        let seed = 18 + i as u32 * 13;
        let mut expected = None;
        for (j, exec) in [&mut native, &mut observed, &mut mixed, &mut copied]
            .into_iter()
            .enumerate()
        {
            exec.update_upload(upload, words(&[seed, 0, 0, 0]))?;
            let (work, trace) = capture(|| exec.submit_managed(mode));
            work?;
            let raw = exec
                .take_readback()
                .ok_or("no composition readback")?
                .wait()?;
            let split = r.compute.independent() && mode != QueuePolicy::Serial;
            assert_eq!(exec.used_independent(), split);
            assert_eq!(exec.used_direct(), split && j < 3);
            if j > 0 {
                assert_eq!(raw[&inspect], words(&[seed + 11, seed + 17, 0, seed + 23]));
                for (p, rgba) in raw[&view].chunks_exact(4).enumerate() {
                    assert_eq!(rgba, [seed as u8 + (p % 32) as u8, 0, 0, 255]);
                }
                assert_eq!(raw[&view].len(), 2048);
                assert_eq!(raw[&clone], raw[&view]);
                assert_eq!(raw[&suffix], words(&[seed + 17, 0, seed + 23]));
            }
            if let Some(reference) = &expected {
                assert_eq!(&raw[&pixels], reference);
            } else {
                for (p, rgba) in raw[&pixels].chunks_exact(4).enumerate() {
                    assert_eq!(
                        rgba,
                        [seed as u8 + (p % 32) as u8, seed as u8 + 11, 255, 255]
                    );
                }
                expected = Some(raw[&pixels].clone());
            }
            assert!(trace.issues.is_empty(), "{:?}", trace.issues);
            exec.poll();
            if i == 2 && j == 0 {
                trace.save_test("shader-handoff")?;
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires a GPU"]
fn rdg_indirect_native_grid_is_checked_after_its_gpu_producer() -> Result<(), String> {
    let r = renderer()?;
    let mut g = FrameGraph::default();
    let source = g.resource("count", Kind::Buffer { bytes: 4 }, false);
    let args = g.resource("argument arena", Kind::Buffer { bytes: 64 }, false);
    let target = g.resource("result", Kind::Buffer { bytes: 256 }, false);
    let color = g.resource(
        "color",
        Kind::Image {
            size: [256, 128],
            format: wgpu::TextureFormat::Rgba8Unorm,
            mips: 1,
            layers: 1,
        },
        false,
    );
    let upload = g.upload_buffer("job count", source, 0, words(&[3]))?;
    g.upload_buffer("existing values", target, 0, words(&[11]).repeat(64))?;
    let prepare="@group(0) @binding(0) var<storage,read_write> args:array<u32>;
        @group(0) @binding(1) var<storage,read> src:array<u32>;
        @compute @workgroup_size(1) fn main(){args[2]=33u;args[3]=src[0];args[4]=1u;args[5]=1u;args[6]=44u;}";
    let write = g.storage_kernel("compute arguments", prepare, &[args, source], [1; 3])?;
    let update="@group(0) @binding(1) var<storage,read_write> out:array<u32>;
        @compute @workgroup_size(1) fn update(@builtin(global_invocation_id) id:vec3u){if id.x<64u{out[id.x]+=id.x+1u;}}";
    let grid = Grid::Indirect {
        buffer: args,
        offset: 12,
    };
    let job = g.dispatch_shader(
        "indirect",
        update,
        "update",
        &[(0, 1, ShaderInput::Resource(target))],
        grid,
    )?;
    let independent = "@vertex fn v(@builtin(vertex_index)i:u32)->@builtin(position) vec4f{return vec4f(array<vec2f,3>(vec2f(-1.,-1.),vec2f(3.,-1.),vec2f(-1.,3.))[i],0.,1.);} @fragment fn f()->@location(0)vec4f{return vec4f(1.);}";
    let outputs = [ColorOutput {
        plane: color.plane(0, 0),
        blend: None,
        resolve: None,
        clear: Some(wgpu::Color::BLACK),
    }];
    g.raster(
        "independent",
        Raster::fullscreen(independent, "v", "f", &outputs),
    )?;
    g.export(color)?;
    let read = g.read_buffer("result", target, 0..256)?;
    let verify = g.read_buffer("arguments", args, 8..28)?;
    let mut exec = r.prepare_graph(&g, GraphBudget::with_compute(268))?;
    let native = r.compute.independent();
    if native {
        assert_eq!(
            g.kernels()
                .find(|k| k.pass == job)
                .ok_or("missing grid")?
                .grid,
            grid
        );
        assert_eq!(exec.compute_candidates().collect::<Vec<_>>(), [job]);
        assert_eq!(exec.forks().collect::<Vec<_>>(), [Some(write)]);
        assert_eq!(exec.private_bytes(), 268);
        assert!(
            !r.prepare_graph(&g, GraphBudget::with_compute(267))?
                .compute_candidates()
                .any(|i| i == job)
        );
    }
    let limit = r.device.limits().max_compute_workgroups_per_dimension;
    for (mode, count) in [
        (QueuePolicy::Serial, 5u32),
        (QueuePolicy::Overlap, 17),
        (QueuePolicy::GraphicsFirst, 0),
        (QueuePolicy::Overlap, limit + 1),
        (QueuePolicy::GraphicsFirst, 39),
        (QueuePolicy::Serial, 7),
    ] {
        exec.update_upload(upload, words(&[count]))?;
        let (work, report) = capture(|| exec.submit_managed(mode));
        work?;
        let output = exec
            .take_readback()
            .ok_or("missing indirect output")?
            .wait()?;
        assert_eq!(
            exec.used_independent(),
            native && mode != QueuePolicy::Serial
        );
        assert_eq!(output[&verify], words(&[33, count, 1, 1, 44]));
        let valid = if count <= limit { count } else { 0 };
        for (i, word) in output[&read].chunks_exact(4).enumerate() {
            let i = i as u32;
            let expected = if i < valid { 12 + i } else { 11 };
            assert_eq!(word, expected.to_le_bytes(), "{mode:?} {count} group {i}");
        }
        exec.poll();
        if exec.used_independent() {
            assert!(
                report
                    .events
                    .iter()
                    .any(|e| e["type"] == "queue_plan" && e["indirect_checks"] == 1)
            );
            if count == 39 {
                report.save_test("indirect")?;
            }
        }
    }
    println!(
        "indirect grid {:?} native={native}",
        r.device.adapter_info().backend
    );
    Ok(())
}

#[test]
#[ignore = "requires a GPU"]
fn rdg_native_multi_output_dispatch_only_publishes_live_results() -> Result<(), String> {
    let r = renderer()?;
    let mut g = FrameGraph::default();
    let mut buffer = |label| g.resource(label, Kind::Buffer { bytes: 256 }, false);
    let a = buffer("in-place");
    let b = buffer("internal only");
    let c = buffer("published");
    let image = Kind::Image {
        size: [8, 8],
        format: wgpu::TextureFormat::Rgba8Unorm,
        mips: 1,
        layers: 1,
    };
    let t = g.resource("map", image, false);
    let set = g.upload_buffer("seed", a, 0, words(&[3]).repeat(64))?;
    let program = r#"
        @group(1) @binding(7) var<storage,read_write> a:array<u32>;
        @group(0) @binding(5) var<storage,read_write> b:array<u32>;
        @group(0) @binding(1) var t:texture_storage_2d<rgba8unorm,write>;
        @compute @workgroup_size(8,8) fn emit(@builtin(global_invocation_id)p:vec3u){
            let i=p.y*8u+p.x;
            a[i]+=i+1u;
            if i==0u{b[0]=a[i]*3u;}
            textureStore(t,p.xy,vec4f(0.,1.,0.,1.));
        }"#;
    let first = g.dispatch_shader(
        "material fields",
        program,
        "emit",
        &[
            (1, 7, ShaderInput::Resource(a)),
            (0, 5, ShaderInput::Resource(b)),
            (0, 1, ShaderInput::Resource(t)),
        ],
        Grid::Direct([1; 3]),
    )?;
    let other="@group(0) @binding(0) var<storage,read_write> out:array<u32>; @group(0) @binding(1) var<storage,read> src:array<u32>;
    @compute @workgroup_size(64) fn main(@builtin(global_invocation_id)p:vec3u){out[p.x]=src[p.x]+13u;}";
    let next = g.storage_kernel("resolve", other, &[c, b], [1; 3])?;
    let independent = "@vertex fn v(@builtin(vertex_index)i:u32)->@builtin(position) vec4f{return vec4f(array<vec2f,3>(vec2f(-1.,-1.),vec2f(3.,-1.),vec2f(-1.,3.))[i],0.,1.);} @fragment fn f()->@location(0)vec4f{return vec4f(1.);}";
    for _ in 0..2 {
        let color = g.resource(
            "independent",
            Kind::Attachment {
                size: [128, 128],
                format: wgpu::TextureFormat::Rgba8Unorm,
                samples: 1,
            },
            false,
        );
        let outputs = [ColorOutput {
            plane: color.plane(0, 0),
            blend: None,
            resolve: None,
            clear: Some(wgpu::Color::BLACK),
        }];
        g.raster(
            "opaque",
            Raster::fullscreen(independent, "v", "f", &outputs),
        )?;
        g.export(color)?;
    }
    let read = g.read_buffer("first result", a, 0..256)?;
    let map = g.read_image("color result", t.plane(0, 0))?;
    let last = g.read_buffer("last result", c, 0..256)?;
    let (exec, setup) = capture(|| r.prepare_graph(&g, GraphBudget::with_compute(1024)));
    let mut exec = exec?;
    let native = r.compute.independent();
    if native {
        assert!(exec.independent(), "{:?}", setup.events);
        assert_eq!(exec.compute_candidates().collect::<Vec<_>>(), [first, next]);
        assert_eq!(exec.join_points().collect::<Vec<_>>(), [(read, 2)]);
        assert_eq!(exec.private_bytes(), 1024);
    }
    for (i, mode) in [
        QueuePolicy::Serial,
        QueuePolicy::Overlap,
        QueuePolicy::GraphicsFirst,
        QueuePolicy::Overlap,
        QueuePolicy::Serial,
    ]
    .into_iter()
    .enumerate()
    {
        let seed = 7 + i as u32;
        exec.update_upload(set, words(&[seed]).repeat(64))?;
        let (work, trace) = capture(|| exec.submit_managed(mode));
        work?;
        let raw = exec
            .take_readback()
            .ok_or("missing multiple results")?
            .wait()?;
        assert_eq!(
            exec.used_independent(),
            native && mode != QueuePolicy::Serial
        );
        for (j, x) in raw[&read].chunks_exact(4).enumerate() {
            assert_eq!(x, (seed + j as u32 + 1).to_le_bytes());
        }
        for (j, x) in raw[&last].chunks_exact(4).enumerate() {
            assert_eq!(
                x,
                (13 + if j == 0 { (seed + 1) * 3 } else { 0 }).to_le_bytes()
            );
        }
        assert_eq!(raw[&map], [0, 255, 0, 255].repeat(64));
        exec.poll();
        if exec.used_independent() {
            let selected = trace
                .events
                .iter()
                .find(|v| v["type"] == "queue_plan")
                .ok_or("missing queue report")?;
            assert_eq!(selected["return_bytes"], 0);
            assert_eq!(selected["direct_bytes"], 768);
            assert_eq!(selected["input_bytes"], 0);
            assert_eq!(selected["staged_direct_bytes"], 256);
            assert_eq!(selected["internal_reads"], 1);
            let ids = selected["published"]
                .as_array()
                .ok_or("missing published resources")?;
            assert_eq!(ids.len(), 3);
            assert!(!ids.contains(&serde_json::json!(b.0)));

            trace.save_test("multi-output")?;
        }
    }
    println!(
        "multi-output {:?} native={native}",
        r.device.adapter_info().backend
    );
    Ok(())
}

#[test]
#[ignore = "requires a GPU"]
fn rdg_native_plane_and_byte_views_preserve_neighbors_and_budget() -> Result<(), String> {
    let r = renderer()?;
    let device = &r.device;
    let native = r.compute.independent();
    let draw = |g: &mut FrameGraph| -> Result<(), String> {
        let id = g.resource(
            "independent draw",
            Kind::Image {
                size: [128, 128],
                format: wgpu::TextureFormat::Rgba8Unorm,
                mips: 1,
                layers: 1,
            },
            false,
        );
        let source = "@vertex fn v(@builtin(vertex_index)i:u32)->@builtin(position)vec4f{return vec4f(array<vec2f,3>(vec2f(-1.,-1.),vec2f(3.,-1.),vec2f(-1.,3.))[i],0.,1.);}@fragment fn f()->@location(0)vec4f{return vec4f(.7,.1,.35,1.);}";
        let target = [ColorOutput {
            plane: id.plane(0, 0),
            blend: None,
            resolve: None,
            clear: Some(wgpu::Color::BLACK),
        }];
        g.raster("independent", Raster::fullscreen(source, "v", "f", &target))?;
        g.export(id)
    };
    let mut g = FrameGraph::default();
    let kind = Kind::Image {
        size: [130, 70],
        mips: 3,
        layers: 3,
        format: wgpu::TextureFormat::Rgba8Unorm,
    };
    let src = g.resource("source array", kind, false);
    let dst = g.resource("result array", kind, false);
    let args = g.resource("records", Kind::Buffer { bytes: 512 }, false);
    let n = 65 * 35;
    let cap = 2 * n as u64 * 4 + 16;
    let source = src.plane(1, 2);
    let result = dst.plane(1, 1);
    let other = dst.plane(1, 0);
    g.upload_buffer("select channels", args, 256, words(&[1, 0, 0, 0]))?;
    g.upload_image("source", source, [7u8, 17, 87, 255].repeat(n))?;
    g.upload_image("sentinel", other, [66u8, 2, 3, 4].repeat(n))?;
    let producer = g.dispatch_shader(
        "array filter",
        TRANSFORM,
        "sample_image",
        &[
            (0, 0, ShaderInput::Range(args, 256..272)),
            (0, 4, ShaderInput::Plane(result)),
            (1, 3, ShaderInput::Plane(source)),
            (1, 5, ShaderInput::Sampler(Default::default())),
        ],
        Grid::Direct([9, 5, 1]),
    )?;
    draw(&mut g)?;
    let check = g.read_image("unaffected plane", other)?;
    let read = g.read_image("result plane", result)?;
    let mut exec = r.prepare_graph(&g, GraphBudget::with_compute(cap))?;
    if native {
        assert!(exec.independent());
        assert_eq!(exec.compute_candidates().collect::<Vec<_>>(), [producer]);
        assert_eq!(exec.private_bytes(), cap);
        assert_eq!(exec.join_points().collect::<Vec<_>>(), [(read, 1)]);
        assert_eq!(exec.transfer_bytes(), (0, 0));
        assert!(
            !r.prepare_graph(&g, GraphBudget::with_compute(cap - 1))?
                .independent()
        );
    }
    for mode in [
        QueuePolicy::Serial,
        QueuePolicy::Overlap,
        QueuePolicy::GraphicsFirst,
    ] {
        let (work, report) = capture(|| exec.submit_managed(mode));
        work?;
        let data = exec.take_readback().ok_or("no plane data")?.wait()?;
        assert_eq!(
            exec.used_independent(),
            native && mode != QueuePolicy::Serial
        );
        assert!(data[&check].chunks_exact(4).all(|c| c == [66, 2, 3, 4]));
        assert!(data[&read].chunks_exact(4).all(|c| c == [17, 87, 7, 255]));
        exec.poll();
        if exec.used_independent() {
            let event = report
                .events
                .iter()
                .find(|v| v["type"] == "queue_plan")
                .ok_or("missing native plan")?;
            assert_eq!(event["staged_direct_bytes"], 9_116);
            assert_eq!(event["direct_bytes"], 9_100);
            report.save_test("subresources")?;
        }
    }
    let mut g = FrameGraph::default();
    let data = g.resource("array", Kind::Buffer { bytes: 1024 }, false);
    g.upload_buffer("all words", data, 0, words(&[42]).repeat(256))?;
    let wgsl = "@group(0) @binding(5) var<storage,read_write> data:array<u32>;
        @compute @workgroup_size(64) fn update(@builtin(global_invocation_id)i:vec3u){
            data[i.x]+=i.x+arrayLength(&data);
        }";
    g.dispatch_shader(
        "edit subrange",
        wgsl,
        "update",
        &[(0, 5, ShaderInput::Range(data, 256..512))],
        Grid::Direct([1; 3]),
    )?;
    draw(&mut g)?;
    let output = g.read_buffer("all words", data, 0..1024)?;
    for mode in [
        QueuePolicy::Serial,
        QueuePolicy::Overlap,
        QueuePolicy::GraphicsFirst,
    ] {
        let frame = r.submit_graph(
            &g,
            &[],
            GraphBudget {
                compute: 256,
                ..Default::default()
            },
            mode,
        )?;
        assert_eq!(frame.independent, native && mode != QueuePolicy::Serial);
        if frame.independent {
            assert_eq!(frame.private_bytes, 256);
        }
        let raw = frame.readback.ok_or("missing array result")?.wait()?;
        for (i, word) in raw[&output].chunks_exact(4).enumerate() {
            let expected = if (64..128).contains(&i) {
                42 + i as u32
            } else {
                42
            };
            assert_eq!(word, expected.to_le_bytes());
        }
    }
    println!(
        "native slices {:?} {native} image+uniform={cap} buffer=256",
        device.adapter_info().backend
    );
    Ok(())
}

#[test]
#[ignore = "requires a GPU"]
fn rdg_private_image_split_skips_read_transitions_and_survives_replay() -> Result<(), String> {
    let r = renderer()?;
    let mut g = FrameGraph::default();
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let image = Kind::Image {
        size: [128, 128],
        mips: 1,
        layers: 1,
        format,
    };
    let src = g.resource("original", image, false);
    let a = g.resource("first sample", image, false);
    let b = g.resource("other sample", image, false);
    let result = g.resource("product", image, false);
    let seed = g.upload_image(
        "input pixels",
        src.plane(0, 0),
        [5u8, 9, 27, 255].repeat(128 * 128),
    )?;
    let grid = Grid::Direct([16, 16, 1]);
    let read = |t| ShaderInput::Resource(t);
    let mut copy = |label, dst| {
        g.dispatch_shader(
            label,
            COPY,
            "save",
            &[(0, 0, read(src)), (0, 1, read(dst))],
            grid,
        )
    };
    let first = copy("producer A", a)?;
    let second = copy("producer B", b)?;
    let mix = "@group(0) @binding(1) var a:texture_2d<f32>;
        @group(0) @binding(4) var b:texture_2d<f32>;
        @group(0) @binding(0) var dst:texture_storage_2d<rgba8unorm,write>;
        @compute @workgroup_size(8,8) fn combine(@builtin(global_invocation_id) id:vec3u){
            let x=textureLoad(a,id.xy,0);let y=textureLoad(b,id.xy,0);
            textureStore(dst,id.xy,vec4f(x.b,y.g,x.r+y.r,1.));
        }";
    let combine = g.dispatch_shader(
        "combine",
        mix,
        "combine",
        &[(0, 1, read(a)), (0, 4, read(b)), (0, 0, read(result))],
        grid,
    )?;
    let shader = "@vertex fn v(@builtin(vertex_index)i:u32)->@builtin(position)vec4f{return vec4f(array<vec2f,3>(vec2f(-1.,-1.),vec2f(3.,-1.),vec2f(-1.,3.))[i],0.,1.);} @fragment fn f()->@location(0)vec4f{return vec4f(1.);}";
    for i in 0..3 {
        let target = g.resource(
            format!("independent target {i}"),
            Kind::Image {
                size: [256, 128],
                mips: 1,
                layers: 1,
                format,
            },
            false,
        );
        let colors = [ColorOutput {
            plane: target.plane(0, 0),
            clear: Some(wgpu::Color::BLACK),
            blend: None,
            resolve: None,
        }];
        g.raster(
            format!("independent draw {i}"),
            Raster::fullscreen(shader, "v", "f", &colors),
        )?;
        g.export(target)?;
    }
    let download = g.read_image("check", result.plane(0, 0))?;
    let (exec, prep) =
        capture(|| r.prepare_graph(&g, GraphBudget::with_compute(4 * 128 * 128 * 4)));
    let mut exec = exec?;
    let native = r.compute.independent();
    if native {
        assert!(exec.independent(), "{:?}", prep.events);
        assert_eq!(
            exec.compute_candidates().collect::<Vec<_>>(),
            [first, second, combine]
        );
    }
    for i in 0..9u8 {
        let mode = [
            QueuePolicy::Serial,
            QueuePolicy::Overlap,
            QueuePolicy::GraphicsFirst,
        ][i as usize % 3];
        exec.update_upload(seed, [5 + i, 9 + i, 27 + i, 255].repeat(128 * 128))?;
        let (work, trace) = capture(|| exec.submit_managed(mode));
        work?;
        let values = exec.take_readback().ok_or("missing product")?.wait()?;
        assert!(
            values[&download]
                .chunks_exact(4)
                .all(|v| v == [27 + i, 9 + i, 10 + 2 * i, 255])
        );
        exec.poll();
        assert_eq!(
            exec.used_independent(),
            native && mode != QueuePolicy::Serial
        );
        if exec.used_independent() {
            let edges = trace
                .events
                .iter()
                .find(|e| e["type"] == "queue_plan")
                .and_then(|e| e["image_edges"].as_array())
                .ok_or("missing native barriers")?;
            assert!(edges.contains(&serde_json::json!([src.0, first, second, false, false])));
            assert!(edges.contains(&serde_json::json!([a.0, first, combine, true, true])));
            assert!(edges.contains(&serde_json::json!([b.0, second, combine, true, false])));

            trace.save_test("image-split")?;
        }
    }
    println!(
        "native image barriers {:?} native={native} repeated 6",
        r.device.adapter_info().backend
    );
    Ok(())
}

#[test]
#[ignore = "requires a GPU"]
fn rdg_sampled_compute_snapshots_follow_the_original_sampler_and_uniforms() -> Result<(), String> {
    let r = renderer()?;
    let mut g = FrameGraph::default();
    let [w, h] = [97u32, 61];
    let size = [w, h];
    let bytes = u64::from(w * h * 4);
    let image = Kind::Image {
        size,
        mips: 1,
        layers: 1,
        format: wgpu::TextureFormat::Rgba8Unorm,
    };
    let input = g.resource("source", image, true);
    let a = g.resource("sampled", image, false);
    let b = g.resource("result", image, false);
    let x = g.resource("graphics A", image, false);
    let y = g.resource("graphics B", image, false);
    let args = g.resource("sample constants", Kind::Buffer { bytes: 16 }, false);
    g.upload_buffer("configure", args, 0, words(&[1, 0, 0, 0]))?;
    let source = TRANSFORM.replace("p,0.", "p+vec2f(0.125,-0.125),0.");
    let sampler = wgpu::SamplerDescriptor {
        min_filter: wgpu::FilterMode::Linear,
        mag_filter: wgpu::FilterMode::Linear,
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::MirrorRepeat,
        ..Default::default()
    };
    let grid = Grid::Direct([w.div_ceil(8), h.div_ceil(8), 1]);
    let first = g.dispatch_shader(
        "filter",
        &source,
        "sample_image",
        &[
            (1, 5, ShaderInput::Sampler(sampler)),
            (0, 0, ShaderInput::Resource(args)),
            (1, 3, ShaderInput::Resource(input)),
            (0, 4, ShaderInput::Resource(a)),
        ],
        grid,
    )?;
    let second = g.dispatch_shader(
        "chain",
        COPY,
        "save",
        &[
            (0, 0, ShaderInput::Resource(a)),
            (0, 1, ShaderInput::Resource(b)),
        ],
        grid,
    )?;
    let simple = "@vertex fn v(@builtin(vertex_index)i:u32)->@builtin(position)vec4f{return vec4f(array<vec2f,3>(vec2f(-1.,-1.),vec2f(3.,-1.),vec2f(-1.,3.))[i],0.,1.);} @fragment fn f()->@location(0)vec4f{return vec4f(1.);}";
    for (id, name) in [(x, "independent A"), (y, "independent B")] {
        let colors = [ColorOutput {
            plane: id.plane(0, 0),
            clear: Some(wgpu::Color::BLACK),
            blend: None,
            resolve: None,
        }];
        g.raster(name, Raster::fullscreen(simple, "v", "f", &colors))?;
        g.export(id)?;
    }
    let read = g.read_image("sample result", b.plane(0, 0))?;
    let mut pixels = vec![0; bytes as usize];
    for (i, p) in pixels.chunks_exact_mut(4).enumerate() {
        p.copy_from_slice(&[(i % 249) as u8, (i % 17 * 15) as u8, 71, 255]);
    }
    let texture = |src: bool| {
        use wgpu::TextureUsages as U;
        let t = r.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("read-only source"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            format: wgpu::TextureFormat::Rgba8Unorm,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            usage: U::COPY_DST | U::TEXTURE_BINDING | if src { U::COPY_SRC } else { U::empty() },
            view_formats: &[],
        });
        r.queue.write_texture(
            t.as_image_copy(),
            &pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: None,
            },
            t.size(),
        );
        t
    };
    // The returned image reuses the input snapshot after its last read.
    let cap = 2 * bytes + 16;
    if r.compute.independent() {
        assert_eq!(
            g.kernels().map(|k| k.pass).collect::<Vec<_>>(),
            [first, second]
        );
        println!(
            "sample graph serial={} parallel={}",
            g.compile_packed(false, None)?.allocated_bytes,
            g.compile_packed(true, None)?.allocated_bytes
        );
    }
    let (exec, setup) = capture(|| r.prepare_graph(&g, GraphBudget::with_compute(cap)));
    let mut exec = exec?;
    let native = exec.independent();
    if r.compute.independent() {
        assert!(native, "expected a typed compute queue: {:?}", setup.events);
        assert_eq!(
            exec.compute_candidates().collect::<Vec<_>>(),
            [first, second]
        );
        assert_eq!(exec.private_bytes(), cap);
    }
    if native {
        let (repeat, report) = capture(|| r.prepare_graph(&g, GraphBudget::with_compute(cap)));
        assert!(repeat?.independent());
        assert_eq!(
            report
                .events
                .iter()
                .filter(|v| v["type"] == "shader_ir" && v["hit"] == true)
                .count(),
            2
        );
        assert!(
            report
                .events
                .iter()
                .any(|e| e["type"] == "native_sampler" && e["hit"] == true)
        );
    }
    let mut baseline: Option<Vec<u8>> = None;
    for (mode, can_copy) in [
        (QueuePolicy::Serial, true),
        (QueuePolicy::Overlap, true),
        (QueuePolicy::GraphicsFirst, true),
        (QueuePolicy::Overlap, false),
        (QueuePolicy::Overlap, true),
    ] {
        let t = texture(can_copy);
        exec.import_texture(input, &t)?;
        let (work, trace) = capture(|| exec.submit_managed(mode));
        work?;
        let values = exec
            .take_readback()
            .ok_or("sample readback missing")?
            .wait()?;
        let got = &values[&read];
        assert_eq!(got.len(), bytes as usize);
        assert_eq!(
            exec.used_independent(),
            native && can_copy && mode != QueuePolicy::Serial
        );
        // The shader writes gbra. Blue moves to channel 1 and alpha stays in 3.
        assert!(
            got.chunks_exact(4).all(|v| v[1] == 71 && v[3] == 255),
            "{mode:?}: {:?}",
            &got[..12]
        );
        if let Some(reference) = &baseline {
            assert_eq!(
                got.iter().zip(reference).position(|(a, b)| a != b),
                None,
                "different filtering for {mode:?}"
            );
        } else {
            assert!(got.chunks_exact(4).any(|p| p[0] != got[0]));
            baseline = Some(got.clone());
        }
        exec.poll();

        if exec.used_independent() {
            assert!(trace.events.iter().any(|v| {
                v["type"] == "queue_plan"
                    && v["native_images"] == 2
                    && v["private_views"].as_array().is_some_and(|views| {
                        views
                            .iter()
                            .any(|u| u["recycled"] == true && u["full_overwrite"] == true)
                    })
                    && v["logical_staging_bytes"] == 3 * bytes + 16
                    && v["private_image_reuses"]
                        .as_array()
                        .is_some_and(|a| a.len() == 1)
                    && v["internal_reads"] == 1
            }));
            trace.save_test("sampled-dispatch")?;
        }
    }
    assert!(
        !r.prepare_graph(&g, GraphBudget::with_compute(bytes))?
            .independent()
    );
    let serial_bytes = g.compile_packed(false, None)?.allocated_bytes;
    let limited = r.prepare_graph(
        &g,
        GraphBudget {
            transient: Some(serial_bytes),
            compute: cap,
            ..Default::default()
        },
    )?;
    assert!(limited.arena().plan().allocated_bytes <= serial_bytes);
    println!(
        "sampled queue {:?} independent={native} bytes={cap}",
        r.device.adapter_info().backend
    );
    Ok(())
}

#[test]
#[ignore = "requires native queue timestamps"]
fn rdg_one_shot_submissions_keep_learning_without_reusing_transient_handles() -> Result<(), String>
{
    let r = renderer()?;
    let mut g = FrameGraph::default();
    let values = g.resource("one shot data", Kind::Buffer { bytes: 65536 }, false);
    let color = g.resource(
        "one shot colors",
        Kind::Image {
            size: [256, 256],
            format: wgpu::TextureFormat::Rgba8Unorm,
            mips: 1,
            layers: 1,
        },
        false,
    );
    let shader = "@group(0) @binding(0) var<storage,read_write> v:array<u32>;
        @compute @workgroup_size(64) fn main(@builtin(global_invocation_id)i:vec3u){
            var n=i.x+3u;
            for(var j=0;j<128;j++){n=n*1664525u+1013904223u;n=n^(n>>8u);}
            v[i.x]=n;
        }";
    g.storage_kernel("compute batch", shader, &[values], [256, 1, 1])?;
    let fragment = "@vertex fn v(@builtin(vertex_index)i:u32)->@builtin(position)vec4f{
        return vec4f(array<vec2f,3>(vec2f(-1.,-1.),vec2f(3.,-1.),vec2f(-1.,3.))[i],0.,1.);}
        @fragment fn f(@builtin(position)p:vec4f)->@location(0)vec4f{
            var c=p.xyz;for(var i=0;i<48;i++){c=fract(c.yzx*1.21+0.075);}return vec4f(c,1.);
        }";
    let colors = [ColorOutput {
        plane: color.plane(0, 0),
        clear: Some(wgpu::Color::BLACK),
        blend: None,
        resolve: None,
    }];
    g.raster(
        "primary work",
        Raster::fullscreen(fragment, "v", "f", &colors),
    )?;
    g.export(color)?;
    let read = g.read_buffer("return", values, 0..16)?;
    let mut accepted = 0;
    let mut async_draws = 0;
    let mut settled = false;
    let mut previous = None;
    let mut hits = 0;
    let mut skipped = 0;
    let mut serial_held = 0;
    let mut restored = false;
    for frame in 0..64 {
        let (issued, report) =
            capture(|| r.submit_graph(&g, &[], GraphBudget::default(), QueuePolicy::Auto));
        let submission = issued?;
        let measured = submission.timing.as_ref().map(|t| t.id());
        if submission.feedback.settled && submission.feedback.program == "Serial" {
            serial_held += 1;
        }
        restored |= submission.feedback.restored;
        if report
            .events
            .iter()
            .any(|e| e["type"] == "queue_plan" && e["skipped_setup"] == true)
        {
            skipped += 1;
            assert_eq!(submission.private_bytes, 0);
            assert!(!submission.independent);
            assert!(submission.feedback.settled);
            assert_eq!(submission.feedback.program, "Serial");
            assert!(!report.events.iter().any(|e| e["type"] == "native_pipeline"));
        }
        hits += report
            .events
            .iter()
            .filter(|e| e["type"] == "native_pipeline" && e["hit"] == true)
            .count();
        let next = submission
            .outputs
            .texture(color)
            .ok_or("unpublished image")?
            .clone();
        assert_ne!(previous.as_ref(), Some(&next));
        previous = Some(next);
        let output = submission.readback.ok_or("no result")?.wait()?;
        let frame_json = report.json();
        for event in frame_json["events"].as_array().unwrap() {
            if matches!(
                event["type"].as_str(),
                Some("queues" | "rejected_clock" | "queue_plan")
            ) {
                assert_eq!(event["timing_id"], serde_json::json!(measured));
            }
        }
        for (i, word) in output[&read].chunks_exact(4).enumerate() {
            let mut n = i as u32 + 3;
            for _ in 0..128 {
                n = n.wrapping_mul(1664525).wrapping_add(1013904223);
                n ^= n >> 8;
            }
            assert_eq!(word, n.to_ne_bytes());
        }
        if frame == 0
            && submission.feedback.settled
            && submission.feedback.accepted == 0
            && !submission.feedback.restored
        {
            return Ok(());
        }
        accepted = accepted.max(submission.feedback.accepted);
        async_draws += usize::from(submission.independent);
        settled |= submission.feedback.settled;
        if settled && frame > 48 {
            break;
        }
    }
    println!(
        "one-shot {:?} samples={accepted} native={async_draws} cache={hits} skipped={skipped} settled={settled}",
        r.device.adapter_info().backend
    );
    if serial_held >= 6 {
        assert!(skipped > 0);
    }
    if !restored {
        assert!(hits > 5 && accepted >= 4);
    }
    assert!(settled);
    Ok(())
}

#[test]
#[ignore = "requires a GPU"]
fn rdg_one_submission_combines_aliases_merged_draws_and_two_forks() -> Result<(), String> {
    let r = renderer()?;
    let d = &r.device;
    let mut g = FrameGraph::default();
    let mut buffer = |name| g.resource(name, Kind::Buffer { bytes: 1024 }, false);
    let a = buffer("initial records");
    let bridge = buffer("primary handoff");
    let result = buffer("transformed records");
    let mut image = |name, format| {
        g.resource(
            name,
            Kind::Image {
                size: [256, 256],
                format,
                mips: 1,
                layers: 1,
            },
            false,
        )
    };
    let left = image("LDR", wgpu::TextureFormat::Rgba8Unorm);
    let right = image("HDR", wgpu::TextureFormat::Rgba16Float);
    let first = "@group(0) @binding(0) var<storage,read_write> data:array<u32>; @compute @workgroup_size(64) fn main(@builtin(global_invocation_id)n:vec3u){data[n.x]=n.x+13u;}";
    let second = "@group(0) @binding(0) var<storage,read_write> data:array<u32>; @group(0) @binding(1) var<storage,read> arg:array<u32>; @compute @workgroup_size(64) fn main(@builtin(global_invocation_id)n:vec3u){data[n.x]=arg[n.x]*7u;}";
    let shader = "@vertex fn v(@builtin(vertex_index)i:u32)->@builtin(position) vec4f{return vec4f(array<vec2f,3>(vec2f(-1.,-1.),vec2f(3.,-1.),vec2f(-1.,3.))[i],0.,1.);} @fragment fn f()->@location(0)vec4f{return vec4f(1.,0.,0.,1.);}";
    let raster = |g: &mut FrameGraph, name, id: Resource, load: bool| {
        let colors = [ColorOutput {
            plane: id.plane(0, 0),
            clear: (!load).then_some(wgpu::Color::BLUE),
            blend: None,
            resolve: None,
        }];
        g.raster(name, Raster::fullscreen(shader, "v", "f", &colors))
    };
    g.storage_kernel("generate", first, &[a], [4, 1, 1])?;
    raster(&mut g, "clear", left, false)?;
    raster(&mut g, "load", left, true)?;
    let l = g.read_image("read old owner", left.plane(0, 0))?;
    let copy = g.copy_buffer("consume and seed", a, 0..1024, bridge, 0)?;
    g.depends_on(copy, l)?;
    g.storage_kernel("transform", second, &[result, bridge], [4, 1, 1])?;
    let draw = raster(&mut g, "second owner", right, false)?;
    g.depends_on(draw, copy)?;
    let h = g.read_image("read new owner", right.plane(0, 0))?;
    let last = g.read_buffer("read results", result, 0..1024)?;
    g.depends_on(last, h)?;
    let optimize = crate::RenderOptimizer::configured() != crate::RenderOptimizer::Native;
    for policy in [
        QueuePolicy::Overlap,
        QueuePolicy::GraphicsFirst,
        QueuePolicy::Serial,
    ] {
        let (frame, report) = capture(|| {
            r.submit_graph(
                &g,
                &[],
                GraphBudget {
                    compute: 2048,
                    ..Default::default()
                },
                policy,
            )
        });
        let frame = frame?;
        if policy != QueuePolicy::Serial && r.compute.independent() {
            assert!(frame.independent);
            if std::env::var("XRACK_RDG_PARALLEL").as_deref() == Ok("1")
                && workers::pool().is_some()
            {
                assert_eq!(frame.recording_ranges, 2);
            }
            assert_eq!(frame.private_bytes, 2048);
            assert!(
                report
                    .events
                    .iter()
                    .any(|e| e["type"] == "queue_plan" && e["compute_submissions"] == 2)
            );
        }
        if optimize
            && cfg!(target_arch = "x86_64")
            && matches!(
                d.adapter_info().backend,
                wgpu::Backend::Vulkan | wgpu::Backend::Dx12
            )
        {
            assert!(
                frame.heap.heap_bytes > 0 && frame.heap.heap_bytes < frame.heap.unaliased_bytes,
                "{:?}",
                frame.heap
            );
            assert!(frame.heap.switches.iter().any(HeapSwitch::split));
            assert_eq!(frame.shader_batches.raster, 2);
        }
        let b = frame.readback.ok_or("no graph downloads")?.wait()?;
        if policy == QueuePolicy::Overlap {
            report.save_test("mixed-submission")?;
        }
        if let Some(ticket) = &frame.timing {
            let sample = ticket.poll();
            let report = report.json();
            let events = report["events"].as_array().unwrap();
            let plan = events
                .iter()
                .find(|e| e["type"] == "queue_plan")
                .ok_or("missing plan")?;
            assert_eq!(plan["timing_id"], ticket.id());
            if let Ok(Some(result)) = sample {
                let entry = events
                    .iter()
                    .find(|e| e["type"] == "queues")
                    .ok_or("missing original queue timing")?;
                assert_eq!(entry["timing_id"], ticket.id());
                assert_eq!(entry["gpu_ns"], result.summary.gpu_ns);
                assert!(result.command_error.is_none(), "{:?}", result.command_error);
                assert_eq!(
                    result.commands.iter().filter(|c| c.independent).count(),
                    if frame.independent { 2 } else { 0 }
                );
                assert_eq!(
                    result
                        .commands
                        .iter()
                        .map(|c| c.passes.len())
                        .sum::<usize>(),
                    9
                );
                assert_eq!(
                    report["graphs"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter(|g| g["plan"]["timing_id"] == ticket.id())
                        .count(),
                    1
                );
            }
        }
        assert_eq!(b[&l].len(), 256 * 256 * 4);
        assert!(b[&l].chunks_exact(4).all(|v| v == [255, 0, 0, 255]));
        assert_eq!(b[&h].len(), 256 * 256 * 8);
        assert!(
            b[&h]
                .chunks_exact(8)
                .all(|v| v == [0, 60, 0, 0, 0, 0, 0, 60])
        );
        for (i, word) in b[&last].chunks_exact(4).enumerate() {
            assert_eq!(word, ((i as u32 + 13) * 7).to_ne_bytes());
        }
        println!(
            "joint submission {:?} {policy:?} async={} heap={}/{} split={} groups={:?} ranges={}",
            d.adapter_info().backend,
            frame.independent,
            frame.heap.heap_bytes,
            frame.heap.unaliased_bytes,
            frame.heap.switches.iter().filter(|s| s.split()).count(),
            frame.shader_batches,
            frame.recording_ranges
        );
    }
    if optimize
        && cfg!(target_arch = "x86_64")
        && matches!(
            d.adapter_info().backend,
            wgpu::Backend::Vulkan | wgpu::Backend::Dx12
        )
    {
        // Reuse the compiled bindings without reusing an activated native
        // wrapper. Several submissions may be outstanding simultaneously.
        let mut exec = r.prepare_graph(&g, GraphBudget::with_compute(2048))?;
        assert!(!exec.heap_report().switches.is_empty());
        let bytes = exec.heap_report().heap_bytes;
        let mut external = d.create_command_encoder(&Default::default());
        assert!(
            exec.arena()
                .encode(&mut external, |_, _, _| Ok(()))
                .is_err()
        );
        let lane = &r.compute;
        lane.set_heap_cache_limit(bytes * 4);
        let before = lane.heap_cache_stats();
        let mut frames = Vec::new();
        for policy in [
            QueuePolicy::Serial,
            QueuePolicy::Overlap,
            QueuePolicy::GraphicsFirst,
        ] {
            exec.submit_managed(policy)?;
            frames.push(exec.take_readback().ok_or("missing pending frame")?);
        }
        for frame in frames {
            let b = frame.wait()?;
            assert!(b[&l].chunks_exact(4).all(|v| v == [255, 0, 0, 255]));
            assert!(
                b[&h]
                    .chunks_exact(8)
                    .all(|v| v == [0, 60, 0, 0, 0, 0, 0, 60])
            );
            for (i, word) in b[&last].chunks_exact(4).enumerate() {
                assert_eq!(word, ((i as u32 + 13) * 7).to_ne_bytes());
            }
        }
        d.poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| e.to_string())?;
        let retired = lane.heap_cache_stats();
        assert_eq!(retired.in_flight, 0);
        assert!(retired.idle >= bytes);
        exec.submit_managed(QueuePolicy::Overlap)?;
        assert_eq!(exec.heap_report().recycled_bytes, bytes);
        let again = exec
            .take_readback()
            .ok_or("missing recycled frame")?
            .wait()?;
        assert!(again[&l].chunks_exact(4).all(|v| v == [255, 0, 0, 255]));
        let after = lane.heap_cache_stats();
        assert!(after.hits > before.hits);
        println!("retained heap bytes={bytes} before={before:?} after={after:?}");
        lane.set_heap_cache_limit(0);
        assert_eq!(lane.heap_cache_stats().idle, 0);
        exec.submit_managed(QueuePolicy::Serial)?;
        assert_eq!(exec.heap_report().recycled_bytes, 0);
        exec.take_readback()
            .ok_or("missing uncached frame")?
            .wait()?;
        lane.set_heap_cache_limit(before.capacity);
    }
    Ok(())
}

// Both array fixtures use a reflected dispatch on every backend. Only
// builds with a private shader translator can offer it to the queue planner.
// Even there, the selected device may still execute it on the primary queue.
fn assert_array_dispatch(graph: &FrameGraph, pass: usize, entry: &str, grid: [u32; 3]) {
    let task = &graph.tasks[pass];
    let Some(Program::Shader(shader)) = &task.program else {
        panic!("missing managed shader for pass {pass}");
    };
    let KindOfProgram::Dispatch {
        entry: name,
        count: DispatchCount::Direct(groups),
    } = &shader.op
    else {
        panic!("expected a direct dispatch for pass {pass}");
    };
    assert_eq!((name.as_ref(), *groups), (entry, grid));
    let mut candidates = graph.kernels().map(|p| (p.pass, p.grid));
    if cfg!(all(
        target_arch = "x86_64",
        any(target_os = "windows", target_os = "linux")
    )) {
        assert_eq!(candidates.next(), Some((pass, Grid::Direct(grid))));
    }
    assert_eq!(candidates.next(), None);
}

#[test]
#[ignore = "requires a GPU"]
fn rdg_native_disjoint_bindings_and_mip_arrays() -> Result<(), String> {
    let r = renderer()?;
    let mut g = FrameGraph::default();
    let b = g.resource("two read ranges", Kind::Buffer { bytes: 512 }, false);
    let array = Kind::Image {
        size: [16, 8],
        mips: 2,
        layers: 2,
        format: wgpu::TextureFormat::Rgba8Unorm,
    };
    let source = g.resource("two planes", array, false);
    let sampled = g.resource("mips in two layers", array, false);
    let output = g.resource(
        "array result",
        Kind::Image {
            size: [8, 4],
            mips: 1,
            layers: 2,
            format: wgpu::TextureFormat::Rgba8Unorm,
        },
        false,
    );
    let mut words = vec![0u8; 512];
    words[..4].copy_from_slice(&11u32.to_ne_bytes());
    words[256..260].copy_from_slice(&47u32.to_ne_bytes());
    g.upload_buffer("constants", b, 0, words)?;
    for layer in 0..2 {
        for mip in 0..2 {
            let n = (16 >> mip) * (8 >> mip);
            let v = 13 + (layer * 23 + mip * 7) as u8;
            g.upload_image(
                "array plane",
                sampled.plane(mip, layer),
                [v, 0, 0, 255].repeat(n),
            )?;
        }
        g.upload_image(
            "separate plane",
            source.plane(1, layer),
            [20 + layer as u8 * 16, 0, 0, 255].repeat(32),
        )?;
    }
    let kernel = r#"
        @group(0) @binding(0) var<storage,read> a:array<u32>;
        @group(0) @binding(1) var<storage,read> b:array<u32>;
        @group(0) @binding(2) var c:texture_2d<f32>;
        @group(0) @binding(3) var d:texture_2d<f32>;
        @group(0) @binding(4) var src:texture_2d_array<f32>;
        @group(0) @binding(5) var out:texture_storage_2d_array<rgba8unorm,write>;
        @compute @workgroup_size(8,4)
        fn run(@builtin(global_invocation_id) id:vec3u) {
            let p=vec2i(id.xy);
            let i=i32(id.z);
            let m=textureLoad(src,p,i,1).r;
            let n=textureLoad(src,p,i,0).r;
            let v=vec4f(f32(a[0])/255.,f32(b[0])/255.,textureLoad(c,p,0).r+textureLoad(d,p,0).r,m+n);
            textureStore(out,p,i,v);
        }"#;
    let job = g.dispatch_shader(
        "array transform",
        kernel,
        "run",
        &[
            (0, 0, ShaderInput::Range(b, 0..16)),
            (0, 1, ShaderInput::Range(b, 256..272)),
            (0, 2, ShaderInput::Plane(source.plane(1, 0))),
            (0, 3, ShaderInput::Plane(source.plane(1, 1))),
            (0, 4, ShaderInput::Resource(sampled)),
            (0, 5, ShaderInput::Resource(output)),
        ],
        Grid::Direct([1, 1, 2]),
    )?;
    independent_color(&mut g)?;
    let reads = [
        g.read_image("layer zero", output.plane(0, 0))?,
        g.read_image("layer one", output.plane(0, 1))?,
    ];
    let bytes = 32 + 2 * 128 + 2 * (128 + 32) * 4 + 2 * 128;
    assert_array_dispatch(&g, job, "run", [1, 1, 2]);
    let mut exec = r.prepare_graph(&g, GraphBudget::with_compute(bytes))?;
    let native = r.compute.independent();
    if native {
        assert!(exec.independent());
        assert_eq!(exec.private_bytes(), bytes);
        assert!(
            !r.prepare_graph(&g, GraphBudget::with_compute(bytes - 1))?
                .independent()
        );
    }
    for policy in [
        QueuePolicy::Serial,
        QueuePolicy::Overlap,
        QueuePolicy::GraphicsFirst,
    ] {
        exec.submit_managed(policy)?;
        let data = exec
            .take_readback()
            .ok_or("missing array outputs")?
            .wait()?;
        assert_eq!(
            exec.used_independent(),
            native && policy != QueuePolicy::Serial
        );
        for (i, id) in reads.into_iter().enumerate() {
            assert_eq!(
                data[&id],
                [11, 47, 56, 33 + i as u8 * 46].repeat(32),
                "{policy:?} layer {i}"
            );
        }
    }
    Ok(())
}

pub(super) fn independent_color(g: &mut FrameGraph) -> Result<(), String> {
    let target = g.resource("cover", image(), false);
    let colors = [ColorOutput {
        plane: target.plane(0, 0),
        clear: Some(wgpu::Color::BLACK),
        blend: None,
        resolve: None,
    }];
    let shader = "@vertex fn v(@builtin(vertex_index)i:u32)->@builtin(position)vec4f{
        return vec4f(array<vec2f,3>(vec2f(-1.,-1.),vec2f(3.,-1.),vec2f(-1.,3.))[i],0.,1.);
    } @fragment fn f()->@location(0) vec4f{return vec4f(0.);}";
    g.raster("independent", Raster::fullscreen(shader, "v", "f", &colors))?;
    g.export(target)
}

#[test]
#[ignore = "requires a GPU"]
fn rdg_native_depth_array_shadow_compare() -> Result<(), String> {
    let r = renderer()?;
    for format in [
        wgpu::TextureFormat::Depth32Float,
        wgpu::TextureFormat::Depth16Unorm,
    ] {
        let t = r.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("depth history"),
            size: wgpu::Extent3d {
                width: 8,
                height: 8,
                depth_or_array_layers: 2,
            },
            format,
            dimension: wgpu::TextureDimension::D2,
            sample_count: 1,
            mip_level_count: 1,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let mut init = r.device.create_command_encoder(&Default::default());
        for layer in 0..2 {
            let view = t.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_array_layer: layer,
                array_layer_count: Some(1),
                ..Default::default()
            });
            let _clear = init.begin_render_pass(&wgpu::RenderPassDescriptor {
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.25 + layer as f32 * 0.5),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
        }
        r.queue.submit([init.finish()]);
        let mut g = FrameGraph::default();
        let depth = g.resource(
            "shadow array",
            Kind::Image {
                size: [8, 8],
                mips: 1,
                layers: 2,
                format,
            },
            true,
        );
        let result = g.resource("visibility", Kind::Buffer { bytes: 8 }, false);
        let shader = r#"
        @group(0) @binding(0) var tex:texture_depth_2d_array;
        @group(0) @binding(1) var pcf:sampler_comparison;
        @group(0) @binding(2) var<storage,read_write> result:array<u32>;
        @compute @workgroup_size(2) fn shadow(@builtin(local_invocation_index)id:u32){
            let f=textureSampleCompareLevel(tex,pcf,vec2f(0.5),i32(id),0.5);
            result[id]=u32(f);
        }"#;
        let id = g.dispatch_shader(
            "shadow",
            shader,
            "shadow",
            &[
                (0, 0, ShaderInput::Resource(depth)),
                (
                    0,
                    1,
                    ShaderInput::Sampler(wgpu::SamplerDescriptor {
                        compare: Some(wgpu::CompareFunction::Less),
                        ..Default::default()
                    }),
                ),
                (0, 2, ShaderInput::Resource(result)),
            ],
            Grid::Direct([1; 3]),
        )?;
        independent_color(&mut g)?;
        let read = g.read_buffer("visibility", result, 0..8)?;
        assert_array_dispatch(&g, id, "shadow", [1; 3]);
        let (exec, report) = capture(|| r.prepare_graph(&g, GraphBudget::default()));
        let mut exec = exec?;
        let native = r.compute.independent();
        assert_eq!(exec.independent(), native, "{format:?} {:?}", report.events);
        exec.import_texture(depth, &t)?;
        for policy in [
            QueuePolicy::Serial,
            QueuePolicy::Overlap,
            QueuePolicy::GraphicsFirst,
        ] {
            exec.submit_managed(policy)?;
            let data = exec
                .take_readback()
                .ok_or("missing shadow output")?
                .wait()?;
            assert_eq!(data[&read], words(&[0, 1]), "{format:?} {policy:?}");
            assert_eq!(
                exec.used_independent(),
                native && policy != QueuePolicy::Serial
            );
        }
    }
    Ok(())
}
