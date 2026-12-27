//! Standalone repeatable opaque batch workload. GPU timestamps are
//! reported separately from host wall time including snapshot readback.
use clap::Parser;
use custom_render_ui::SceneExtensionProbe;
use std::{fs::File, io::Write, path::PathBuf, time::Instant};
use xrack_layout::Interaction;
use xrack_renderer_wgpu::{Renderer, gpu_world::*};
use xrack_runtime::Component;
#[derive(Parser)]
struct Options {
    /// Target time for 3D timestamps and optional preparation work.
    #[arg(long,value_parser=clap::value_parser!(u64).range(1000..=1_000_000))]
    gpu_budget_us: Option<u64>,
    /// Queue built-in render and compute families before loading the scene.
    #[arg(long)]
    warm_programs: bool,
    /// Also compile this many independent compute variants during measured frames.
    #[arg(long, default_value_t=0,value_parser=clap::value_parser!(u32).range(0..=96))]
    compile_variants: u32,
    #[arg(long,default_value_t=10000,value_parser=clap::value_parser!(u32).range(1..=100000))]
    actors: u32,
    /// Maximum actors per shard, reduced further by the adapter.
    #[arg(long,default_value_t=30000,value_parser=clap::value_parser!(u32).range(1..=65535))]
    shard_size: u32,
    /// Render a 3840 x 2160 viewport at 40 physical pixels per logical pixel.
    #[arg(long, conflicts_with = "scale")]
    uhd: bool,
    /// Sample a distinct animation phase for every actor.
    #[arg(long)]
    unique_poses: bool,
    /// Draw to a persistent 4K-capable target and wait for GPU completion,
    /// without copying every pixel into CPU memory.
    #[arg(long,conflicts_with_all=["rgba","png"])]
    completion: bool,
    /// Optional strict ceiling for every warmed frame, in microseconds.
    #[arg(long,requires="completion",value_parser=clap::value_parser!(u64).range(1..))]
    max_frame_us: Option<u64>,
    /// Compare against the original triangle list.
    #[arg(long, conflicts_with = "meshlets")]
    direct: bool,
    #[arg(long, conflicts_with = "hiz")]
    single_sided: bool,
    #[arg(long, requires = "voxelize")]
    independent_gi: bool,
    /// Add a third authored 8-triangle LOD under seven physical pixels.
    #[arg(long, requires = "lod")]
    distant: bool,
    /// Enlarge one actor in sixteen to exercise mixed projected sizes.
    #[arg(long, requires = "lod", conflicts_with = "gltf")]
    mixed_lod: bool,
    /// Also use the final authored proxy for voxel coverage.
    #[arg(long,requires_all=["distant","voxel_proxy"])]
    distant_voxels: bool,
    /// Use metallic and dielectric GGX surfaces.
    #[arg(long, requires = "materials")]
    pbr: bool,
    #[arg(long,default_value_t=60,value_parser=clap::value_parser!(u32).range(5..=10000))]
    frames: u32,
    #[arg(long,default_value_t=10,value_parser=clap::value_parser!(u32).range(1..=40))]
    scale: u32,
    /// Also replace the dynamic emissive volume and origin buffer every frame.
    #[arg(long)]
    relight: bool,
    /// Resubmit unchanged lighting, allowing temporal blending to continue.
    #[arg(long, conflicts_with = "relight")]
    steady: bool,
    /// Alternate geometry/material and light edits with stable frames.
    #[arg(long, conflicts_with_all = ["relight","steady"])]
    pulse: bool,
    /// Move a small light with temporal blending disabled (partial updates).
    #[arg(long, conflicts_with_all = ["relight","steady","pulse"])]
    local_light: bool,
    /// Use an authored 96-vertex LOD below eight physical pixels.
    #[arg(long, conflicts_with = "gltf")]
    lod: bool,
    /// Rebuild the occupancy grid from skinned triangle surfaces.
    #[arg(long)]
    voxelize: bool,
    /// Voxelize the first authored LOD instead of the full-resolution mesh.
    #[arg(long,requires_all=["lod","voxelize"])]
    voxel_proxy: bool,
    /// Animate just this many actors, retaining the other static contributors.
    #[arg(long,requires="voxelize",value_parser=clap::value_parser!(u32).range(1..=100000))]
    moving_actors: Option<u32>,
    /// Rebuild the same scene in full each tick for a matched reference.
    #[arg(long, requires = "voxelize")]
    rebuild_voxels: bool,
    /// Split the opaque synthetic mesh into a pair of material ranges per LOD.
    #[arg(long, conflicts_with = "gltf")]
    materials: bool,
    /// Use GPU culling and indirect draw of 64-triangle clusters.
    #[arg(long)]
    meshlets: bool,
    /// Add the same large foreground occluder in both reference and Hi-Z runs.
    #[arg(long, conflicts_with = "gltf")]
    cover: bool,
    /// Build the current frame's depth pyramid from the foreground mesh.
    #[arg(long,requires_all=["cover","meshlets"])]
    hiz: bool,
    /// Number of nested irradiance grids.
    #[arg(long,default_value_t=1,value_parser=clap::value_parser!(u8).range(1..=4))]
    levels: u8,
    /// GI propagation iterations per dirty grid.
    #[arg(long,default_value_t=5,value_parser=clap::value_parser!(u32).range(1..=12))]
    bounces: u32,
    /// Exercise partial workgroups at all three volume boundaries.
    #[arg(long)]
    odd_grid: bool,
    /// Total material bounds in the GI volume, including the emissive box.
    #[arg(long,default_value_t=1,value_parser=clap::value_parser!(u32).range(1..=128))]
    solids: u32,
    /// Benchmark without per-pass timestamp queries or viewport statistics.
    #[arg(long)]
    no_timing: bool,
    /// Dump measured RGBA frames for separate correctness runs.
    #[arg(long)]
    rgba: Option<PathBuf>,
    /// Number of persistent GPU particles.
    #[arg(long,default_value_t=0,value_parser=clap::value_parser!(u32).range(0..=65535))]
    particles: u32,
    /// Optional raw glTF skin workload. Select the first skinned mesh node.
    #[arg(long)]
    gltf: Option<PathBuf>,
    #[arg(long, default_value_t = 0)]
    clip: usize,
    #[arg(long)]
    csv: Option<PathBuf>,
    #[arg(long)]
    png: Option<PathBuf>,
}
// Immutable tube mesh with 8 axial bands, 8 circumferential segments
// and an authored phase offset per joint. Every actor references all 64 joints.
fn tube(vertical: u32, stride: u32) -> Vec<Vertex> {
    let mut vertices = Vec::new();
    let vertex = |r: u32, k: u32| {
        let angle = k as f32 * std::f32::consts::FRAC_PI_4;
        let (s, c) = angle.sin_cos();
        let bone = r.min(7) * 8 + k % 8;
        Vertex {
            position: [s * 0.4, r as f32 * 0.24 - 0.96, c * 0.4],
            normal: [s, 0., c],
            uv: [k as f32 / 8., r as f32 / 8.],
            bones: [bone, (bone + 8).min(63), 0, 0, 0, 0, 0, 0],
            weights: [0.7, 0.3, 0., 0., 0., 0., 0., 0.],
        }
    };
    for r in (0..8).step_by(vertical as usize) {
        for k in (0..8).step_by(stride as usize) {
            let v = [
                vertex(r, k),
                vertex(r, k + stride),
                vertex(r + vertical, k),
                vertex(r + vertical, k + stride),
            ];
            vertices.extend([0, 1, 2, 2, 1, 3].map(|i| v[i]));
        }
    }
    vertices
}
fn batch(capacity: u32) -> Batch {
    let vertices = tube(1, 1);
    let palette = (0..64 * 16)
        .map(|i| {
            let phase = ((i / 64) * 2 + (i % 64) / 8) as f32 * std::f32::consts::TAU / 32.;
            Joint {
                translation: [0.42 * phase.sin(), 0., 0.1 * phase.cos()],
                ..Default::default()
            }
        })
        .collect();
    Batch {
        capacity,
        vertices,
        skin: Skin::Baked {
            joints: 64,
            palette,
        },
        texture: VirtualTexture {
            edge: 8,
            side: 4,
            slots: 16,
            uploads_per_frame: 4,
            root: [180, 210, 220, 255].repeat(64),
        },
        volume: Volume {
            size: [48, 40, 16],
            origin: [-3., -2.5, -1.],
            spacing: 0.13,
            bounces: 5,
            reflectance: 0.84,
        },
    }
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let opt = Options::parse();
    let n = opt.actors;
    let mut pixels = opt.rgba.map(File::create_new).transpose()?;
    let mut file = opt.csv.map(File::create_new).transpose()?;
    if let Some(f) = &mut file {
        let endpoint = if opt.completion {
            "host_completed_us"
        } else {
            "host_snapshot_us"
        };
        writeln!(
            f,
            "host_frame,{endpoint},gpu_frame,animation_ns,lighting_ns,feedback_ns,viewport_ns,all_tracked_ns,voxel_ns,particle_ns,depth_ns,cluster_ns"
        )?;
    }
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    renderer.set_viewport_statistics_enabled(!opt.no_timing);
    use xrack_renderer_wgpu::compilation::{GameProgram as P, PipelineRequest, Priority};
    if let Some(us) = opt.gpu_budget_us {
        renderer.set_gpu_budget(std::time::Duration::from_micros(us))?;
    }
    if opt.warm_programs {
        renderer.prepare_game_programs(
            &[
                P::Crowd,
                P::Particles,
                P::Mesh,
                P::AmbientOcclusion,
                P::Display,
                P::Bloom,
                P::DepthOfField,
                P::Grid,
                P::InstanceCompaction,
            ],
            Priority::Soon,
        )?;
    }
    if opt.compile_variants > opt.frames {
        return Err("--compile-variants cannot exceed --frames".into());
    }
    let mut app = SceneExtensionProbe::new();
    let (pixel_width, pixel_height, scale) = if opt.uhd {
        app.set_view_height(xrack_runtime::Length(54.));
        (3840, 2160, 40.)
    } else {
        (96 * opt.scale, 80 * opt.scale, opt.scale as f32)
    };
    app.set_actor(false);
    let limit = n.min(opt.shard_size);
    let mut data = batch(limit);
    if let Some(path) = &opt.gltf {
        let loaded = xrack_scene_import::load_mesh_file(path, Default::default())?;
        let Some(xrack_runtime::scene3d::MeshAsset::Animated(model)) = loaded.asset.asset() else {
            return Err("expected an animated mesh".into());
        };
        let node = model
            .nodes()
            .iter()
            .position(|n| n.skin.is_some())
            .ok_or("no skinned node")?;
        data = Batch::from_gltf(model, node, opt.clip, limit, data.texture, data.volume)?;
    }
    data.volume.bounces = opt.bounces;
    if opt.odd_grid {
        data.volume.size = [47, 39, 15];
    }
    let joints = data.skin.joints();
    let vertex_count = data.vertices.len();
    let cover = if opt.cover {
        if n != limit || n == 65535 {
            return Err("Hi-Z cover requires one batch with one free actor slot".into());
        }
        data.capacity += 1;
        let vertices = [
            [-1.3, -1.3],
            [1.3, -1.3],
            [1.3, 1.3],
            [-1.3, -1.3],
            [1.3, 1.3],
            [-1.3, 1.3],
        ]
        .map(|[x, y]| Vertex {
            position: [x, y, 0.],
            normal: [0., 0., 1.],
            uv: [x * 0.3 + 0.5, y * 0.3 + 0.5],
            bones: [0; 8],
            weights: [1., 0., 0., 0., 0., 0., 0., 0.],
        })
        .to_vec();
        vec![Geometry {
            vertices,
            lods: vec![],
        }]
    } else {
        vec![]
    };
    let scene = GpuScene {
        meshes: cover,
        meshlets: opt.meshlets,
        light_levels: opt.levels,
        occluders: if opt.hiz { vec![1] } else { vec![] },
        voxelize: opt.voxelize,
        lods: if opt.lod {
            let mut lods = vec![GeometryLod {
                below_pixels: 8.,
                vertices: tube(2, 2),
            }];
            if opt.distant {
                lods.push(GeometryLod {
                    below_pixels: 7.,
                    vertices: tube(8, 2),
                });
            }
            lods
        } else {
            vec![]
        },
        particles: (opt.particles > 0).then(|| {
            let side = (opt.particles as f32).sqrt().ceil();
            ParticleSystem {
                gravity: [0., -0.2, -1.8],
                drag: 0.1,
                restitution: 0.75,
                particles: (0..opt.particles)
                    .map(|i| Particle {
                        position: [
                            ((i as f32 % side + 0.5) / side - 0.5) * 3.8,
                            (((i as f32 / side).floor() + 0.5) / side - 0.5) * 3.3,
                            0.75,
                        ],
                        velocity: [0.04, 0., -((i % 17) as f32) * 0.015],
                        radius: 0.005,
                        lifetime: 300.,
                        color: [1., 0.44, 0.12],
                    })
                    .collect(),
            }
        }),
        ..Default::default()
    };
    let mut shards = Vec::new();
    let total = n + u32::from(opt.cover);
    let mut first = 0;
    let limits = BatchLimits::from_device(&renderer.device);
    while first < total {
        let mut batch = data.clone();
        batch.capacity = batch.capacity.min(total - first);
        let mut part = scene.clone();
        if first != 0 {
            part.particles = None;
        }
        let name = format!("bench-world/{}", shards.len());
        let gpu = GpuWorld::register_scene(&name, batch, part, |_| {
            Ok(Some([156, 221, 200, 255].repeat(64)))
        })?;
        let capacity = gpu.fit_capacity(limits)?;
        gpu.set_indexed(!opt.direct)?;
        gpu.set_single_sided(opt.single_sided)?;
        gpu.set_light_reuse(!opt.independent_gi)?;
        if opt.voxel_proxy {
            gpu.set_voxel_lod(if opt.distant_voxels { 2 } else { 1 })?;
        }
        if opt.cover && capacity < total {
            return Err("Hi-Z cover cannot span independent depth pyramids".into());
        }
        let end = first + capacity;
        shards.push((first as usize..end as usize, gpu));
        first = end;
    }
    if opt.voxelize && shards.len() > 1 {
        for (_, gpu) in &shards {
            gpu.set_light_group(Some("benchmark"))?;
        }
    }
    app.set_extensions(
        shards
            .iter()
            .map(|(_, gpu)| gpu.name().to_owned())
            .collect(),
    );
    if opt.moving_actors.is_some_and(|k| k > n) {
        return Err("moving actor count exceeds total".into());
    }
    if opt.materials {
        let palette = vec![
            WorldMaterial {
                albedo: [1., 0.35, 0.1],
                pbr: opt.pbr.then_some(MetallicRoughness {
                    metallic: 0.92,
                    roughness: 0.25,
                }),
                ..Default::default()
            },
            WorldMaterial {
                albedo: [0.25, 0.7, 1.],
                pbr: opt.pbr.then_some(MetallicRoughness {
                    metallic: 0.,
                    roughness: 0.8,
                }),
                ..Default::default()
            },
        ];
        let mut ranges = vec![];
        for lod in 0..=scene.lods.len() as u32 {
            let end = if lod == 0 {
                vertex_count as u32 / 3
            } else {
                (scene.lods[(lod - 1) as usize].vertices.len() / 3) as u32
            };
            for (material, triangles) in [0..end / 2, end / 2..end].into_iter().enumerate() {
                ranges.push(MaterialRange {
                    mesh: 0,
                    lod,
                    triangles,
                    material,
                });
            }
        }
        for (_, gpu) in &shards {
            gpu.set_materials(palette.clone(), &ranges)?;
        }
    }
    let width = (n as f32).sqrt().ceil();
    let mut frame = Frame {
        actors: (0..n)
            .map(|i| {
                let x = (i as f32 % width + 0.5) / width;
                let y = ((i as f32 / width).floor() + 0.5) / width;
                Actor {
                    position: [(x - 0.5) * 4.1, (y - 0.5) * 3.6, 0.],
                    scale: if opt.mixed_lod && i % 16 == 0 {
                        3.5 / width
                    } else {
                        1.7 / width
                    },
                    radius: 2.,
                    samples: if opt.gltf.is_some() { 1 } else { 16 },
                    fps: if opt.moving_actors.is_some_and(|k| i >= k) {
                        0.
                    } else if opt.gltf.is_some() {
                        1.
                    } else {
                        18.
                    },
                    phase: if opt.unique_poses {
                        i as f32 * 16. / n as f32
                    } else {
                        (i % 31) as f32 * 0.5
                    },
                    tint: [0.4 + 0.6 * x, 0.5 + 0.5 * y, 1.],
                    ..Default::default()
                }
            })
            .collect(),
        ambient: [0.14; 3],
        indirect_gain: 0.9,
        history: 0.15,
        lights: vec![
            PointLight {
                position: [1., -0.3, 1.5],
                radius: 4.,
                power: [3., 2., 0.6],
            },
            PointLight {
                position: [-1., 1., 1.2],
                radius: 5.,
                power: [1., 2., 4.],
            },
        ],
        solids: vec![Solid {
            min: [-0.9, -1., -0.35],
            max: [-0.3, 1., -0.1],
            albedo: [0.9, 0.5, 0.4],
            emission: [4., 0.2, 0.3],
        }],
        ..Default::default()
    };
    for i in 1..opt.solids {
        let x = (i % 8) as f32 * 0.51 - 1.9;
        let y = ((i / 8) % 8) as f32 * 0.45 - 1.7;
        let z = (i / 64) as f32 * 0.56 - 0.38;
        frame.solids.push(Solid {
            min: [x, y, z],
            max: [x + 0.21, y + 0.18, z + 0.23],
            albedo: [0.3 + 0.08 * (i % 7) as f32, 0.55, 0.78],
            emission: [0.08, 0.02, 0.01],
        });
    }
    let mut bindings = vec![Instance::default(); n as usize];
    if opt.cover {
        frame.actors.push(Actor {
            position: [0., 0., 1.],
            radius: 2.,
            tint: [0.08, 0.15, 0.18],
            ..Default::default()
        });
        bindings.push(Instance {
            mesh: 1,
            ..Default::default()
        });
    }
    if opt.local_light {
        frame.history = 0.;
        frame.lights[0].radius = 0.36;
        frame.lights[0].position = [0.7, 0.35, 0.12];
    }
    let material_set = frame.solids.clone();
    let submit = |f: &Frame| -> Result<(), String> {
        for (range, gpu) in &shards {
            let view = Frame {
                actors: f.actors[range.clone()].to_vec(),
                seconds: f.seconds,
                lights: f.lights.clone(),
                solids: f.solids.clone(),
                ambient: f.ambient,
                indirect_gain: f.indirect_gain,
                history: f.history,
            };
            gpu.submit_scene(view, bindings[range.clone()].to_vec())?;
        }
        Ok(())
    };
    submit(&frame)?;
    let mut host = vec![];
    let mut device = vec![];
    let mut animate = vec![];
    let mut pyramid = vec![];
    let mut lighting = vec![];
    let mut voxel = vec![];
    let mut particle = vec![];
    let mut last = 0;
    let mut last_seen = 0;
    let target = opt.completion.then(|| {
        renderer.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("World benchmark offscreen attachment"),
            size: wgpu::Extent3d {
                width: pixel_width,
                height: pixel_height,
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
        })
    });
    let mut measured = None;
    for i in 0..opt.frames + 16 {
        if i == 16 {
            measured = Some(Instant::now());
        }
        let start = Instant::now();
        frame.seconds = i as f32 / 60.;
        if i >= 16 && i - 16 < opt.compile_variants {
            // Keep compilation pressure independent of the timed draw. Each
            // WGSL program varies the culling threshold; no extra dispatch.
            let radius = i - 15;
            let source=format!("@group(0) @binding(0) var<storage,read_write> flags: array<u32>;
                @compute @workgroup_size(64) fn classify(@builtin(global_invocation_id) id:vec3u) {{
                    if id.x<arrayLength(&flags) {{ flags[id.x]=select(0u,1u,flags[id.x]>{radius}u); }}
                }}");
            renderer.prepare_program(
                PipelineRequest::compute_wgsl("stress culling variant", source, "classify"),
                Priority::Background,
            )?;
        }
        if opt.pulse {
            // Exercise reporting a change, rebuilding a cache and replaying it.
            match i % 24 {
                0 => frame.solids.clone_from(&material_set),
                4 => frame.solids[0].emission[1] = 1. + frame.seconds.sin().abs(),
                8 => frame.lights[0].position[0] = frame.seconds.cos(),
                12 => frame.solids.truncate(1),
                16 => frame.history = 0.7,
                19 => frame.history = 0.,
                20 => frame.history = 0.15,
                _ => {}
            }
        } else if opt.local_light {
            frame.lights[0].position[0] = 0.7 + 0.25 * frame.seconds.sin();
        } else if opt.relight {
            frame.solids[0].emission[0] = 2. + (frame.seconds * 2.).sin();
            if let Some(solid) = frame.solids.get_mut(1) {
                solid.albedo[1] = 0.55 + 0.35 * (frame.seconds * 3.).cos();
            }
        }
        if opt.relight || opt.steady || opt.pulse || opt.local_light {
            submit(&frame)?;
        } else {
            for (_, gpu) in &shards {
                gpu.set_time(frame.seconds)?;
            }
        }
        if opt.rebuild_voxels {
            for (_, gpu) in &shards {
                gpu.invalidate_voxels()?;
            }
        }
        let image = if let Some(target) = &target {
            let (_, frame) = renderer.draw_offscreen(
                &app.render_shared(),
                target,
                scale,
                &Interaction::default(),
            )?;
            renderer.device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(10)),
            })?;
            drop(frame);
            None
        } else {
            Some(renderer.snapshot(
                &app.render_shared(),
                pixel_width,
                pixel_height,
                scale,
                &Interaction::default(),
            )?)
        };
        let elapsed = start.elapsed().as_micros() as u64;
        if !opt.no_timing {
            renderer.poll_viewport_gpu_timing();
        }
        if i == opt.frames + 15
            && let Some(path) = &opt.png
        {
            image
                .as_ref()
                .ok_or("no frame readback")?
                .write_png(File::create_new(path)?)?;
        }
        if i >= 16 {
            host.push(elapsed);
            if let Some(f) = &mut pixels {
                f.write_all(&image.as_ref().ok_or("no frame readback")?.rgba)?;
            }
        }
        if opt.no_timing {
            if i >= 16
                && let Some(f) = &mut file
            {
                writeln!(f, "{i},{elapsed},,,,,,,,,,")?;
            }
            continue;
        }
        let stats = renderer.viewport_statistics().ok_or("missing statistics")?;
        if let Some(g) = &stats.gpu
            && g.frame > last
            && !g.truncated
            && let Some(v) = g.views.first()
        {
            last = g.frame;
            if last_seen == 0 {
                eprintln!(
                    "GPU pass names: {:?}",
                    v.passes.iter().map(|p| &p.name).collect::<Vec<_>>()
                );
            }
            last_seen += 1;
            if i < 16 {
                continue;
            }
            let sum = |names: &[&str]| {
                v.passes
                    .iter()
                    .filter(|p| names.contains(&p.name.as_str()))
                    .map(|p| p.gpu_nanos)
                    .sum::<u64>()
            };
            let pose = sum(&[
                "classify",
                "animate",
                "animate_rig",
                "elect_poses",
                "sample_poses",
                "sample_rigs",
                "assemble_rigs",
                "compact",
                "mask_bins",
                "prefix_bins",
                "scatter_bins",
                "assemble",
            ]);
            let vox = sum(&[
                "clear_bricks",
                "select_occupants",
                "voxelize",
                "voxelize_view",
                "merge_occupants",
                "restore_owners",
                "gather_occupancy",
                "distribute_occupancy",
                "resolve_occupancy",
            ]);
            let sim = sum(&[
                "simulate",
                "simulate_linear",
                "pack_particles",
                "particle_masks",
                "particle_offsets",
                "scatter_particles",
            ]);
            voxel.push(vox);
            particle.push(sim);
            let gi = sum(&["inject", "propagate", "accumulate"]);
            let vt = sum(&["resolve"]);
            let main = sum(&["XRack 3D viewport"]);
            let depth = sum(&["Occluder depth", "Hi-Z reduce"]);
            pyramid.push(sum(&["Hi-Z reduce"]));
            let cluster = sum(&[
                "Meshlet bounds",
                "Meshlet test",
                "pack_meshlets",
                "mark_meshlets",
                "prefix_meshlets",
                "scatter_meshlets",
                "publish_meshlets",
            ]);
            if let Some(f) = &mut file {
                writeln!(
                    f,
                    "{i},{elapsed},{last},{pose},{gi},{vt},{main},{},{vox},{sim},{depth},{cluster}",
                    v.gpu_nanos
                )?;
            }
            device.push(v.gpu_nanos);
            animate.push(pose);
            lighting.push(gi);
        } else if i >= 16
            && let Some(f) = &mut file
        {
            writeln!(f, "{i},{elapsed},,,,,,,,,,")?;
        }
    }
    println!("device_reservations={:?}", renderer.world_memory_usage());
    if let Some(start) = measured {
        println!(
            "completed_frames={} sustained_fps={:.2}",
            opt.frames,
            f64::from(opt.frames) / start.elapsed().as_secs_f64()
        );
    }
    let mut sampled = 0;
    let mut visible = 0;
    let mut reserved = 0;
    let mut occupied = 0u64;
    for (rows, gpu) in &shards {
        let stats = gpu.statistics();
        if stats.last_error.is_some()
            || stats.visible as usize != rows.len()
            || (opt.meshlets && stats.tested_meshlets == 0)
            || (opt.hiz && stats.depth_builds == 0)
            || stats.voxel_lod != u8::from(opt.voxel_proxy) + u8::from(opt.distant_voxels)
            || (opt.voxelize && stats.light_peers != shards.len() - 1)
            || stats.draws < u64::from(opt.frames)
        {
            return Err(format!("GPU validation failed {stats:?}").into());
        }
        sampled += stats.sampled_poses;
        visible += stats.visible;
        occupied += u64::from(stats.occupied_voxels);
        let memory = gpu.reservation();
        reserved += memory.buffer_bytes + memory.atlas_bytes;
        println!("{stats:?}");
    }
    if opt.voxelize && opt.gltf.is_none() && occupied == 0 {
        return Err("no occupied voxels".into());
    }
    if opt.unique_poses && sampled != total {
        return Err("pose count mismatch".into());
    }
    println!(
        "pixels={pixel_width}x{pixel_height} actors={n} vertices_per_actor={vertex_count} joints={joints} relight={} shards={} visible={visible} sampled_poses={sampled} reserved_bytes={reserved}",
        opt.relight,
        shards.len()
    );
    for (name, times) in [
        (
            if opt.completion {
                "host_completed_us"
            } else {
                "host_snapshot_us"
            },
            &mut host,
        ),
        ("tracked_gpu_ns", &mut device),
        ("pyramid_gpu_ns", &mut pyramid),
        ("pose_gpu_ns", &mut animate),
        ("gi_gpu_ns", &mut lighting),
        ("voxel_gpu_ns", &mut voxel),
        ("particle_gpu_ns", &mut particle),
    ] {
        if times.is_empty() || times.iter().all(|&t| t == 0) {
            continue;
        }
        times.sort_unstable();
        let pct = |v: usize| times[(times.len() * v).div_ceil(100) - 1];
        let budget = if name.starts_with("host_") {
            opt.gpu_budget_us.unwrap_or(16666)
        } else {
            opt.gpu_budget_us.map_or(16666666, |us| us * 1000)
        };
        let missed = times.iter().filter(|&&v| v > budget).count();
        println!(
            "{name} samples={} p50={} p95={} p99={} max={} over_budget={missed}",
            times.len(),
            pct(50),
            pct(95),
            pct(99),
            times[times.len() - 1]
        );
    }
    let mut work = renderer.poll_programs();
    println!("compilation_at_end={work:?}");
    let deadline = Instant::now() + std::time::Duration::from_secs(30);
    while work.queued + work.running > 0 {
        if Instant::now() >= deadline {
            return Err("preparation did not drain".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
        work = renderer.drain_preparation();
    }
    if let Some(err) = renderer.take_compilation_error() {
        return Err(err.into());
    }
    println!(
        "compilation_after_drain={work:?} cache={:?}",
        renderer.program_cache_stats()
    );
    if let Some(ceiling) = opt.max_frame_us
        && host.last().is_none_or(|&v| v > ceiling)
    {
        return Err(format!("frame time exceeded {ceiling} us").into());
    }
    Ok(())
}
