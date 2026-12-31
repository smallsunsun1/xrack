//! The same graph is submitted through both queues and directly through
//! the primary. Check actual bytes as well as the selected execution path.
use super::super::tests::renderer;
use super::tests::{independent_color, words};
use super::*;

const POLICIES: [QueuePolicy; 3] = [
    QueuePolicy::Serial,
    QueuePolicy::Overlap,
    QueuePolicy::GraphicsFirst,
];

#[test]
#[ignore = "requires a GPU"]
fn rdg_native_record_updates_preserve_storage_and_whole_value_reads() -> Result<(), String> {
    let r = renderer()?;
    let mut g = FrameGraph::default();
    let input = g.resource("source records", Kind::Buffer { bytes: 64 }, false);
    let output = g.resource("updated records", Kind::Buffer { bytes: 64 }, false);
    let data = (1..=16).collect::<Vec<u32>>();
    g.upload_buffer("records", input, 0, words(&data))?;
    let source = r#"
        struct Pair { x: u32, y: u32 }
        struct Item { pair: Pair, z: u32, w: u32 }
        @group(0) @binding(0) var<storage, read> src: array<Item>;
        @group(0) @binding(1) var<storage, read_write> dst: array<Item>;
        const START = Pair(2u, 3u);
        fn update(input: Item, steps: u32) -> Item {
            var result = input;
            var delta = START;
            for (var i = 0u; i < steps; i++) {
                let old = result.pair;
                result.pair = Pair(old.y + delta.x, old.x + delta.y);
                if old.x % 2u == 0u { result.z += old.y; }
                delta.x += 1u;
            }
            return result;
        }
        @compute @workgroup_size(1)
        fn apply(@builtin(global_invocation_id) id: vec3u) {
            var v = src[id.x];
            if id.x != 0u { v = update(v, id.x); }
            dst[id.x] = v;
        }"#;
    g.dispatch_shader(
        "update records",
        source,
        "apply",
        &[
            (0, 0, ShaderInput::Resource(input)),
            (0, 1, ShaderInput::Resource(output)),
        ],
        Grid::Direct([4, 1, 1]),
    )?;
    independent_color(&mut g)?;
    let result = g.read_buffer("updated", output, 0..64)?;
    let original = g.read_buffer("original", input, 0..64)?;
    let mut expected = data.clone();
    for (steps, record) in expected.chunks_exact_mut(4).enumerate() {
        for i in 0..steps {
            let (x, y) = (record[0], record[1]);
            record[0] = y + 2 + i as u32;
            record[1] = x + 3;
            if x % 2 == 0 {
                record[2] += y;
            }
        }
    }
    let mut exec = r.prepare_graph(&g, GraphBudget::default())?;
    for policy in POLICIES {
        exec.submit_managed(policy)?;
        let bytes = exec.take_readback().ok_or("missing records")?.wait()?;
        assert_eq!(bytes[&original], words(&data));
        assert_eq!(bytes[&result], words(&expected), "{policy:?}");
        exec.poll();
    }
    Ok(())
}

#[test]
#[ignore = "requires a GPU"]
fn rdg_native_indirect_and_storage_views_keep_their_own_lengths() -> Result<(), String> {
    let r = renderer()?;
    for arguments_first in [false, true] {
        let mut g = FrameGraph::default();
        let args = g.resource("grid and metadata", Kind::Buffer { bytes: 64 }, false);
        let scratch = g.resource("first result", Kind::Buffer { bytes: 4 }, false);
        let output = g.resource("second result", Kind::Buffer { bytes: 4 }, false);
        let mut data = vec![1, 1, 1, 37];
        data.resize(16, 0);
        let upload = g.upload_buffer("dispatch", args, 0, words(&data))?;
        let mut tasks = Vec::new();
        for (i, to) in [scratch, output].into_iter().enumerate() {
            let indirect = (i == 0) == arguments_first;
            let mut bindings = vec![(0, 0, ShaderInput::Resource(to))];
            let mut source =
                String::from("@group(0) @binding(0) var<storage,read_write> result:array<u32>;");
            let mut value = "0u".to_owned();
            if i == 1 {
                source.push_str("@group(0) @binding(1) var<storage,read> first:array<u32>;");
                bindings.push((0, 1, ShaderInput::Resource(scratch)));
                value = "first[0]".to_owned();
            }
            let grid = if indirect {
                value.push_str("+7u");
                Grid::Indirect {
                    buffer: args,
                    offset: 0,
                }
            } else {
                bindings.push((0, 2, ShaderInput::Resource(args)));
                source.push_str("@group(0) @binding(2) var<storage,read> metadata:array<u32>;");
                value.push_str("+metadata[0]+metadata[3]+arrayLength(&metadata)");
                Grid::Direct([1; 3])
            };
            source.push_str(&format!(
                "@compute @workgroup_size(1) fn run(){{ result[0]={value}; }}"
            ));
            tasks.push(g.dispatch_shader("use dispatch data", &source, "run", &bindings, grid)?);
        }
        independent_color(&mut g)?;
        independent_color(&mut g)?;
        let result = g.read_buffer("sum", output, 0..4)?;
        let original = g.read_buffer("unchanged grid", args, 0..64)?;
        let mut exec = r.prepare_graph(&g, GraphBudget::with_compute(84))?;
        let native = r.compute.independent();
        if native {
            assert_eq!(exec.compute_candidates().collect::<Vec<_>>(), tasks);
            assert_eq!(exec.private_bytes(), 84);
        }
        let limit = r.device.limits().max_compute_workgroups_per_dimension;
        for (mode, count) in [
            (QueuePolicy::Serial, 1),
            (QueuePolicy::Serial, 0),
            (QueuePolicy::Serial, 1),
            (QueuePolicy::Serial, limit + 1),
            (QueuePolicy::Overlap, 1),
            (QueuePolicy::GraphicsFirst, 0),
            (QueuePolicy::Overlap, limit + 1),
            (QueuePolicy::GraphicsFirst, 1),
        ] {
            data[0] = count;
            exec.update_upload(upload, words(&data))?;
            exec.submit_managed(mode)?;
            let values = exec
                .take_readback()
                .ok_or("missing indirect view results")?
                .wait()?;
            assert_eq!(
                exec.used_independent(),
                native && mode != QueuePolicy::Serial
            );
            let expected = if count == 1 {
                61
            } else if arguments_first {
                // The guard may zero its private grid. The other view must
                // still see the caller's original first word and full range.
                53 + count
            } else {
                0
            };
            assert_eq!(values[&result], words(&[expected]));
            assert_eq!(values[&original], words(&data));
            exec.poll();
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires a GPU"]
fn rdg_native_cube_descriptors_share_read_views_and_sampler_state() -> Result<(), String> {
    let r = renderer()?;
    let mut g = FrameGraph::default();
    let cubes = g.resource(
        "sky",
        Kind::Image {
            size: [8, 8],
            layers: 18,
            mips: 1,
            format: wgpu::TextureFormat::Rgba8Unorm,
        },
        false,
    );
    for layer in 0..18 {
        g.upload_image(
            "face",
            cubes.plane(0, layer),
            [31 + layer as u8 / 6 * 29, 0, 0, 255].repeat(64),
        )?;
    }
    let out = g.resource("filtered sky", Kind::Buffer { bytes: 16 }, false);
    let edge = r
        .device
        .features()
        .contains(wgpu::Features::ADDRESS_MODE_CLAMP_TO_BORDER);
    let sampler = wgpu::SamplerDescriptor {
        address_mode_u: if edge {
            wgpu::AddressMode::ClampToBorder
        } else {
            wgpu::AddressMode::ClampToEdge
        },
        border_color: edge.then_some(wgpu::SamplerBorderColor::OpaqueWhite),
        min_filter: wgpu::FilterMode::Linear,
        mag_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        anisotropy_clamp: 4,
        ..Default::default()
    };
    let source = r#"
    @group(0) @binding(0) var sky:texture_cube<f32>;
    @group(0) @binding(1) var first:texture_cube_array<f32>;
    @group(0) @binding(2) var other:texture_cube_array<f32>;
    @group(0) @binding(3) var s:sampler;
    @group(0) @binding(4) var<storage,read_write> dst:array<u32>;
    @compute @workgroup_size(1) fn solve(){
        dst[0]=u32(round(textureSampleLevel(sky,s,vec3f(1.,0.,0.),0.).r*255.));
        dst[1]=u32(round(textureSampleLevel(first,s,vec3f(0.,1.,0.),0,0.).r*255.));
        dst[2]=u32(round(textureSampleLevel(other,s,vec3f(0.,0.,1.),1,0.).r*255.));
        dst[3]=textureNumLayers(first);
    }"#;
    let job = g.dispatch_shader(
        "sample sky",
        source,
        "solve",
        &[
            (0, 0, ShaderInput::Range(cubes, 0..6)),
            (0, 1, ShaderInput::Range(cubes, 6..18)),
            (0, 2, ShaderInput::Range(cubes, 6..18)),
            (0, 3, ShaderInput::Sampler(sampler)),
            (0, 4, ShaderInput::Resource(out)),
        ],
        Grid::Direct([1; 3]),
    )?;
    independent_color(&mut g)?;
    let read = g.read_buffer("sky data", out, 0..16)?;
    assert_eq!(g.kernels().next().map(|p| p.pass), Some(job));
    let n = r.compute.independent();
    let bytes = 18 * 8 * 8 * 4 + 16;
    let (exec, trace) = capture(|| r.prepare_graph(&g, GraphBudget::with_compute(bytes)));
    let mut exec = exec?;
    assert_eq!(exec.independent(), n, "{:?}", trace.events);
    if n {
        assert_eq!(exec.private_bytes(), bytes);
    }
    for policy in POLICIES {
        exec.submit_managed(policy)?;
        let data = exec.take_readback().ok_or("missing sky")?.wait()?;
        assert_eq!(data[&read], words(&[31, 60, 89, 2]), "{policy:?}");
        assert_eq!(exec.used_independent(), n && policy != QueuePolicy::Serial);
    }
    Ok(())
}

#[test]
#[ignore = "requires a GPU"]
fn rdg_native_external_texture_joins_at_submission_end() -> Result<(), String> {
    use wgpu::TextureUsages as T;
    let r = renderer()?;
    let mut graph = FrameGraph::default();
    let history = graph.resource(
        "external output",
        Kind::Image {
            size: [8, 8],
            mips: 1,
            layers: 1,
            format: wgpu::TextureFormat::Rgba8Unorm,
        },
        true,
    );
    let shader="@group(0) @binding(0) var image:texture_storage_2d<rgba8unorm,write>;
        @compute @workgroup_size(1) fn touch(){ textureStore(image,vec2i(2,3),vec4f(1.,0.,0.,1.)); }";
    let task = graph.dispatch_shader(
        "external update",
        shader,
        "touch",
        &[(0, 0, ShaderInput::Resource(history))],
        Grid::Direct([1; 3]),
    )?;
    independent_color(&mut graph)?;
    let texture = r.device.create_texture(&wgpu::TextureDescriptor {
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        label: None,
        size: wgpu::Extent3d {
            width: 8,
            height: 8,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        usage: T::COPY_SRC | T::COPY_DST | T::STORAGE_BINDING,
        view_formats: &[],
    });
    let (exec, trace) = capture(|| r.prepare_graph(&graph, GraphBudget::default()));
    let mut exec = exec?;
    let native = r.compute.independent();
    assert_eq!(exec.independent(), native, "{:?}", trace.events);
    if native {
        assert_eq!(exec.terminal_producers().collect::<Vec<_>>(), [task]);
        assert_eq!(exec.join_points().count(), 0);
    }
    exec.import_texture(history, &texture)?;
    for (i, policy) in POLICIES.into_iter().enumerate() {
        let mut data = [i as u8 + 36, 48, 67, 255].repeat(64);
        r.queue.write_texture(
            texture.as_image_copy(),
            &data,
            wgpu::TexelCopyBufferLayout {
                bytes_per_row: Some(32),
                rows_per_image: None,
                offset: 0,
            },
            texture.size(),
        );
        let (submitted, trace) = capture(|| exec.submit_managed(policy));
        submitted?;
        assert_eq!(
            exec.used_independent(),
            native && policy != QueuePolicy::Serial
        );
        let bytes = crate::PixelReadback::begin(&r.device, &r.queue, &texture)
            .wait(&r.device)
            .map_err(|e| e.to_string())?;
        data[104..108].copy_from_slice(&[255, 0, 0, 255]);
        assert_eq!(bytes, data, "{policy:?}");
        if policy == QueuePolicy::Overlap {
            trace.save_test("external-output")?;
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires a GPU"]
fn rdg_native_image_slot_switch_initializes_after_final_old_read() -> Result<(), String> {
    use wgpu::TextureUsages as T;
    let r = renderer()?;
    for format in [
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureFormat::R32Uint,
    ] {
        let mut g = FrameGraph::default();
        let kind = Kind::Image {
            size: [16, 16],
            mips: 1,
            layers: 1,
            format,
        };
        let input = g.resource("old sampled owner", kind, true);
        let link = g.resource("measurement", Kind::Buffer { bytes: 4 }, false);
        let output = g.resource("new sparse owner", kind, false);
        let texture = r.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            dimension: wgpu::TextureDimension::D2,
            format,
            size: wgpu::Extent3d {
                width: 16,
                height: 16,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            usage: T::COPY_SRC | T::COPY_DST | T::TEXTURE_BINDING,
            view_formats: &[],
        });
        let (ty, src, dst, store) = if format == wgpu::TextureFormat::R32Uint {
            ("u32", "texel.r", "r32uint", "vec4u(link[0])")
        } else {
            (
                "f32",
                "u32(round(texel.r*255.))",
                "rgba8unorm",
                "vec4f(f32(link[0])/255.,0.,0.,0.)",
            )
        };
        g.upload_image("old pattern", input.plane(0, 0), [151, 0, 0, 0].repeat(256))?;
        let read=format!("@group(0) @binding(0) var image:texture_2d<{ty}>;
        @group(0) @binding(1) var<storage,read_write> link:array<u32>;
        @compute @workgroup_size(1) fn read_old(){{let texel=textureLoad(image,vec2i(13,7),0); link[0]={src};}}");
        let write = format!(
            "@group(0) @binding(0) var<storage,read> link:array<u32>;
        @group(0) @binding(1) var image:texture_storage_2d<{dst},write>;
        @compute @workgroup_size(1) fn write_new(){{textureStore(image,vec2i(2,3),{store});}}"
        );
        g.dispatch_shader(
            "measure",
            &read,
            "read_old",
            &[
                (0, 0, ShaderInput::Resource(input)),
                (0, 1, ShaderInput::Resource(link)),
            ],
            Grid::Direct([1; 3]),
        )?;
        g.dispatch_shader(
            "replace",
            &write,
            "write_new",
            &[
                (0, 0, ShaderInput::Resource(link)),
                (0, 1, ShaderInput::Resource(output)),
            ],
            Grid::Direct([1; 3]),
        )?;
        // One graphics command can hide either producer by itself. Give
        // the full chain enough cover to actually exercise the owner switch.
        independent_color(&mut g)?;
        independent_color(&mut g)?;
        let key = g.read_image("new contents", output.plane(0, 0))?;
        let (exec, trace) = capture(|| r.prepare_graph(&g, GraphBudget::with_compute(1028)));
        let mut exec = exec?;
        let n = r.compute.independent();
        assert_eq!(exec.independent(), n, "{:?}", trace.events);
        if n {
            assert_eq!(exec.compute_candidates().collect::<Vec<_>>(), [1, 2]);
            assert_eq!(exec.private_bytes(), 1028);
        }
        exec.import_texture(input, &texture)?;
        for policy in [
            QueuePolicy::Serial,
            QueuePolicy::Overlap,
            QueuePolicy::GraphicsFirst,
            QueuePolicy::Overlap,
        ] {
            let (submit, trace) = capture(|| exec.submit_managed(policy));
            submit?;
            let results = exec
                .take_readback()
                .ok_or("missing sparsely written image")?
                .wait()?;
            assert_eq!(exec.used_independent(), n && policy != QueuePolicy::Serial);
            let mut expected = vec![0; 1024];
            expected[4 * (3 * 16 + 2)] = 151;
            if let Some(i) = results[&key]
                .iter()
                .zip(&expected)
                .position(|(a, b)| a != b)
            {
                return Err(format!(
                    "unexpected {format:?} byte {i} for {policy:?}, got {}, expected {}",
                    results[&key][i], expected[i]
                ));
            }
            if policy == QueuePolicy::Overlap {
                if n {
                    assert!(
                        trace
                            .events
                            .iter()
                            .any(|event| event["type"] == "queue_plan"
                                && event["private_views"].as_array().is_some_and(|views| views
                                    .iter()
                                    .any(
                                        |u| u["recycled"] == true && u["full_overwrite"] == false
                                    )))
                    );
                }
                trace.save_test("native-slot-switch")?;
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires a GPU"]
fn rdg_native_rectangular_views_and_overlapping_snapshots_preserve_neighbors() -> Result<(), String>
{
    let r = renderer()?;
    let mut g = FrameGraph::default();
    let kind = Kind::Image {
        size: [8, 8],
        mips: 3,
        layers: 4,
        format: wgpu::TextureFormat::Rgba8Unorm,
    };
    let src = g.resource("selected input", kind, false);
    let dst = g.resource("selected output", kind, false);
    let b = g.resource("overlap", Kind::Buffer { bytes: 512 }, false);
    let mut bytes = vec![0; 512];
    bytes[..4].copy_from_slice(&17u32.to_ne_bytes());
    bytes[256..260].copy_from_slice(&42u32.to_ne_bytes());
    g.upload_buffer("words", b, 0, bytes)?;
    for layer in 1..3 {
        for mip in 1..3 {
            let value = layer as u8 * 10 + mip as u8;
            g.upload_image(
                "seed input",
                src.plane(mip, layer),
                [value, 0, 0, 255].repeat(64 >> (2 * mip)),
            )?;
        }
    }
    let untouched = [(0, 1), (2, 1), (0, 2), (2, 2), (1, 0), (1, 3)];
    for (m, l) in untouched {
        g.upload_image(
            "seed neighbor",
            dst.plane(m, l),
            [219, 187, 203, 255].repeat(64 >> (2 * m)),
        )?;
    }
    let wgsl = r#"
        @group(0) @binding(0) var source:texture_2d_array<f32>;
        @group(0) @binding(1) var head:texture_2d<f32>;
        @group(0) @binding(2) var tail:texture_2d<f32>;
        @group(0) @binding(3) var dst:texture_storage_2d_array<rgba8unorm,write>;
        @group(0) @binding(4) var<storage,read> full:array<u32>;
        @group(0) @binding(5) var<storage,read> first:array<u32>;
        @group(0) @binding(6) var<storage,read> last:array<u32>;
        @compute @workgroup_size(4,4) fn convert(@builtin(global_invocation_id) id:vec3u) {
            let p=vec2i(id.xy);
            let layer=i32(id.z);
            let a=textureLoad(source,p,layer,0).r;
            let b=textureLoad(source,p/2,layer,1).r;
            let c=textureLoad(head,p,0).r+textureLoad(tail,p/2,0).r;
            let n=full[64]+first[0]+last[0]+arrayLength(&full)-arrayLength(&first);
            textureStore(dst,p,layer,vec4f(a,b,c,f32(n)/255.));
        }"#;
    let input = |mips, layers| ShaderInput::ImageView {
        image: src,
        mips,
        layers,
    };
    let bindings = |a| {
        [
            (0, 0, a),
            (0, 1, ShaderInput::Plane(src.plane(1, 1))),
            (0, 2, ShaderInput::Plane(src.plane(2, 1))),
            (
                0,
                3,
                ShaderInput::ImageView {
                    image: dst,
                    mips: 1..2,
                    layers: 1..3,
                },
            ),
            (0, 4, ShaderInput::Range(b, 0..512)),
            (0, 5, ShaderInput::Range(b, 0..256)),
            (0, 6, ShaderInput::Range(b, 256..512)),
        ]
    };
    for bad in [input(1..1, 0..2), input(2..4, 1..2), input(1..3, 1..5)] {
        let n = g.tasks.len();
        assert!(
            g.dispatch_shader(
                "invalid",
                wgsl,
                "convert",
                &bindings(bad),
                Grid::Direct([1, 1, 2])
            )
            .is_err()
        );
        assert_eq!(g.tasks.len(), n);
    }
    let at = g.dispatch_shader(
        "sparse array",
        wgsl,
        "convert",
        &bindings(input(1..3, 1..3)),
        Grid::Direct([1, 1, 2]),
    )?;
    independent_color(&mut g)?;
    let changed = [
        g.read_image("one", dst.plane(1, 1))?,
        g.read_image("two", dst.plane(1, 2))?,
    ];
    let mut neighbors = Vec::new();
    for (m, l) in untouched {
        neighbors.push((m, g.read_image("neighbor", dst.plane(m, l))?));
    }
    let program = &g.tasks[at];
    assert_eq!(program.uses[0].range, 4..6);
    assert_eq!(program.uses[1].range, 7..9);
    assert_eq!(program.uses[4].range, 4..5);
    assert_eq!(program.uses[5].range, 7..8);
    let budget = 2 * (16 + 4) * 4 + 16 * 4 + 4 * 4 + 2 * 16 * 4 + 512 + 256 + 256;
    let (exec, report) = capture(|| r.prepare_graph(&g, GraphBudget::with_compute(budget)));
    let mut exec = exec?;
    let native = r.compute.independent();
    assert_eq!(exec.independent(), native, "{:?}", report.events);
    if native {
        assert_eq!(exec.private_bytes(), budget);
        assert!(
            !r.prepare_graph(&g, GraphBudget::with_compute(budget - 1))?
                .independent()
        );
    }
    for policy in POLICIES {
        let (submitted, trace) = capture(|| exec.submit_managed(policy));
        submitted?;
        let data = exec
            .take_readback()
            .ok_or("missing subresource readback")?
            .wait()?;
        assert_eq!(
            exec.used_independent(),
            native && policy != QueuePolicy::Serial
        );
        for (i, key) in changed.into_iter().enumerate() {
            let value = 11 + i as u8 * 10;
            assert_eq!(
                data[&key],
                [value, value + 1, 23, 165].repeat(16),
                "{policy:?} layer {i}"
            );
        }
        for &(m, key) in &neighbors {
            assert_eq!(data[&key], [219, 187, 203, 255].repeat(64 >> (2 * m)));
        }
        if policy == QueuePolicy::Overlap {
            trace.save_test("native-views")?;
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires a GPU"]
fn rdg_native_storage_texture_layouts_and_sized_buffer_keep_contents() -> Result<(), String> {
    let r = renderer()?;
    let mut g = FrameGraph::default();
    let image = g.resource(
        "storage",
        Kind::Image {
            size: [4, 2],
            layers: 1,
            mips: 1,
            format: wgpu::TextureFormat::R32Uint,
        },
        false,
    );
    g.upload_image(
        "pixels",
        image.plane(0, 0),
        words(&[1, 2, 3, 4, 5, 6, 7, 8]),
    )?;
    let temp = g.storage_slice("bounded transfer", 32)?;
    let result = g.resource("checked", Kind::Buffer { bytes: 32 }, false);
    let first = r#"
        @group(0) @binding(0) var a:texture_storage_2d<r32uint,read_write>;
        @compute @workgroup_size(1) fn update(){
            let p=vec2i(1,0);
            textureStore(a,p,textureLoad(a,p)+vec4u(5u));
        }"#;
    let second = r#"
        @group(0) @binding(0) var a:texture_storage_2d<r32uint,read>;
        @group(0) @binding(1) var<storage,read_write> temp:array<u32>;
        @compute @workgroup_size(4,2) fn copy_out(@builtin(local_invocation_id) id:vec3u) {
            temp[id.y*4+id.x]=textureLoad(a,vec2i(id.xy)).r+arrayLength(&temp);
        }"#;
    let third = r#"
        @group(0) @binding(0) var a:texture_2d<u32>;
        @group(0) @binding(1) var<storage,read> input_data:array<u32>;
        @group(0) @binding(2) var<storage,read_write> output_data:array<u32>;
        @compute @workgroup_size(4,2) fn consume(@builtin(local_invocation_id) id:vec3u){
            let i=id.y*4+id.x;
            output_data[i]=textureLoad(a,vec2i(id.xy),0).r+input_data[i]+arrayLength(&input_data);
        }"#;
    g.dispatch_shader(
        "r32 update",
        first,
        "update",
        &[(0, 0, ShaderInput::Resource(image))],
        Grid::Direct([1; 3]),
    )?;
    g.dispatch_shader(
        "storage read",
        second,
        "copy_out",
        &[
            (0, 0, ShaderInput::Resource(image)),
            (0, 1, ShaderInput::Resource(temp)),
        ],
        Grid::Direct([1; 3]),
    )?;
    g.dispatch_shader(
        "sample after storage read",
        third,
        "consume",
        &[
            (0, 0, ShaderInput::Resource(image)),
            (0, 1, ShaderInput::Resource(temp)),
            (0, 2, ShaderInput::Resource(result)),
        ],
        Grid::Direct([1; 3]),
    )?;
    independent_color(&mut g)?;
    let read = g.read_buffer("answer", result, 0..32)?;
    let texture = g.read_image("history", image.plane(0, 0))?;
    assert_eq!(g.kernels().count(), 3);
    let (exec, trace) = capture(|| r.prepare_graph(&g, GraphBudget::default()));
    let mut exec = exec?;
    let native = r.compute.independent();
    assert_eq!(exec.independent(), native, "{:?}", trace.events);
    for policy in POLICIES {
        exec.submit_managed(policy)?;
        let data = exec
            .take_readback()
            .ok_or("missing storage transfer")?
            .wait()?;
        let expected = [1, 7, 3, 4, 5, 6, 7, 8];
        assert_eq!(data[&texture], words(&expected), "{policy:?}");
        assert_eq!(
            data[&read],
            words(&expected.map(|x| x * 2 + 16)),
            "{policy:?}"
        );
        assert_eq!(
            exec.used_independent(),
            native && policy != QueuePolicy::Serial
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires a GPU"]
fn rdg_native_import_writeback_preserves_gap_and_falls_back_without_copy_dst() -> Result<(), String>
{
    use wgpu::BufferUsages as B;
    let r = renderer()?;
    let mut g = FrameGraph::default();
    let b = g.resource("external history", Kind::Buffer { bytes: 512 }, true);
    let shader = "@group(0) @binding(0) var<storage,read_write> previous:array<u32>;
        @compute @workgroup_size(1) fn revise(){ previous[1]=42u; }";
    let pass = g.dispatch_shader(
        "update",
        shader,
        "revise",
        &[(0, 0, ShaderInput::Range(b, 256..272))],
        Grid::Direct([1; 3]),
    )?;
    independent_color(&mut g)?;
    let check = g.read_buffer("verify history", b, 0..512)?;
    assert_eq!(g.kernels().next().map(|p| p.pass), Some(pass));
    let mut exec = r.prepare_graph(&g, GraphBudget::default())?;
    let native = r.compute.independent();
    assert_eq!(exec.independent(), native);
    for allow in [true, false, true] {
        for policy in POLICIES {
            let extra = if allow { B::COPY_DST } else { B::empty() };
            let buf = r.device.create_buffer(&wgpu::BufferDescriptor {
                size: 512,
                label: None,
                usage: B::STORAGE | B::COPY_SRC | extra,
                mapped_at_creation: true,
            });
            buf.slice(..)
                .get_mapped_range_mut()
                .map_err(|e| e.to_string())?
                .copy_from_slice(&[0xc5; 512]);
            buf.unmap();
            exec.import_buffer(b, &buf)?;
            exec.submit_managed(policy)?;
            let data = exec
                .take_readback()
                .ok_or("missing external buffer")?
                .wait()?;
            let mut want = vec![0xc5; 512];
            want[260..264].copy_from_slice(&42u32.to_ne_bytes());
            assert_eq!(data[&check], want, "{policy:?} copy_dst={allow}");
            assert_eq!(
                exec.used_independent(),
                native && allow && policy != QueuePolicy::Serial
            );
        }
    }
    Ok(())
}
