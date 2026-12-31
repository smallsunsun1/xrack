//! Compare the compiled kernels to the headless reference on a real device.
use xrack::{effects::GpuSystem, game::vfx::*, renderer::wgpu as w};
type Test = Result<(), Box<dyn std::error::Error>>;
fn device() -> Result<(w::Device, w::Queue), Box<dyn std::error::Error>> {
    let instance = w::Instance::new(w::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter =
        pollster::block_on(xrack::renderer::GpuSelection::from_env()?.select(&instance, None))?;
    Ok(pollster::block_on(
        adapter.request_device(&w::DeviceDescriptor::default()),
    )?)
}

fn compare(a: &Particle, b: &Particle) {
    assert_eq!(a.tag, b.tag);
    assert_eq!(a.status, b.status);
    if a.alive() || a.status[1] != 0 {
        for (i, (x, y)) in a
            .data
            .iter()
            .flatten()
            .zip(b.data.iter().flatten())
            .enumerate()
        {
            assert!(
                (x - y).abs() < 0.0035,
                "particle {:?} field {} expected {x} got {y}",
                a.tag,
                i
            );
        }
    }
}

fn run(g: EffectGraph, steps: u32) -> Test {
    let (d, q) = device()?;
    let program = g.compile(Limits::desktop())?;
    let mut cpu = program.instance();
    let mut gpu = GpuSystem::new(&d, program.clone())?;
    let mut seen = 0;
    let mut expirations = 0;
    for first in (0..steps).step_by(12) {
        let mut encoder = d.create_command_encoder(&Default::default());
        let mut frames = vec![];
        for i in first..(first + 12).min(steps) {
            let extra = if i == 2 && !g.channels.is_empty() {
                let e = Event::external(&program, &Signal::Channel("fire".into()), [0.5, 0., 0.])?;
                assert!(cpu.feed(e));
                vec![e]
            } else {
                vec![]
            };
            if let Some(limit) = match i {
                90 => Some(0),
                95 => Some(64),
                105 => Some(u32::MAX),
                _ => None,
            } {
                cpu.admit(limit);
                gpu.admit(limit);
            }
            if i == 4 && g.parameters.contains_key("wind") {
                cpu.parameter("wind", [-0.01, 0., 0., 0.])?;
                gpu.parameter("wind", [-0.01, 0., 0., 0.])?;
            }
            cpu.step();
            gpu.step(&mut encoder, &extra)?;
            frames.push((
                cpu.stats(),
                cpu.particles().to_vec(),
                cpu.events().to_vec(),
                gpu.snapshot(&mut encoder, true),
            ));
        }
        q.submit([encoder.finish()]);
        let mut reads: Vec<_> = frames
            .into_iter()
            .map(|(stats, state, events, ticket)| (stats, state, events, ticket.map()))
            .collect();
        d.poll(w::PollType::wait_indefinitely())?;
        for (i, (stats, state, events, read)) in reads.iter_mut().enumerate() {
            let out = read.poll()?.ok_or("missing frame")?;
            assert_eq!(out.tick.stats, *stats, "tick {}", first + i as u32);
            assert_eq!(out.particles.len(), state.len());
            assert_eq!(out.tick.events.len(), events.len());
            for (a, b) in state.iter().zip(&out.particles) {
                compare(a, b);
            }
            for (a, b) in events.iter().zip(&out.tick.events) {
                compare(&a.particle, &b.particle);
            }
            seen += stats.collisions;
            expirations += stats.expired;
        }
    }
    if steps >= 120 {
        assert!(seen > 0 && expirations > 0);
    }
    Ok(())
}
#[test]
fn gpu_particle_lifecycle_matches_cpu_during_batched_steps() -> Test {
    let mut graph = showcase(Space::World);
    graph.event_capacity = 128;
    run(graph, 126)
}
#[test]
fn signed_fields_prefix_order_and_overflow_survive_a_partial_workgroup() -> Test {
    let mut g = EffectGraph {
        space: Space::Canvas,
        frequency: 20,
        event_capacity: 7,
        ..Default::default()
    };
    let grid = Grid {
        origin: [-2., -2., 0.],
        step: [0.25, 0.25, 1.],
        size: [17, 17, 1],
    };
    g.fields.insert(
        "wind".into(),
        VectorField::from_fn(grid.clone(), |p| [p[1], 0., 0.])?,
    );
    g.colliders
        .push(Collider::Distance(Field::from_fn(grid, |p| p[1])?));
    let mut layer = Layer {
        position: [0., 1., 0.],
        velocity: [0., -5., 0.],
        capacity: 129,
        rate: 0,
        burst: 168,
        collision: Some(Collision {
            restitution: 0.5,
            ..Default::default()
        }),
        ..Default::default()
    };
    layer.spawn.push(
        Operation::Field("wind".into()),
        [Input::Attribute(Attribute::Position)],
    );
    layer
        .spawn
        .push(Operation::Store(Attribute::Style), [Input::Socket(1)]);
    g.emitters.push(layer);
    run(g, 13)
}

fn target(d: &w::Device, format: w::TextureFormat, msaa: u32) -> w::Texture {
    let use_ = if format == w::TextureFormat::Depth32Float {
        w::TextureUsages::TEXTURE_BINDING
    } else {
        w::TextureUsages::COPY_SRC
    };
    d.create_texture(&w::TextureDescriptor {
        label: None,
        size: w::Extent3d {
            width: 256,
            height: 160,
            depth_or_array_layers: 1,
        },
        dimension: w::TextureDimension::D2,
        format,
        usage: w::TextureUsages::RENDER_ATTACHMENT | use_,
        mip_level_count: 1,
        sample_count: msaa,
        view_formats: &[],
    })
}
fn take(
    d: &w::Device,
    q: &w::Queue,
    t: &w::Texture,
    mut e: w::CommandEncoder,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let b = d.create_buffer(&w::BufferDescriptor {
        label: None,
        size: 256 * 160 * 4,
        usage: w::BufferUsages::MAP_READ | w::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    e.copy_texture_to_buffer(
        t.as_image_copy(),
        w::TexelCopyBufferInfo {
            buffer: &b,
            layout: w::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(1024),
                rows_per_image: Some(160),
            },
        },
        t.size(),
    );
    q.submit([e.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    b.slice(..).map_async(w::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    d.poll(w::PollType::wait_indefinitely())?;
    rx.recv()??;
    Ok(b.slice(..).get_mapped_range()?.to_vec())
}
#[test]
fn all_outputs_render_and_obey_the_same_depth_contract() -> Test {
    use xrack::{
        effects::{Painter, Projection, Surface, Upload, Vertex},
        renderer::SceneExtensionDepth,
    };
    let (d, q) = device()?;
    let mut g = showcase(Space::Canvas);
    let l = &mut g.emitters[0];
    l.spawn.push(
        Operation::Store(Attribute::Custom("end".into())),
        [Input::Parameter("end".into())],
    );
    l.outputs.extend([
        Output::Beam {
            target: "end".into(),
            steps: 18,
            branches: 3,
            jitter: 0.12,
        },
        Output::Mesh {
            asset: "shard".into(),
        },
    ]);
    let program = g.compile(Limits::desktop())?;
    let mut sim = GpuSystem::new(&d, program.clone())?;
    let mut cpu = program.instance();
    let mut e = d.create_command_encoder(&Default::default());
    for _ in 0..98 {
        sim.step(&mut e, &[])?;
        cpu.step();
    }
    q.submit([e.finish()]);
    let mut render = Painter::new(&d);
    render.set_mesh(
        "shard".into(),
        &[[-1., 0., 0.], [0., 1., 0.], [1., 0., 0.]].map(|position| Vertex {
            position,
            normal: [0., 0., 1.],
            uv: [0.; 2],
        }),
    )?;
    let uploaded = Upload::new(&d, &cpu)?;
    let format = w::TextureFormat::Rgba8Unorm;
    let run = |render: &mut Painter,
               reference: bool,
               msaa: u32|
     -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let mut e = d.create_command_encoder(&Default::default());
        let target_color = target(&d, format, 1);
        let depth = (msaa > 0).then(|| {
            target(&d, w::TextureFormat::Depth32Float, msaa).create_view(&Default::default())
        });
        if let Some(view) = &depth {
            drop(e.begin_render_pass(&w::RenderPassDescriptor {
                label: None,
                depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment {
                    view,
                    depth_ops: Some(w::Operations {
                        load: w::LoadOp::Clear(0.2),
                        store: w::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            }));
        }
        let surface = Surface {
            target: &target_color.create_view(&Default::default()),
            format,
            size: [256, 160],
            scissor: None,
            clear: true,
            depth: depth.as_ref().map(|view| SceneExtensionDepth {
                view,
                format: w::TextureFormat::Depth32Float,
                sample_count: msaa,
            }),
        };
        let state = if reference {
            uploaded.streams(&cpu)
        } else {
            sim.streams()
        };
        assert_eq!(
            render.draw(
                &mut e,
                state,
                surface,
                Projection::centered(Space::Canvas, 256., 160., 45.)
            )?,
            8
        );
        take(&d, &q, &target_color, e)
    };
    let actual = run(&mut render, false, 0)?;
    let reference = run(&mut render, true, 0)?;
    assert!(
        actual
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[3] > 10)
            .count()
            > 60
    );
    assert!(
        actual
            .iter()
            .zip(reference)
            .filter(|(a, b)| a.abs_diff(*b) > 5)
            .count()
            < 128
    );
    for n in [1, 4] {
        assert!(run(&mut render, false, n)?.iter().all(|v| *v == 0));
    }
    Ok(())
}

#[test]
fn two_views_share_one_clock_and_feedback_stream() -> Test {
    use xrack::{
        effects::{Assets, Backend, Player},
        runtime::{Length, Node, Value},
    };
    let mut renderer = pollster::block_on(xrack::renderer::Renderer::new(
        w::Instance::new(w::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for compute in [true, false] {
        let graph = showcase(Space::World);
        let player = Player::new(
            graph,
            Assets::default(),
            Limits {
                compute,
                ..Limits::desktop()
            },
        )?;
        player.profile(true);
        player.feedback(4);
        player.configure_canvas(Some(36.));
        player.seek(3)?;
        let key = if compute {
            "test/compute-effect"
        } else {
            "test/host-effect"
        };
        let _binding = player.register(key)?;
        let build = |frame: i64| {
            let mut window = Node::new("Window", None);
            for (idx, kind) in ["CustomRender", "SceneView3D"].into_iter().enumerate() {
                let mut n = Node::new(kind, None);
                n.set_property("x", Length((idx * 256) as f64).into());
                n.set_property("width", Length(256.).into());
                n.set_property("height", Length(160.).into());
                if idx == 0 {
                    n.set_property("revision", Value::Int(frame));
                    n.set_property("renderer", Value::String(key.into()));
                } else {
                    n.set_property("render-extensions", Value::StringList(vec![key.to_owned()]));
                    n.set_property("render-extension-revision", Value::Int(frame));
                    n.set_property("camera-yaw", 0.0f64.into());
                    n.set_property("camera-pitch", 0.0f64.into());
                    n.set_property("camera-distance", 7.0f64.into());
                }
                window.children.push(n);
            }
            window
        };
        let first = renderer.snapshot(&build(1), 512, 160, 1., &Default::default())?;
        assert_eq!(player.simulated(), 3);
        assert_eq!(
            player.backend(),
            Some(if compute {
                Backend::Compute
            } else {
                Backend::Host
            })
        );
        let sample =
            |index: Option<u32>, tick: u64| -> Result<xrack::effects::SlotSample, String> {
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
                loop {
                    if let Some(s) = player.sample_slot(index)?
                        && s.tick == tick
                    {
                        assert_eq!(s.slot, index);
                        return Ok(s);
                    }
                    if std::time::Instant::now() >= deadline {
                        return Err("Inspector did not receive a new sample".into());
                    }
                    std::thread::yield_now();
                }
            };

        renderer.device.poll(w::PollType::wait_indefinitely())?;
        let stats = player.device_profile()?;
        assert_eq!((stats.requested, stats.simulated), (3, 3));
        assert!(stats.bytes.particles > 0 && stats.bytes.total() >= stats.bytes.particles);
        if stats.supported {
            assert!(stats.latest(xrack::effects::Interval::Draw).is_some());
            let sim = stats.latest(xrack::effects::Interval::Simulation);
            assert_eq!(sim.is_some(), compute);
            if let Some(v) = sim {
                assert_eq!((v.from, v.tick), (0, 3));
            }
            assert!(stats.samples.iter().all(|s| s.nanoseconds >= 0.));
            assert_eq!(
                stats.simulation.count + stats.draw.count,
                stats.samples.len() as u64
            );
            assert_eq!(stats.simulation.count, u64::from(compute));
            assert!(stats.draw.mean_ns().is_some_and(
                |v| v >= stats.draw.min_ns.unwrap() && v <= stats.draw.max_ns.unwrap()
            ));
        }
        player.profile(false);
        assert!(player.device_profile()?.samples.is_empty());
        let selected = sample(Some(0), 3)?;
        assert!(selected.particle.is_some_and(|p| p.alive()));
        assert_eq!(Some(selected.backend), player.backend());
        assert!(player.sample_slot(Some(u32::MAX)).is_err());
        let counters = sample(None, 3)?;
        assert_eq!(counters.stats, selected.stats);
        assert!(counters.particle.is_none());
        let events = player.poll()?;
        assert_eq!(events[2].tick.stats, selected.stats);
        assert_eq!(events.len(), 3);
        assert_eq!(events[0].tick.stats.born, 1);
        player.seek(24)?;
        let second = renderer.snapshot(&build(2), 512, 160, 1., &Default::default())?;
        assert_eq!(player.simulated(), 24);
        let later = sample(Some(0), 24)?;
        assert_ne!(selected.particle, later.particle);
        for x in [0, 256] {
            let count = (0..160)
                .flat_map(|y| ((512 * y + x) * 4..(512 * y + x + 256) * 4).step_by(4))
                .filter(|i| first.rgba[*i].abs_diff(second.rgba[*i]) > 4)
                .count();
            assert!(count > 6, "unchanged {key} view {x}: {count}");
        }
        player.seek(3)?;
        let repeated = renderer.snapshot(&build(3), 512, 160, 1., &Default::default())?;
        assert!(first.rgba == repeated.rgba);
        assert_eq!(sample(Some(0), 3)?.particle, selected.particle);
    }
    Ok(())
}

#[test]
fn skinned_sprites_masks_and_lights_match_picking_after_an_edit() -> Test {
    use std::sync::Arc;
    use xrack::effects::{
        Projection, Surface,
        art::{ArtRenderer, Artwork, Plane, Skinning},
    };
    use xrack::game::art2d::{
        Camera, Clip, Draw, Joint, Lamp, LampShape, Mesh, Occluder, Receiver, Skin, Transform,
    };
    let (d, q) = device()?;
    let mut art = Artwork::new([256., 160.]);
    art.lighting.ambient = [0.03; 3];
    for i in 0..24 {
        let mut lamp = Lamp::point([30., 64.], 106., [0.95, 0.15, 0.08]);
        lamp.mask = if i == 23 { 1 } else { 2 };
        lamp.softness = 1.;
        art.lighting.lights.push(lamp);
    }
    let mut polygon = Lamp::point([190., 80.], 80., [0.05, 0.9, 0.1]);
    polygon.shape = LampShape::Freeform(xrack::game::art2d::Contour {
        vertices: vec![[-45., -44.], [45., -44.], [0., 40.]],
    });
    art.lighting.lights.push(polygon);
    for i in 0..13 {
        let x = 80. + i as f32 * 2.;
        art.lighting.edges.push(Occluder::line([x, 0.], [x, 154.]));
    }
    art.baked = Some(
        art.lighting
            .bake(art.bounds, [64, 40], &[], 2, |at| Receiver {
                mask: 1,
                solid: at[0] == 80.,
                ..Default::default()
            })?,
    );
    let mut mask = Draw::new(1, Mesh::grid([232., 120.], [1, 1])?);
    mask.clip = Clip::Write(1);
    mask.key.plane = -1;
    mask.transform.offset = [12., 20.];
    let mut panel = Draw::new(2, Mesh::grid([256., 160.], [1, 1])?);
    panel.clip = Clip::Inside(1);
    panel.material.lights = 1;
    let mut doll = Draw::new(3, Mesh::grid([20., 22.], [6, 6])?);
    doll.transform.offset = [32., 40.];
    doll.clip = Clip::Inside(1);
    doll.material.lights = 0;
    doll.material.tint = [0., 0., 1., 1.];
    let skin = Skin::bind(
        doll.mesh.clone(),
        vec![Joint {
            name: "hat".into(),
            tip: [5., 0.],
            rest: Transform::default(),
            parent: None,
        }],
        0.2,
    )?;
    let pose = skin.pose(&[Transform::trs([88., -2.], 0., [1., 1.])])?;
    art.skins.insert(
        3,
        Skinning {
            rig: Arc::new(skin),
            pose,
            shapes: Default::default(),
        },
    );
    art.draws = vec![mask, panel, doll];
    let format = w::TextureFormat::Rgba8Unorm;
    let mut painter = ArtRenderer::new(&d);
    let draw =
        |paint: &mut ArtRenderer, art: &Artwork| -> Result<Vec<u8>, Box<dyn std::error::Error>> {
            let mut e = d.create_command_encoder(&Default::default());
            let t = target(&d, format, 1);
            let stats = paint.draw(
                &q,
                &mut e,
                art,
                Surface {
                    target: &t.create_view(&Default::default()),
                    size: [256, 160],
                    format,
                    depth: None,
                    scissor: None,
                    clear: true,
                },
                Projection::canvas(256., 160.),
                Plane::canvas(Camera::new([256., 160.]))?,
            )?;
            assert_eq!((stats.draws, stats.batches, stats.bone_matrices), (3, 2, 1));
            take(&d, &q, &t, e)
        };
    let image = draw(&mut painter, &art)?;
    let pixel = |x: usize, y: usize| image.as_chunks::<4>().0[y * 256 + x];
    assert_eq!(pixel(0, 0), [0; 4]);
    assert_eq!(pixel(125, 46), [0, 0, 255, 255]);
    assert_eq!(art.pick([125., 46.])?, Some(3));
    assert_eq!(art.pick([42., 50.])?, Some(2));
    assert!(pixel(37, 64)[0] > 156 && pixel(105, 64)[0] < 64 && pixel(190, 80)[1] > 140);
    art.lighting.edges.clear();
    let lit = draw(&mut painter, &art)?;
    assert!(lit[(64 * 256 + 93) * 4] > pixel(93, 64)[0] + 8);
    Ok(())
}

#[test]
fn fluid_matches_reference_in_both_dimensions_and_survives_zero_particles() -> Test {
    let (d, q) = device()?;
    for (space, emit, method) in [
        (Space::World, true, Advection::Euler),
        (Space::Canvas, true, Advection::Euler),
        (Space::Canvas, false, Advection::Euler),
        (Space::Canvas, true, Advection::Midpoint),
        (Space::World, true, Advection::MacCormack),
        (Space::Canvas, false, Advection::MacCormack),
    ] {
        let mut graph = hearth(space);
        let m = graph.medium.as_mut().unwrap();
        m.iterations = if emit { 9 } else { 10 };
        if method != Advection::Euler {
            m.transport = Transport {
                method,
                substeps: 2,
                viscosity: 0.005,
                diffusivity: 0.003,
                edge_loss: 1.7,
                expansion: 0.2,
            };
        }
        if !emit {
            graph.emitters.clear();
            m.emitters.clear();
        }
        graph.colliders.push(Collider::Sphere {
            center: [0.26, -0.78, 0.],
            radius: 0.21,
        });
        let program = graph.compile(Limits {
            volume_cells: 4096,
            ..Limits::desktop()
        })?;
        let mut reference = program.instance();
        let mut gpu = GpuSystem::new(&d, program.clone())?;
        let mut encoder = d.create_command_encoder(&Default::default());
        for i in 0..12 {
            if i == 3 {
                let puff = Injection {
                    center: [0., 0., 0.],
                    radius: 0.41,
                    density: 10.,
                    heat: 18.,
                    fuel: 6.,
                    acceleration: [1., 2., 0.],
                };
                reference.inject(puff)?;
                gpu.inject(puff)?;
            }
            if i == 5 {
                let control = [0.05, 0., 0., 0.5];
                reference.parameter("burner", control)?;
                gpu.parameter("burner", control)?;
            }
            reference.step();
            gpu.step(&mut encoder, &[])?;
        }
        let bytes = gpu.volume_buffer().ok_or("Missing volume")?;
        let target = d.create_buffer(&w::BufferDescriptor {
            label: None,
            size: bytes.size(),
            usage: w::BufferUsages::MAP_READ | w::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        encoder.copy_buffer_to_buffer(bytes, 0, &target, 0, bytes.size());
        let mut particles = gpu.snapshot(&mut encoder, true).on_submit(&encoder);
        q.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        target.slice(..).map_async(w::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        d.poll(w::PollType::wait_indefinitely())?;
        rx.recv()??;
        let read = target.slice(..).get_mapped_range()?;
        let cells = reference.flow().unwrap().voxels();
        let mut largest = 0f32;
        let mut total = 0f32;
        assert_eq!(read.len(), cells.len() * 32);
        for (raw, wanted) in read.as_chunks::<32>().0.iter().zip(cells) {
            let words = std::array::from_fn(|i| {
                u32::from_le_bytes(raw[4 * i..4 * i + 4].try_into().unwrap())
            });
            let actual = Voxel::from_words(words);
            for (a, b) in actual.words().into_iter().zip(wanted.words()) {
                let error = (f32::from_bits(a) - f32::from_bits(b)).abs();
                assert!(error.is_finite());
                largest = largest.max(error);
            }
            total += actual.density;
        }
        assert!(
            total > 1. && largest < 0.001,
            "{space:?} {emit} {method:?} {total} {largest}"
        );
        let capture = particles.poll()?.ok_or("Missing coupled particles")?;
        assert_eq!(capture.particles.len(), reference.particles().len());
        for (a, b) in capture.particles.iter().zip(reference.particles()) {
            assert_eq!(a.status, b.status);
            for (x, y) in a.velocity().into_iter().zip(b.velocity()) {
                assert!((x - y).abs() < 0.001);
            }
        }
    }
    Ok(())
}

#[test]
fn smoke_and_fire_integrate_in_canvas_and_spatial_depth() -> Test {
    use xrack::{
        effects::{Painter, Projection, Surface, Upload},
        renderer::SceneExtensionDepth,
    };
    let (d, q) = device()?;
    let mut painter = Painter::new(&d);
    let format = w::TextureFormat::Rgba8Unorm;
    let color = target(&d, format, 1);
    let color_view = color.create_view(&Default::default());
    for space in [Space::World, Space::Canvas] {
        let mut g = hearth(space);
        g.emitters.clear();
        g.medium.as_mut().unwrap().emitters.clear();
        g.parameters.insert("lantern".into(), [0., 0., 0., 1.]);
        let m = g.medium.as_mut().unwrap();
        m.lights.push(VolumeLight {
            position: [0., 0., 2.],
            direction: [0., 0., -1.],
            cone_degrees: 65.,
            range: 6.,
            color: [0.02, 0.7, 1.],
            intensity: 9.,
            driver: Some("lantern".into()),
            ..Default::default()
        });
        m.optics.thermal = 0.6;
        m.optics.backward = 0.16;
        m.optics.jitter = 0.4;
        m.optics.secondary = 0.5;
        let program = g.compile(Limits {
            volume_cells: 4096,
            ..Limits::desktop()
        })?;
        let mut cpu = program.instance();
        let mut gpu = GpuSystem::new(&d, program)?;
        let mut e = d.create_command_encoder(&Default::default());
        for _ in 0..18 {
            cpu.step();
            gpu.step(&mut e, &[])?;
        }
        q.submit([e.finish()]);
        let uploaded = Upload::new(&d, &cpu)?;
        let mut view = Projection::centered(space, 256., 160., 35.);
        if space == Space::World {
            view.clip[2] = [0., 0., 0.003, 0.5];
        }
        let mut render = |reference: bool,
                          samples: u32,
                          reverse: bool,
                          light: f32|
         -> Result<Vec<u8>, Box<dyn std::error::Error>> {
            let uniform = [0.25, -0.06, 0., light];
            cpu.parameter("lantern", uniform)?;
            gpu.parameter("lantern", uniform)?;
            let depth = (samples > 0).then(|| {
                target(&d, w::TextureFormat::Depth32Float, samples).create_view(&Default::default())
            });
            let mut e = d.create_command_encoder(&Default::default());
            if let Some(v) = &depth {
                drop(e.begin_render_pass(&w::RenderPassDescriptor {
                    depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment {
                        view: v,
                        depth_ops: Some(w::Operations {
                            load: w::LoadOp::Clear(if reverse { 0.93 } else { 0.07 }),
                            store: w::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    ..Default::default()
                }));
            }
            let surface = Surface {
                target: &color_view,
                format,
                size: [256, 160],
                scissor: None,
                clear: true,
                depth: depth.as_ref().map(|view| SceneExtensionDepth {
                    view,
                    format: w::TextureFormat::Depth32Float,
                    sample_count: samples,
                }),
            };
            let state = if reference {
                uploaded.streams(&cpu)
            } else {
                gpu.streams()
            };
            view.reverse_depth = reverse;
            assert_eq!(painter.draw(&mut e, state, surface, view)?, 1);
            take(&d, &q, &color, e)
        };
        let real = render(false, 0, false, 1.)?;
        let from_cpu = render(true, 0, false, 1.)?;
        let dark = render(false, 0, false, 0.)?;
        assert!(
            real.iter()
                .zip(&dark)
                .filter(|(a, b)| a.abs_diff(**b) > 2)
                .count()
                > 20
        );
        assert!(
            real.as_chunks::<4>()
                .0
                .iter()
                .zip(dark.as_chunks::<4>().0)
                .all(|(a, b)| a[3] == b[3])
        );
        assert!(
            real.as_chunks::<4>()
                .0
                .iter()
                .filter(|rgba| rgba[0] > 10 && rgba[3] > 8)
                .count()
                > 50
        );
        assert!(real.iter().zip(from_cpu).all(|(&a, b)| a.abs_diff(b) <= 4));
        for (n, reversed) in [(1, false), (4, true)] {
            assert!(render(false, n, reversed, 1.)?.iter().all(|v| *v == 0));
        }
    }
    Ok(())
}

#[test]
fn checkpoint_migrates_to_gpu_and_keeps_routing_and_entrainment() -> Test {
    let (d, q) = device()?;
    for effect in [showcase(Space::World), hearth(Space::Canvas)] {
        let program = effect.compile(Limits::desktop())?;
        let mut gpu = GpuSystem::new(&d, program.clone())?;
        let mut cpu = program.instance();
        for _ in 0..95 {
            if cpu.step().collisions != 0 {
                break;
            }
        }
        let mut encoder = d.create_command_encoder(&Default::default());
        let snapshot = Snapshot::decode(&program, &cpu.checkpoint()?.encode()?)?;
        gpu.restore(&mut encoder, &snapshot)?;
        for _ in 0..4 {
            gpu.step(&mut encoder, &[])?;
            cpu.step();
        }
        let mut pending = gpu.snapshot(&mut encoder, true).on_submit(&encoder);
        q.submit([encoder.finish()]);
        d.poll(w::PollType::wait_indefinitely())?;
        let capture = pending.poll()?.ok_or("Resume readback failed")?;
        assert_eq!(capture.tick.stats, cpu.stats());
        assert_eq!(gpu.tick(), cpu.tick());
        for (a, b) in capture.particles.iter().zip(cpu.particles()) {
            compare(a, b);
        }
        for (a, b) in capture.trails.iter().zip(cpu.history()) {
            assert!((a.width - b.width).abs() < 0.0001);
            for (x, y) in a.position.into_iter().zip(b.position) {
                assert!((x - y).abs() < 0.002);
            }
        }
    }
    Ok(())
}
#[test]
fn offline_sheet_bakes_linear_hdr_and_preserves_tick_spacing() -> Test {
    use xrack::{
        effects::{Assets, BakeSettings, Baker},
        game::art2d::Book,
    };
    let (d, q) = device()?;
    let mut baker = Baker::new(&d, &q, &Assets::default())?;
    let program = showcase(Space::World).compile(Limits::desktop())?;
    let mut inputs = vec![];
    let (book, atlas) = baker.flipbook(
        program,
        BakeSettings {
            size: [193, 123],
            frames: 6,
            start: 4,
            stride: 3,
            pixels_per_unit: 31.,
            ..Default::default()
        },
        |tick, _| {
            inputs.push(tick);
            Ok(())
        },
    )?;
    assert_eq!(inputs, (0..19).collect::<Vec<_>>());
    assert_eq!(book.exposures.len(), 6);
    assert_eq!(book.sample("default", 25).unwrap().0, 1);
    let data = book.encode()?;
    assert_eq!(Book::decode(&data)?, book);
    assert!(atlas.pages.iter().any(|p| {
        p.pixels
            .pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .any(|v| v[0] > 32 && v[3] > 25)
    }));
    Ok(())
}

#[test]
fn baked_billboard_uses_no_storage_buffers_and_rejects_stale_data() -> Test {
    use xrack::effects::{
        Assets, Backend, BakeSettings, Baker, Flipbook, Player, Preference, Projection, Surface,
    };
    use xrack::runtime::{Length, Node, Value};
    let (d, q) = device()?;
    let mut baker = Baker::new(&d, &q, &Assets::default())?;
    let graph = showcase(Space::World);
    let program = graph.compile(Limits::desktop())?;
    let (book, atlas) = baker.flipbook(
        program,
        BakeSettings {
            size: [160, 126],
            frames: 3,
            stride: 18,
            start: 3,
            pixels_per_unit: 27.,
            ..Default::default()
        },
        |_, _| Ok(()),
    )?;
    let mut flip = Flipbook::new(book, atlas)?;
    let mut changed = graph.clone();
    changed.seed += 1;
    assert!(flip.for_graph(&changed, &Assets::default()).is_err());
    flip.for_graph(&graph, &Assets::default())?;
    let instance = w::Instance::new(w::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter =
        pollster::block_on(xrack::renderer::GpuSelection::from_env()?.select(&instance, None))?;
    let (low, queue) = pollster::block_on(adapter.request_device(&w::DeviceDescriptor {
        required_limits: w::Limits::downlevel_webgl2_defaults(),
        ..Default::default()
    }))?;
    assert_eq!(low.limits().max_storage_buffers_per_shader_stage, 0);
    let format = w::TextureFormat::Rgba8Unorm;
    let image = target(&low, format, 1);
    let mut render = |tick| -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let mut e = low.create_command_encoder(&Default::default());
        flip.draw(
            &low,
            &queue,
            &mut e,
            Surface {
                target: &image.create_view(&Default::default()),
                format,
                clear: true,
                size: [256, 160],
                scissor: None,
                depth: None,
            },
            Projection::centered(Space::World, 256., 160., 36.),
            tick,
        )?;
        take(&low, &queue, &image, e)
    };
    let first = render(3)?;
    assert!(first.iter().any(|v| *v > 32));
    assert_ne!(first, render(39)?);
    assert_eq!(first, render(57)?);

    let mut renderer = pollster::block_on(xrack::renderer::Renderer::new(instance, None))?;
    let player = Player::new(graph, Assets::default(), Limits::mobile(false))?;
    player.install_flipbook(flip)?;
    player.configure_canvas(Some(36.));
    let key = "test/auto-baked";
    let _binding = player.register(key)?;
    let mut window = Node::new("Window", None);
    let mut n = Node::new("CustomRender", None);
    n.set_property("renderer", Value::String(key.into()));
    n.set_property("width", Length(256.).into());
    n.set_property("height", Length(160.).into());
    window.children.push(n);
    player.seek(21)?;
    let _ = renderer.snapshot(&window, 256, 160, 1., &Default::default())?;
    assert_eq!(player.backend(), Some(Backend::Flipbook));
    player.seek(1_000_000)?;
    window.children[0].set_property("revision", Value::Int(22));
    let _ = renderer.snapshot(&window, 256, 160, 1., &Default::default())?;
    assert_eq!(player.simulated(), 1_000_000);
    player.prefer(Preference::Flipbook)?;
    assert!(player.parameter("wind", [0.; 4]).is_err());
    player.prefer(Preference::Automatic)?;
    player.parameter("wind", [1., 0., 0., 0.])?;
    player.seek(1_000_003)?;
    // Reserve one feedback entry per requested live step. Inspection by
    // itself uses a single bounded slot and would drop two real frames.
    player.feedback(3);
    player.inspect(true);
    window.children[0].set_property("revision", Value::Int(24));
    let _ = renderer.snapshot(&window, 256, 160, 1., &Default::default())?;
    assert_eq!(player.backend(), Some(Backend::Host));
    let frames = player.poll()?;
    assert_eq!(
        frames.iter().map(|s| s.tick.index).collect::<Vec<_>>(),
        [1_000_000, 1_000_001, 1_000_002]
    );
    assert_eq!(player.simulated(), 1_000_003);
    assert!(frames.iter().any(|s| s.particles.iter().any(|p| p.alive())));
    assert_eq!(player.dropped_captures(), 0);
    player.feedback(1);
    player.seek(1_000_006)?;
    window.children[0].set_property("revision", Value::Int(25));
    let _ = renderer.snapshot(&window, 256, 160, 1., &Default::default())?;
    let limited = player.poll()?;
    assert_eq!(limited.len(), 1);
    assert_eq!(limited[0].tick.index, 1_000_003);
    assert_eq!(player.dropped_captures(), 2);
    player.feedback(12);
    player.inspect(true);
    player.inspect(false);
    player.seek(1_000_016)?;
    window.children[0].set_property("revision", Value::Int(26));
    let _ = renderer.snapshot(&window, 256, 160, 1., &Default::default())?;
    let business = player.poll()?;
    assert_eq!(business.len(), 10);
    assert!(business.iter().all(|r| r.particles.is_empty()));
    assert_eq!(player.dropped_captures(), 2);
    Ok(())
}

#[test]
fn dynamic_irradiance_updates_when_a_barrier_moves_or_a_sprite_is_masked() -> Test {
    use xrack::{
        effects::{
            Projection, Surface,
            art::{ArtRenderer, Artwork, Indirect, Plane},
        },
        game::art2d::*,
    };
    let (d, q) = device()?;
    let mut stage = Artwork::new([256., 160.]);
    stage.lighting.ambient = [0.13; 3];
    let floor = Draw::new(1, Mesh::grid([256., 160.], [1; 2])?);
    let mut panel = Draw::new(2, Mesh::grid([24., 100.], [1; 2])?);
    panel.transform.offset = [88., 30.];
    panel.material.emission = [2.3, 0.0, 0.];
    stage.draws = vec![floor, panel];
    let mut renderer = ArtRenderer::new(&d);
    let format = w::TextureFormat::Rgba8Unorm;
    let mut read = |stage: &Artwork| -> std::result::Result<[u8; 4], Box<dyn std::error::Error>> {
        let t = target(&d, format, 1);
        let mut encoder = d.create_command_encoder(&Default::default());
        let stats = renderer.draw(
            &q,
            &mut encoder,
            stage,
            Surface {
                target: &t.create_view(&Default::default()),
                size: [256, 160],
                format,
                depth: None,
                scissor: None,
                clear: true,
            },
            Projection::canvas(256., 160.),
            Plane::canvas(Camera::new([256., 160.]))?,
        )?;
        assert_eq!(
            stats.probes,
            if stage.indirect.is_some() && (stage.baked.is_none() || stage.live_weight > 0.) {
                640
            } else {
                0
            }
        );
        let pixels = take(&d, &q, &t, encoder)?;
        Ok(pixels.as_chunks::<4>().0[82 * 256 + 116])
    };
    let ambient = read(&stage)?;
    stage.indirect = Some(Indirect {
        size: [32, 20],
        bounces: 6,
        reflectance: 0.73,
        radius: 14.,
        occlusion: 0.89,
    });
    let reflected = read(&stage)?;
    assert!(
        reflected[0] > ambient[0].saturating_add(35)
            && reflected[0] > reflected[1].saturating_add(25),
        "{reflected:?} / {ambient:?}"
    );
    stage
        .lighting
        .edges
        .push(Occluder::line([112., 0.], [112., 160.]));
    let shadow = read(&stage)?;
    assert!(
        shadow[0] + 20 < reflected[0] && shadow[1] < reflected[1],
        "{shadow:?} / {reflected:?}"
    );
    stage.lighting.edges[0] = Occluder::line([212., 0.], [212., 160.]);
    let moved = read(&stage)?;
    assert!(moved[0].abs_diff(reflected[0]) < 3);
    stage.draws[1].clip = Clip::Inside(3);
    let masked = read(&stage)?;
    assert!(masked[0].abs_diff(masked[1]) < 2);
    stage.bake([32, 20], 6)?;
    let baked = read(&stage)?;
    assert!(baked[0].abs_diff(baked[1]) < 2);
    stage.draws[1].clip = Clip::None;
    stage.live_weight = 1.;
    let original = read(&stage)?;
    assert!(original[0].abs_diff(reflected[0]) < 3);
    // The first source clips even at half weight in the UNORM readback.
    // Keep every channel below saturation to check linear interpolation.
    stage.draws[1].material.emission = [0.32, 0., 0.];
    let live = read(&stage)?;
    stage.live_weight = 0.5;
    let halfway = read(&stage)?;
    assert!(
        live[0] < 255 && halfway[0] > baked[0] && halfway[0] < live[0],
        "{live:?} / {halfway:?} / {baked:?}"
    );
    for k in 0..3 {
        assert!(halfway[k].abs_diff(((u16::from(live[k]) + u16::from(baked[k])) / 2) as u8) <= 2);
    }
    Ok(())
}

#[test]
fn gameplay_to_gpu_to_ecs_round_trip_preserves_declared_values() -> Test {
    use std::time::Duration;
    use xrack::{
        effects::{Assets, Player},
        game::GameApp,
        runtime::{Length, Node, Value},
    };
    let mut graph = EffectGraph {
        channels: vec!["cast".into(), "hit".into(), "bad".into()],
        attributes: vec![
            "combo".into(),
            "enabled".into(),
            "offset".into(),
            "damage".into(),
        ],
        frequency: 60,
        event_capacity: 8,
        ..Default::default()
    };
    let schema: Channel = [
        ("combo".into(), FieldType::Integer),
        ("enabled".into(), FieldType::Flag),
        ("offset".into(), FieldType::Point),
    ]
    .into();
    for key in ["cast", "hit"] {
        graph.payloads.insert(key.into(), schema.clone());
    }
    graph
        .payloads
        .insert("bad".into(), [("damage".into(), FieldType::Integer)].into());
    let mut layer = Layer {
        rate: 0,
        capacity: 8,
        ..Default::default()
    };
    layer
        .spawn
        .push(Operation::Signal("hit".into()), [Input::scalar(1.)]);
    layer.spawn.push(
        Operation::Store(Attribute::Custom("damage".into())),
        [Input::scalar(1.75)],
    );
    layer
        .spawn
        .push(Operation::Signal("bad".into()), [Input::scalar(1.)]);
    graph.emitters.push(layer);
    let mut link = Link::new(None, Signal::Channel("cast".into()), "source", 1);
    link.inherit = schema.keys().cloned().collect();
    graph.links.push(link);
    let program = graph.compile(Limits::desktop())?;
    let payload: Payload = [
        ("combo".into(), Datum::Integer(436)),
        ("enabled".into(), Datum::Flag(true)),
        ("offset".into(), Datum::Point([1., 0.5, -2.])),
    ]
    .into();
    let message = Event::message(&program, "cast", [0.; 3], &payload)?;
    let mut host = program.instance();
    assert!(host.feed(message));
    assert_eq!(host.step().invalid, 1);
    let mut app = GameApp::new(Duration::from_secs_f64(1. / 60.))?;
    app.add_plugin(EffectPlugin)?;
    let player = Player::new(graph, Assets::default(), Limits::desktop())?;
    let mut malformed = message;
    malformed.particle.data[program.attribute("enabled").unwrap()][0] = 0.5;
    assert!(player.send(malformed).is_err());
    assert!(!host.feed(malformed));
    let id = Source(5);
    player.bind_bus(app.world.resource_mut::<Bus>().unwrap(), id, 4)?;
    player.configure_canvas(Some(30.));
    let _binding = player.register("test/feedback")?;
    app.world.send(EffectInput {
        target: id,
        event: message,
    });
    app.step()?;
    assert_eq!(
        player.exchange(app.world.resource_mut::<Bus>().unwrap(), id)?,
        0
    );
    player.seek(1)?;
    let mut window = Node::new("Window", None);
    let mut item = Node::new("CustomRender", None);
    item.set_property("renderer", Value::String("test/feedback".into()));
    item.set_property("width", Length(144.).into());
    item.set_property("height", Length(96.).into());
    window.children.push(item);
    let mut renderer = pollster::block_on(xrack::renderer::Renderer::new(
        w::Instance::new(w::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    renderer.snapshot(&window, 144, 96, 1., &Default::default())?;
    assert_eq!(
        player.exchange(app.world.resource_mut::<Bus>().unwrap(), id)?,
        1
    );
    app.step()?;
    let output = app.world.current_events::<EffectOutput>();
    assert_eq!(output.len(), 1);
    assert_eq!((output[0].source, output[0].tick), (id, 0));
    assert_eq!(output[0].event.payload(&program, "hit")?, payload);
    assert_eq!(output[0].event.signals(), host.events()[0].signals());
    assert!(output[0].event.payload(&program, "bad").is_err());
    assert_eq!(
        player.exchange(app.world.resource_mut::<Bus>().unwrap(), id)?,
        0
    );
    Ok(())
}

#[test]
fn scene_extension_follows_replaced_models_and_emits_contacts_against_a_rotated_wall() -> Test {
    use xrack::effects::{Assets, Player};
    use xrack::runtime::{
        Color, Length, Node, RecordList, RecordValue, Value, scene3d::record_objects,
    };
    let mut graph = EffectGraph {
        frequency: 60,
        ..Default::default()
    };
    graph.emitters.push(Layer {
        name: "bullet".into(),
        rate: 60,
        capacity: 8,
        position: [-2., 0., 0.],
        velocity: [240., 0., 0.],
        collision: Some(Collision {
            radius: 0.05,
            kill: true,
            ..Default::default()
        }),
        ..Default::default()
    });
    let body = |x: f64| {
        RecordValue::new(
            "Wall",
            [
                ("id", Value::String("wall".into())),
                ("mesh", Value::String("primitive:box".into())),
                ("x", Value::Float(x)),
                ("y", Value::Float(0.)),
                ("z", Value::Float(0.)),
                ("scale-x", Value::Float(0.2)),
                ("scale-y", Value::Float(2.)),
                ("scale-z", Value::Float(2.)),
                ("yaw", Value::Float(0.)),
                ("pitch", Value::Float(0.)),
                ("roll", Value::Float(45.)),
                ("color", Value::Color(Color(0xffffffff))),
                ("collidable", Value::Bool(true)),
            ]
            .into_iter()
            .map(|(key, v)| (key.to_owned(), v))
            .collect(),
        )
    };
    let player = Player::new(graph, Assets::default(), Limits::desktop())?;
    player.inspect(true);
    player.follow_scene(Some(SceneSelection::default()), None)?;
    let key = "test/posed-surfaces";
    let _registration = player.register(key)?;
    let mut renderer = pollster::block_on(xrack::renderer::Renderer::new(
        w::Instance::new(w::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    for (tick, x, want) in [(1, 8., 0), (2, 0., 1), (3, -9., 0)] {
        let mut view = Node::new("SceneView3D", None);
        let model = record_objects(&RecordList::new("Wall", vec![body(x)]), |_| None, |_| None);
        assert_eq!(model.collision_geometry().objects().len(), 1);
        view.set_property("model", Value::SceneObjects(model));
        view.set_property("width", Length(128.).into());
        view.set_property("height", Length(112.).into());
        view.set_property("render-extensions", Value::StringList(vec![key.to_owned()]));
        view.set_property("render-extension-revision", Value::Int(tick));
        let mut window = Node::new("Window", None);
        window.children.push(view);
        player.seek(tick as u64)?;
        renderer.snapshot(&window, 128, 112, 1., &Default::default())?;
        let captured = player.poll()?;
        assert_eq!(captured.len(), 1);
        assert_eq!(captured[0].tick.stats.collisions, want);
        if want == 1 {
            let impact = captured[0]
                .tick
                .events
                .iter()
                .find(|e| e.signals() & IMPACT != 0)
                .unwrap();
            assert!(impact.particle.data[HIT][0] < -0.6);
            assert!(impact.particle.data[HIT][1].abs() > 0.6);
        }
    }
    Ok(())
}

#[test]
fn srgb_pages_light_in_linear_space_and_round_trip_to_custom_render() -> Test {
    use xrack::{
        effects::{
            Projection, Surface,
            art::{ArtRenderer, Artwork, Plane, Stage},
        },
        game::art2d::{Camera, Draw, Image, Mesh},
        runtime::{Length, Node, Value},
    };
    let (device, queue) = device()?;
    let size = [256., 160.];
    let camera = Camera::new(size);
    let mut art = Artwork::new(size);
    let mut panel = Draw::new(1, Mesh::grid(size, [1, 1])?);
    panel.material.sheet = Some(0);
    panel.material.lights = 0;
    art.draws.push(panel);
    let rgb = [128u8, 64, 192, 255];
    art.textures.push(Image::new([1; 2], rgb.to_vec())?);
    let mut painter = ArtRenderer::new(&device);
    let format = w::TextureFormat::Rgba8Unorm;
    let t = target(&device, format, 1);
    let mut encoder = device.create_command_encoder(&Default::default());
    painter.draw(
        &queue,
        &mut encoder,
        &art,
        Surface {
            target: &t.create_view(&Default::default()),
            size: [256, 160],
            format,
            depth: None,
            scissor: None,
            clear: true,
        },
        Projection::canvas(size[0], size[1]),
        Plane::canvas(camera)?,
    )?;
    let linear = take(&device, &queue, &t, encoder)?;
    let value = linear.as_chunks::<4>().0[256 * 80 + 128];
    assert!(
        value
            .into_iter()
            .zip([55, 13, 134, 255])
            .all(|(a, b)| a.abs_diff(b) <= 1),
        "{value:?}"
    );

    let mut renderer = pollster::block_on(xrack::renderer::Renderer::new(
        w::Instance::new(w::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let stage = std::rc::Rc::new(std::cell::RefCell::new(Stage::new(art, camera)));
    let key = "test/color-transfer";
    let _binding = Stage::register(key, stage)?;
    let mut item = Node::new("CustomRender", None);
    item.set_property("renderer", Value::String(key.into()));
    item.set_property("width", Length(256.).into());
    item.set_property("height", Length(160.).into());
    let mut window = Node::new("Window", None);
    window.children.push(item);
    let frame = renderer.snapshot(&window, 256, 160, 1., &Default::default())?;
    let value = frame.rgba.as_chunks::<4>().0[256 * 80 + 128];
    assert!(
        value.into_iter().zip(rgb).all(|(a, b)| a.abs_diff(b) <= 1),
        "{value:?}"
    );
    Ok(())
}

#[test]
fn dormant_views_rejoin_at_absolute_time_without_forwarding_historical_bursts() -> Test {
    use xrack::{
        effects::{Assets, Backend, Player},
        runtime::{Length, Node, Value},
    };
    let instance = w::Instance::new(w::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter =
        pollster::block_on(xrack::renderer::GpuSelection::from_env()?.select(&instance, None))?;
    let (render_only, _) = pollster::block_on(adapter.request_device(&w::DeviceDescriptor {
        required_limits: w::Limits {
            max_compute_workgroups_per_dimension: 0,
            ..w::Limits::downlevel_defaults()
        },
        ..Default::default()
    }))?;
    let limits = xrack::effects::device_limits(&render_only, Limits::desktop());
    assert!(!limits.compute && limits.particles > 0 && limits.volume_cells > 0);
    let mut renderer = pollster::block_on(xrack::renderer::Renderer::new(instance, None))?;
    for compute in [false, true] {
        let effect = EffectGraph {
            frequency: 60,
            emitters: vec![
                Layer {
                    name: "old".into(),
                    capacity: 4,
                    burst: 2,
                    rate: 0,
                    lifetime: 10.,
                    ..Default::default()
                },
                Layer {
                    name: "scheduled".into(),
                    capacity: 4,
                    burst: 3,
                    delay: 1_000_000,
                    rate: 0,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let player = Player::new(
            effect,
            Assets::default(),
            Limits {
                compute,
                ..Limits::desktop()
            },
        )?;
        let key = if compute {
            "test/deferred-gpu"
        } else {
            "test/deferred-cpu"
        };
        let _handle = player.register(key)?;
        let render = |i| {
            let mut window = Node::new("Window", None);
            let mut n = Node::new("CustomRender", None);
            n.set_property("renderer", Value::String(key.into()));
            n.set_property("width", Length(128.).into());
            n.set_property("height", Length(80.).into());
            n.set_property("revision", Value::Int(i));
            window.children.push(n);
            window
        };
        let hidden = Some(Allowance {
            representation: Representation::Hidden,
            slots: 0,
        });
        assert!(player.seek(1_000_000).is_err());
        player.apply_budget(hidden)?;
        player.seek(1_000_000)?;
        let _ = renderer.snapshot(&render(0), 128, 80, 1., &Default::default())?;
        assert_eq!(player.backend(), Some(Backend::Hidden));
        assert_eq!(player.simulated(), 1_000_000);
        player.compact();
        player.apply_budget(None)?;
        player.feedback(4);
        player.inspect(true);
        assert!(player.apply_budget(hidden).is_err());
        player.seek(1_000_001)?;
        let _ = renderer.snapshot(&render(1), 128, 80, 1., &Default::default())?;
        let frames = player.poll()?;
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].tick.index, 1_000_000);
        assert_eq!(frames[0].tick.stats.born, 3);
        assert_eq!(frames[0].particles.iter().filter(|p| p.alive()).count(), 3);
        assert_eq!(player.dropped_captures(), 0);
        assert!(player.seek(2_000_000).is_err());
    }
    Ok(())
}

#[test]
fn baked_outputs_follow_the_selected_picture_pixels_mesh_and_normals() -> Test {
    use xrack::effects::{Assets, BakeSettings, Baker, Flipbook, Picture, Player, Vertex};
    let graph = EffectGraph {
        emitters: vec![Layer {
            burst: 1,
            rate: 0,
            capacity: 8,
            outputs: vec![
                Output::Sprite {
                    sheet: Some(Sheet {
                        image: "foam".into(),
                        columns: 1,
                        rows: 1,
                        fps: 1.,
                    }),
                    additive: false,
                },
                Output::Mesh {
                    asset: "shard".into(),
                },
            ],
            ..Default::default()
        }],
        ..Default::default()
    };
    let program = graph.compile(Limits::desktop())?;
    let mut assets = Assets::default();
    assets.sheets.insert(
        "foam".into(),
        Picture {
            size: [2, 2],
            rgba: vec![255; 16].into(),
        },
    );
    assets.meshes.insert(
        "shard".into(),
        [[-1., 0., 0.], [0., 1., 0.], [1., 0., 0.]]
            .map(|position| Vertex {
                position,
                normal: [0., 0., 1.],
                uv: [0.; 2],
            })
            .to_vec(),
    );
    let (d, q) = device()?;
    let mut baker = Baker::new(&d, &q, &assets)?;
    let (book, atlas) = baker.flipbook(
        program,
        BakeSettings {
            size: [64, 48],
            frames: 2,
            start: 1,
            stride: 1,
            ..Default::default()
        },
        |_, _| Ok(()),
    )?;
    let flip = Flipbook::new(book, atlas)?;
    flip.for_graph(&graph, &assets)?;
    let mut changed = assets.clone();
    changed.sheets.insert(
        "unrelated".into(),
        Picture {
            size: [1, 1],
            rgba: vec![40; 4].into(),
        },
    );
    flip.for_graph(&graph, &changed)?;
    changed.meshes.get_mut("shard").unwrap()[2].normal = [0., 1., 0.];
    assert!(flip.for_graph(&graph, &changed).is_err());
    let mut replaced = assets.clone();
    std::sync::Arc::make_mut(&mut replaced.sheets.get_mut("foam").unwrap().rgba)[0] = 56;
    assert!(flip.for_graph(&graph, &replaced).is_err());
    assert!(flip.for_graph(&graph, &Assets::default()).is_err());
    let player = Player::new(graph, replaced, Limits::desktop())?;
    assert!(player.install_flipbook(flip).is_err());
    Ok(())
}

#[test]
fn skeletal_tangent_space_matches_object_rotation_in_bake_and_pixels() -> Test {
    use xrack::effects::{
        Projection, Surface,
        art::{ArtRenderer, Artwork, Plane, Skinning},
    };
    use xrack::game::art2d::{Camera, Draw, Image, Joint, Lamp, LampShape, Mesh, Skin, Transform};

    let mut lit = Vec::new();
    let (d, q) = device()?;
    let mut paint = ArtRenderer::new(&d);
    let format = w::TextureFormat::Rgba8Unorm;
    let slice = [128., 80.];
    let mut mesh = Mesh::grid([40., 40.], [1, 1])?;
    for v in &mut mesh.points {
        v[0] -= 20.;
        v[1] -= 20.;
    }
    let mut surface = Image::blank([1, 1])?;
    surface.put([0, 0], [218, 128, 218, 255]);
    let mut light = Lamp::point(slice, 150., [1.; 3]);
    light.shape = LampShape::Sun {
        direction: [1., 0., 0.001],
    };
    light.shadows = false;
    let mut masks = Vec::new();
    for mode in 0..3 {
        let mut item = Draw::new(1, mesh.clone());
        let mut art = Artwork::new([256., 160.]);
        art.lighting.ambient = [0.; 3];
        art.lighting.lights.push(light.clone());
        art.textures.push(surface.clone());
        item.material.normals = Some(0);
        item.transform = Transform::trs(
            slice,
            if mode == 1 {
                std::f32::consts::FRAC_PI_2
            } else {
                0.
            },
            [1.; 2],
        );
        if mode == 2 {
            let skin = Skin::bind(
                mesh.clone(),
                vec![Joint {
                    name: "root".into(),
                    parent: None,
                    rest: Transform::default(),
                    tip: [2., 0.],
                }],
                1.,
            )?;
            let pose = skin.pose(&[Transform::trs(
                [0.; 2],
                std::f32::consts::FRAC_PI_2,
                [1.; 2],
            )])?;
            art.skins.insert(
                1,
                Skinning {
                    rig: std::sync::Arc::new(skin),
                    pose,
                    shapes: Default::default(),
                },
            );
        }
        art.draws.push(item);
        let mut e = d.create_command_encoder(&Default::default());
        let t = target(&d, format, 1);
        paint.draw(
            &q,
            &mut e,
            &art,
            Surface {
                target: &t.create_view(&Default::default()),
                size: [256, 160],
                format,
                depth: None,
                scissor: None,
                clear: true,
            },
            Projection::canvas(256., 160.),
            Plane::canvas(Camera::new([256., 160.]))?,
        )?;
        let rgb = take(&d, &q, &t, e)?;
        masks.push(rgb.chunks_exact(4).map(|v| v[3]).collect::<Vec<_>>());
        art.bake([32, 20], 1)?;
        lit.push((
            rgb[(256 * 80 + 128) * 4],
            art.baked.as_ref().unwrap().direct[10 * 32 + 16][0],
        ));
    }
    assert_eq!(masks[1], masks[2]);
    assert!(lit[0].0 > 150 && lit[1].0 < 4);
    assert_eq!(lit[1].0, lit[2].0);
    assert!((lit[1].1 - lit[2].1).abs() < 0.0001);
    Ok(())
}
#[test]
fn alpha_sculpt_keeps_shared_edges_closed_and_pickable() -> Test {
    use xrack::effects::{
        Projection, Surface,
        art::{ArtRenderer, Artwork, Plane, Skinning},
    };
    use xrack::game::art2d::{Camera, Draw, Image, Joint, Mesh, Skin, Transform};

    let (d, q) = device()?;
    let mut paint = ArtRenderer::new(&d);
    let format = w::TextureFormat::Rgba8Unorm;
    let mut im = Image::blank([40, 20])?;
    for y in 0..20 {
        for x in 0..40 {
            if y < 10 || x < 20 {
                im.put([x, y], [255; 4]);
            }
        }
    }
    let mesh = Mesh::from_alpha(&im, 0)?;
    let mut skin = Skin::bind(
        mesh.clone(),
        vec![Joint {
            name: "root".into(),
            parent: None,
            rest: Transform::default(),
            tip: [2., 0.],
        }],
        1.,
    )?;
    let n = skin.sculpt("flex", [20., 10.], 8., [0., 5.])?;
    assert!(n > 0);
    let pose = skin.pose(&skin.rest())?;
    for blend in [0.0, 1.0] {
        let mut item = Draw::new(1, mesh.clone());
        let mut art = Artwork::new([256., 160.]);
        art.textures.push(im.clone());
        item.material.sheet = Some(0);
        art.skins.insert(
            1,
            Skinning {
                rig: std::sync::Arc::new(skin.clone()),
                pose: pose.clone(),
                shapes: [("flex".into(), blend)].into_iter().collect(),
            },
        );
        art.draws.push(item);
        let mut e = d.create_command_encoder(&Default::default());
        let t = target(&d, format, 1);
        paint.draw(
            &q,
            &mut e,
            &art,
            Surface {
                target: &t.create_view(&Default::default()),
                size: [256, 160],
                format,
                depth: None,
                scissor: None,
                clear: true,
            },
            Projection::canvas(256., 160.),
            Plane::canvas(Camera::new([256., 160.]))?,
        )?;
        let rgb = take(&d, &q, &t, e)?;
        let alpha = |y: usize| rgb[(256 * y + 10) * 4 + 3];
        let col = (7..18).map(alpha).collect::<Vec<_>>();
        assert!(col.iter().all(|a| *a == 255), "{col:?}");
        assert_eq!(art.pick([10.5, 11.5])?, Some(1));
    }
    Ok(())
}

#[test]
fn art_stack_preserves_screen_overlay_and_stencil_across_receiver_passes() -> Test {
    use xrack::{
        effects::{
            Projection, Surface,
            art::{ArtRenderer, Artwork, Indirect, Plane},
        },
        game::art2d::*,
    };
    let (d, q) = device()?;
    let mut paint = ArtRenderer::new(&d);
    let format = w::TextureFormat::Rgba8Unorm;
    let mut stage = Artwork::new([256., 160.]);
    let mut mask = Draw::new(10, Mesh::grid([100., 160.], [1, 1])?);
    mask.clip = Clip::Write(8);
    let mut back = Draw::new(1, Mesh::grid([200., 160.], [1, 1])?);
    back.material.tint = [1., 0., 0., 1.];
    back.material.lights = 0;
    let mut top = back.clone();
    top.id = 2;
    top.clip = Clip::Inside(8);
    top.material.tint = [0., 0., 1., 1.];
    stage.draws = vec![mask, back, top];
    for mode in [
        Blend::Alpha,
        Blend::Multiply,
        Blend::Screen,
        Blend::Overlay,
        Blend::Difference,
        Blend::LinearDodge,
        Blend::Darken,
        Blend::Lighten,
        Blend::Subtract,
    ] {
        stage.draws[2].material.blend = mode;
        stage.indirect = Some(Indirect {
            size: [24, 16],
            ..Default::default()
        });
        let t = target(&d, format, 1);
        let mut enc = d.create_command_encoder(&Default::default());
        paint.draw(
            &q,
            &mut enc,
            &stage,
            Surface {
                target: &t.create_view(&Default::default()),
                size: [256, 160],
                format,
                depth: None,
                scissor: None,
                clear: true,
            },
            Projection::canvas(256., 160.),
            Plane::canvas(Camera::new([256., 160.]))?,
        )?;
        let rgb = take(&d, &q, &t, enc)?;
        let pixel = |x: usize| rgb.as_chunks::<4>().0[256 * 60 + x];
        assert_eq!(pixel(152), [255, 0, 0, 255]);
        assert_eq!(pixel(213), [0; 4]);
        let color = match mode {
            Blend::Alpha => [0, 0, 255, 255],
            Blend::Darken | Blend::Multiply => [0, 0, 0, 255],
            Blend::Overlay | Blend::Subtract => [255, 0, 0, 255],
            _ => [255, 0, 255, 255],
        };
        assert_eq!(pixel(48), color, "mode {mode:?}");
    }
    Ok(())
}

#[test]
fn emission_relief_and_dynamic_silhouettes_share_the_pose() -> Test {
    use xrack::{
        effects::{
            Projection, Surface,
            art::{ArtRenderer, Artwork, Plane, Skinning},
        },
        game::art2d::*,
    };
    let (d, q) = device()?;
    let mut stage = Artwork::new([256., 160.]);
    stage.lighting.ambient = [0.; 3];
    let mesh = Mesh::grid([64., 64.], [1; 2])?;
    let mut panel = Draw::new(1, mesh.clone());
    panel.material.glow = Some(0);
    panel.material.emission = [1.; 3];
    panel.material.surface = Some(1);
    panel.material.relief = [2., 0.];
    panel.material.cast = 2;
    let mut emit = Image::blank([2, 1])?;
    emit.put([0, 0], [255, 0, 0, 255]);
    emit.put([1, 0], [0, 255, 0, 255]);
    stage.textures.push(emit);
    stage
        .textures
        .push(Image::new([2, 1], [255, 120, 32, 255].repeat(2))?);
    stage.draws.push(panel);
    let actor = Skin::bind(
        mesh,
        vec![Joint {
            name: "root".into(),
            parent: None,
            rest: Transform::default(),
            tip: [3., 0.],
        }],
        0.5,
    )?;
    let pose = actor.pose(&[Transform::trs([32., 0.], 0., [1.; 2])])?;
    stage.skins.insert(
        1,
        Skinning {
            rig: std::sync::Arc::new(actor),
            pose,
            shapes: Default::default(),
        },
    );
    let edges = stage.lighting_for_pose()?;
    assert_eq!(edges.edges.len(), 4);
    assert!(edges.edges.iter().all(|s| s.a[0] >= 32. && s.mask == 2));
    assert!(stage.lighting.edges.is_empty());
    let mut painter = ArtRenderer::new(&d);
    let format = w::TextureFormat::Rgba8Unorm;
    let t = target(&d, format, 1);
    let mut enc = d.create_command_encoder(&Default::default());
    painter.draw(
        &q,
        &mut enc,
        &stage,
        Surface {
            target: &t.create_view(&Default::default()),
            size: [256, 160],
            format,
            depth: None,
            scissor: None,
            clear: true,
        },
        Projection::canvas(256., 160.),
        Plane::canvas(Camera::new([256., 160.]))?,
    )?;
    let rgb = take(&d, &q, &t, enc)?;
    assert_eq!(rgb.as_chunks::<4>().0[256 * 20 + 43], [0, 255, 0, 255]);
    assert_eq!(stage.pick([43., 20.])?, Some(1));
    Ok(())
}

#[test]
fn typed_kernels_matrix_sampler_and_ordered_passes_match_device() -> Test {
    let mut g = EffectGraph::default();
    g.types.insert("power".into(), FieldType::Integer);
    g.parameters.insert("power".into(), [2., 0., 0., 0.]);
    g.kernels.insert(
        "tint".into(),
        Kernel {
            inputs: vec![FieldType::Vector, FieldType::Integer],
            output: FieldType::Vector,
            expression: "a b * 0.1 + square sat".into(),
        },
    );
    g.tables.insert(
        "palette".into(),
        Table::Texture {
            size: [2, 1],
            pixels: vec![[0.; 4], [0.1, 0.2, 0.3, 0.4]],
        },
    );
    g.tables.insert(
        "gain".into(),
        Table::Matrix([
            [0., 1., 0., 0.],
            [1., 0., 0., 0.],
            [0., 0., 1., 0.],
            [0., 0., 0., 1.],
        ]),
    );
    g.tables
        .insert("row".into(), Table::Buffer(vec![[0.06; 4], [0.19; 4]]));
    let mut a = Graph::default();
    let p = a.push(Operation::Lookup("palette".into()), [Input::scalar(0.8)]);
    let q = a.push(Operation::Lookup("gain".into()), [Input::Socket(p)]);
    let r = a.push(
        Operation::Kernel {
            function: "tint".into(),
            sockets: 2,
        },
        [Input::Socket(q), Input::Parameter("power".into())],
    );
    a.push(Operation::Store(Attribute::Color), [Input::Socket(r)]);
    g.subgraphs.insert("first".into(), a);
    let mut b = Graph::default();
    let r = b.push(Operation::Lookup("row".into()), [Input::Iteration]);
    let sum = b.push(
        Operation::Add,
        [Input::Socket(r), Input::Attribute(Attribute::Color)],
    );
    b.push(Operation::Store(Attribute::Color), [Input::Socket(sum)]);
    g.subgraphs.insert("add".into(), b);
    let pass = |group: &str, dependencies: Vec<String>, iterations| SimulationPass {
        group: group.into(),
        name: group.into(),
        after: Stage::Spawn,
        dependencies,
        iterations,
    };
    g.emitters.push(Layer {
        rate: 0,
        burst: 2,
        passes: vec![
            pass("add", vec!["first".into()], 2),
            pass("first", vec![], 1),
        ],
        ..Default::default()
    });
    let p = g.compile(Limits::desktop())?;
    let mut state = p.instance();
    assert!(state.parameter("power", [2.5; 4]).is_err());
    state.step();
    assert!((state.particles()[0].data[COLOR][0] - 0.50).abs() < 1e-5);
    run(g, 3)
}

#[test]
fn scene_director_collects_live_and_hidden_views_without_duplicate_sources() -> Test {
    use xrack::effects::{Assets, Director, Player};
    let g = showcase(Space::Canvas);
    let p = Player::new(g.clone(), Assets::default(), Limits::desktop())?;
    let other = Player::new(g, Assets::default(), Limits::desktop())?;
    let mut bus = Bus::default();
    let mut director = Director::new(Governor::new(10, 256, 10.)?);
    director.attach(Source(1), "Hit sparks", p.clone(), Some(&mut bus))?;
    assert!(director.attach(Source(2), "Copy", p, None).is_err());
    director.attach(Source(3), "Mist", other, None)?;
    director.visibility(Source(3), 1, 0.1, 30., false)?;
    let a = director.frame(&mut bus, None)?;
    assert!(a.excess[0] > 0);
    assert_eq!(a.choices[&Source(1)].representation, Representation::Live);
    assert_eq!(a.choices[&Source(3)].representation, Representation::Hidden);
    director.detach(Source(1), &mut bus);
    director.frame(&mut bus, None)?;
    assert!(director.find("sparks", 0).is_empty());
    assert_eq!(director.find("SPARKS", 1).len(), 1);
    bus.spatial.declare("flame", Default::default(), 30.)?;
    bus.spatial.publish(
        "flame",
        vec![Message {
            point: [10.; 3],
            values: Default::default(),
        }],
    )?;
    assert!(director.frame(&mut bus, Some(f32::NAN)).is_err());
    assert_eq!(bus.spatial.pending(), 1);
    director.history_limit = 2;
    director.frame(&mut bus, Some(8.5))?;
    let pinned = director.capture(0).ok_or("No capture")?.clone();
    assert_eq!(pinned.serial, 3);
    assert_eq!(pinned.delivery.messages, 1);
    assert_eq!(pinned.elapsed_ms, Some(8.5));
    assert!(director.capture(2).is_none());
    bus.advance(0.)?;
    assert_eq!(bus.spatial.last, pinned.delivery);
    director.frame(&mut bus, None)?;
    assert_eq!(director.capture(0).unwrap().delivery, Delivery::default());
    director.clear_history();
    assert_eq!(pinned.rows[0].name, "Mist");
    assert!(director.rows(0).is_empty());
    Ok(())
}

#[test]
fn particle_shading_uses_warp_tint_and_dissolve_in_order() -> Test {
    use xrack::effects::{Painter, Projection, Surface, Upload};
    let (d, q) = device()?;
    let format = w::TextureFormat::Rgba8Unorm;
    let mut paint = Painter::new(&d);
    let mut check = |threshold: f32| -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let g = EffectGraph {
            space: Space::Canvas,
            emitters: vec![Layer {
                rate: 0,
                burst: 1,
                size: 84.,
                position: [128., 80., 0.],
                lifetime: 2.,
                shading: vec![
                    Paint::Warp {
                        amplitude: 0.1,
                        frequency: 8.,
                        speed: 2.,
                    },
                    Paint::Dissolve {
                        threshold,
                        age: 0.,
                        frequency: 12.,
                        feather: 0.01,
                        edge: [0.; 3],
                    },
                    Paint::Tint([0.2, 0.8, 0.4, 1.]),
                    Paint::Rim {
                        width: 0.1,
                        color: [1.; 4],
                    },
                ],
                ..Default::default()
            }],
            ..Default::default()
        };
        let program = g.compile(Limits::desktop())?;
        let mut state = program.instance();
        state.step();
        let source = Upload::new(&d, &state)?;
        let mut e = d.create_command_encoder(&Default::default());
        let t = target(&d, format, 1);
        paint.draw(
            &mut e,
            source.streams(&state),
            Surface {
                target: &t.create_view(&Default::default()),
                size: [256, 160],
                format,
                depth: None,
                scissor: None,
                clear: true,
            },
            Projection::canvas(256., 160.),
        )?;
        take(&d, &q, &t, e)
    };
    let n = |v: &[u8]| v.chunks_exact(4).filter(|p| p[3] > 0).count();
    let whole = check(-1.)?;
    let partial = check(0.5)?;
    let empty = check(2.)?;
    assert!(n(&whole) > n(&partial) && n(&partial) > 0 && n(&empty) == 0);
    assert!(whole.chunks_exact(4).any(|v| v[1] > v[0] && v[1] > 100));
    Ok(())
}

#[test]
fn water_reads_the_frozen_backdrop_before_the_new_surface() -> Test {
    use xrack::{
        effects::{
            Projection, Surface,
            art::{ArtRenderer, Artwork, Indirect, Plane},
        },
        game::art2d::*,
    };
    let (d, q) = device()?;
    let mut paint = ArtRenderer::new(&d);
    let mut stage = Artwork::new([256., 160.]);
    let mut sky = Draw::new(1, Mesh::grid([256., 80.], [1; 2])?);
    sky.material.tint = [1., 0., 0., 1.];
    sky.material.lights = 0;
    let mut floor = sky.clone();
    floor.id = 2;
    floor.material.tint = [0., 0., 1., 1.];
    floor.transform.offset = [0., 80.];
    let mut water = floor.clone();
    water.id = 3;
    water.material.tint = [0., 0.85, 0., 1.];
    water.material.blend = Blend::Water;
    water.material.water = WaterSurface {
        level: 80.,
        transmit: 0.3,
        reflect: 0.5,
        amplitude: 0.,
        wavelength: 150.,
        phase: 0.,
    };
    stage.draws = vec![sky, floor, water];
    let format = w::TextureFormat::Rgba8Unorm;
    for live in [false, true] {
        stage.indirect = live.then(Indirect::default);
        let t = target(&d, format, 1);
        let mut enc = d.create_command_encoder(&Default::default());
        paint.draw(
            &q,
            &mut enc,
            &stage,
            Surface {
                target: &t.create_view(&Default::default()),
                size: [256, 160],
                format,
                depth: None,
                scissor: None,
                clear: true,
            },
            Projection::canvas(256., 160.),
            Plane::canvas(Camera::new([256., 160.]))?,
        )?;
        let rgba = take(&d, &q, &t, enc)?;
        let pixel = |y: usize| rgba.as_chunks::<4>().0[y * 256 + 64];
        assert_eq!(pixel(31), [255, 0, 0, 255]);
        let [r, g, b, a] = pixel(96);
        assert!(r > 105 && g > 33 && b > 64 && a == 255, "{r}/{g}/{b}/{a}");
    }
    Ok(())
}

#[test]
fn centered_bakes_match_the_authored_vertical_axis() -> Test {
    use xrack::effects::{Assets, BakeSettings, Baker};
    let (d, q) = device()?;
    let mut baker = Baker::new(&d, &q, &Assets::default())?;
    for (space, expected) in [(Space::Canvas, 76.), (Space::World, 28.)] {
        let layer = Layer {
            name: "Axis".into(),
            capacity: 1,
            rate: 0,
            burst: 1,
            lifetime: 2.,
            position: [9., 12., 0.],
            velocity: [0.; 3],
            gravity: [0.; 3],
            spread: [0.; 3],
            size: 5.,
            outputs: vec![Output::Sprite {
                sheet: None,
                additive: false,
            }],
            ..Default::default()
        };
        let g = EffectGraph {
            space,
            emitters: vec![layer],
            ..Default::default()
        };
        let (book, _) = baker.flipbook(
            g.compile(Limits::desktop())?,
            BakeSettings {
                size: [128, 104],
                frames: 1,
                start: 1,
                stride: 1,
                pixels_per_unit: 2.,
                ..Default::default()
            },
            |_, _| Ok(()),
        )?;
        let f = &book.sprites["frame-0000"];
        let [w, h] = f.source_size();
        assert!(w >= 6 && h >= 6);
        let x = f.trim[0] as f32 + w as f32 / 2.;
        let y = f.trim[1] as f32 + h as f32 / 2.;
        assert!(
            (x - 82.).abs() < 1.1 && (y - expected).abs() < 1.1,
            "{space:?} {x} {y}"
        );
    }
    Ok(())
}

#[test]
fn full_inspection_releases_only_the_debugger_request() -> Test {
    use xrack::effects::{Director, Player};
    let mut bus = Bus::default();
    let source = Source(19);
    let mut director = Director::new(Governor::new(8192, 8192, 10.)?);
    let player = Player::new(
        EffectGraph {
            emitters: vec![Layer {
                capacity: 32,
                ..Default::default()
            }],
            ..Default::default()
        },
        Default::default(),
        Limits::desktop(),
    )?;
    director.attach(source, "Decoration", player.clone(), None)?;
    director.visibility(source, 0, 0., 999., false)?;
    assert_eq!(director.frame(&mut bus, None)?.particles, 0);
    for _ in 0..2 {
        player.inspect(true);
        player.compact();
        assert_eq!(director.frame(&mut bus, None)?.particles, 32);
        player.inspect(false);
        assert_eq!(director.frame(&mut bus, None)?.particles, 0);
    }
    player.feedback(12);
    player.inspect(true);
    player.inspect(false);
    assert_eq!(director.frame(&mut bus, None)?.particles, 32);
    player.feedback(0);
    assert_eq!(director.frame(&mut bus, None)?.particles, 0);
    Ok(())
}

#[test]
fn a_hidden_halo_still_illuminates_receivers_and_layer_masks_limit_the_draw() -> Test {
    use xrack::{
        effects::{
            Player, Projection, Surface,
            art::{ArtRenderer, Artwork, Plane},
        },
        game::art2d::{Blend, Clip, Draw, Mesh},
    };
    let (device, q) = device()?;
    let mut renderer = ArtRenderer::new(&device);
    let format = w::TextureFormat::Rgba8Unorm;
    let mut stage = Artwork::new([256., 160.]);
    stage.lighting.ambient = [0.; 3];
    let mut paint = |art: &Artwork| -> Result<_, Box<dyn std::error::Error>> {
        let t = target(&device, format, 1);
        let mut encoder = device.create_command_encoder(&Default::default());
        let stats = renderer.draw(
            &q,
            &mut encoder,
            art,
            Surface {
                target: &t.create_view(&Default::default()),
                size: [256, 160],
                format,
                depth: None,
                scissor: None,
                clear: true,
            },
            Projection::canvas(256., 160.),
            Plane::default(),
        )?;
        Ok((take(&device, &q, &t, encoder)?, stats))
    };
    let pixel = |a: &[u8], x: usize, c: usize| a[(80 * 256 + x) * 4 + c];
    let mut wall = Draw::new(1, Mesh::grid([256., 160.], [1; 2])?);
    wall.material.lights = 2;
    stage.draws.push(wall);
    let g = EffectGraph {
        space: Space::Canvas,
        frequency: 60,
        channels: vec!["impact".into()],
        emitters: vec![Layer {
            rate: 0,
            outputs: vec![],
            illumination: Some(EmitterLight {
                color: [1., 0., 0.],
                mask: 2,
                range: 95.,
                gain: 4.,
                seconds: 0.2,
                ..Default::default()
            }),
            ..Default::default()
        }],
        links: vec![Link::new(
            None,
            Signal::Channel("impact".into()),
            "source",
            1,
        )],
        ..Default::default()
    };
    let program = g.compile(Limits::desktop())?;
    let p = Player::new(g, Default::default(), Limits::desktop())?;
    p.send(Event::external(
        &program,
        &Signal::Channel("impact".into()),
        [128., 80., 0.],
    )?)?;
    p.seek(1)?;
    stage.effects.push(p.clone());
    let (lit, stats) = paint(&stage)?;
    assert_eq!(stats.effect_lights, 1);
    assert!(pixel(&lit, 128, 0) > 70 && pixel(&lit, 128, 1) < 3 && pixel(&lit, 10, 0) < 4);
    p.configure_world([1., 2., 3.], 0.5, 0.)?;
    let lights = p.scene_lights(1)?;
    assert_eq!(lights[0].at, [65., 42., 3.]);
    assert_eq!(lights[0].spec.range, 47.5);
    stage.draws[0].material.lights = 1;
    let (unlit, _) = paint(&stage)?;
    assert!(pixel(&unlit, 128, 0) < 4);
    p.compact();
    p.seek(18)?;
    assert_eq!(stage.frame_lighting()?.lights.len(), 0);
    let emitter = |name: &str, x: f32, color: [f32; 4], plane: i32, clip: Clip| Layer {
        name: name.into(),
        position: [x, 80., 0.],
        rate: 0,
        burst: 1,
        size: 100.,
        capacity: 8,
        color,
        canvas: CanvasSlot {
            plane,
            order: 0,
            clip,
        },
        outputs: vec![Output::Sprite {
            sheet: None,
            additive: false,
        }],
        ..Default::default()
    };
    let graph = EffectGraph {
        space: Space::Canvas,
        frequency: 60,
        emitters: vec![
            emitter("back", 64., [1., 0., 0., 1.], -1, Clip::None),
            emitter("front", 148., [0., 1., 0., 1.], 2, Clip::Inside(9)),
        ],
        ..Default::default()
    };
    let p = Player::new(graph, Default::default(), Limits::desktop())?;
    p.feedback(8);
    p.seek(2)?;
    stage.effects = vec![p.clone()];
    let mut writer = Draw::new(2, Mesh::grid([148., 160.], [1; 2])?);
    writer.clip = Clip::Write(9);
    writer.key.plane = -2;
    stage.draws.clear();
    stage.draws.push(writer);
    let mut blue = Draw::new(3, Mesh::grid([100., 160.], [1; 2])?);
    blue.material.tint = [0., 0., 1., 1.];
    blue.material.lights = 0;
    stage.draws.push(blue);
    for mixed in [false, true] {
        if mixed {
            let mut layer = Draw::new(4, Mesh::grid([256., 160.], [1; 2])?);
            layer.key.plane = 3;
            layer.material.blend = Blend::Screen;
            layer.material.tint = [0., 0., 0., 0.];
            stage.draws.push(layer);
        }
        let (rgba, stats) = paint(&stage)?;
        assert_eq!(stats.effect_passes, 2);
        assert!(pixel(&rgba, 64, 2) > 245 && pixel(&rgba, 64, 0) < 5);
        assert!(pixel(&rgba, 140, 1) > 230 && pixel(&rgba, 156, 1) < 5);
        assert_eq!(p.simulated(), 2);
    }
    assert_eq!(p.poll()?.len(), 2);
    Ok(())
}

#[test]
fn region_pool_dispatch_is_once_per_tick_across_two_cameras_and_a_teleport() -> Test {
    use xrack::effects::{Diagnosis, Director, RegionPool, TraceFilter};
    let graph = EffectGraph {
        frequency: 60,
        space: Space::Canvas,
        channels: vec!["ground".into()],
        payloads: [("ground".into(), Channel::new())].into(),
        emitters: vec![Layer {
            name: "dust".into(),
            rate: 0,
            capacity: 56,
            ..Default::default()
        }],
        links: vec![Link::new(None, Signal::Channel("ground".into()), "dust", 4)],
        ..Default::default()
    };
    let mut bus = Bus::default();
    let observer = |key: &str, x: f32| Observer {
        name: key.into(),
        eye: [x, 0., 0.],
        bounds: Bounds {
            min: [x - 20., -10., -2.],
            max: [x + 20., 10., 2.],
        },
    };
    let item = |sequence, x| RegionMessage {
        sequence,
        channel: "ground".into(),
        message: Message {
            point: [x, 0., 0.],
            values: Payload::new(),
        },
    };
    let class = EffectType {
        idle_ticks: 4,
        cell: 16.,
        mobile_cpu: RegionPolicy {
            slots: 20,
            listeners: 4,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut director = Director::new(Governor::new(80, 0, 10.)?);
    let mut pool = RegionPool::new(
        Source(50),
        "dust.xrvfx",
        graph.clone(),
        Default::default(),
        class.clone(),
        DeviceTier::MobileCpu,
        false,
    )?;
    let views = [observer("left", 0.), observer("right", 0.)];
    let a = pool.step(
        0,
        &[item(1, -0.1), item(2, 0.), item(3, 0.1), item(1, -0.1)],
        &views,
        &mut director,
        &mut bus,
    )?;
    assert_eq!((a.active, a.delivered, a.repeated), (2, 3, 1));
    let plan = director.frame(&mut bus, None)?;
    assert_eq!(plan.particles, 40);
    assert_eq!(director.find("dust.xrvfx", 0).len(), 2);
    let frame = director.capture(0).unwrap();
    assert_eq!(
        frame
            .matching(TraceFilter {
                resource: Some("dust"),
                camera: Some("left"),
                emitter: Some("dust"),
                channel: Some("ground"),
                ..Default::default()
            })
            .len(),
        2
    );
    assert_eq!(frame.trace.len(), 3);
    assert_eq!(
        frame.diagnose(Source(50), "ground"),
        Diagnosis::AwaitingSimulation
    );
    assert!(
        pool.step(
            1,
            &[item(4, 0.), item(4, 3.)],
            &views,
            &mut director,
            &mut bus
        )
        .is_err()
    );
    let b = pool.step(
        1,
        &[item(4, 0.), item(5, 321.)],
        &[observer("portal", 320.)],
        &mut director,
        &mut bus,
    )?;
    assert_eq!((b.active, b.outside, b.delivered), (3, 1, 1));
    let p = director.frame(&mut bus, None)?;
    assert_eq!(p.particles, 20);
    assert_eq!(p.reasons[&Source(50)], Admission::OutsideView);
    let c = pool.step(5, &[], &[], &mut director, &mut bus)?;
    assert_eq!(c.retired, 3);
    assert_eq!(director.players().count(), 0);
    director.missing(Source(55), Some("map/impact.png"));
    director.frame(&mut bus, None)?;
    assert!(matches!(
        director.capture(0).unwrap().diagnose(Source(55), "ground"),
        Diagnosis::MissingAsset(_)
    ));
    let mut hero = RegionPool::new(
        Source(80),
        "critical.xrvfx",
        graph,
        Default::default(),
        class,
        DeviceTier::Desktop,
        true,
    )?;
    hero.step(10, &[item(9, 6000.)], &views, &mut director, &mut bus)?;
    let p = director.frame(&mut bus, None)?;
    assert_eq!(p.reasons[&Source(80)], Admission::Required);
    hero.clear(&mut director, &mut bus);
    Ok(())
}

#[test]
fn receiver_pixels_follow_the_posed_cutout_and_dissolve_shadow_source() -> Test {
    use xrack::{
        effects::{
            Projection, Surface,
            art::{ArtRenderer, Artwork, Plane},
        },
        game::art2d::*,
    };
    let (d, q) = device()?;
    let mut stage = Artwork::new([256., 160.]);
    stage.lighting.ambient = [0.; 3];
    let mut light = Lamp::point([55., 80.], 230., [1.; 3]);
    light.shadows = true;
    light.mask = 1;
    light.intensity = 4.;
    stage.lighting.lights.push(light);
    let mut paper = Draw::new(1, Mesh::grid([256., 160.], [1; 2])?);
    paper.material.lights = 1;
    let mut cutout = Draw::new(2, Mesh::grid([12., 160.], [1; 2])?);
    cutout.material = Material {
        sheet: Some(0),
        lights: 0,
        cast: 1,
        shadow: ShadowSource::Alpha,
        cutoff: 0.5,
        ..Default::default()
    };
    cutout.transform.offset = [105., 0.];
    let mut image = Image::blank([12, 160])?;
    for y in 0..160 {
        for x in 0..12 {
            if !(62..98).contains(&y) {
                image.put([x, y], [255; 4]);
            }
        }
    }
    stage.textures.push(image);
    stage.draws = vec![paper, cutout];
    let mut renderer = ArtRenderer::new(&d);
    let format = w::TextureFormat::Rgba8Unorm;
    let mut samples = |stage: &Artwork| -> Result<[u8; 2]> {
        let t = target(&d, format, 1);
        let mut enc = d.create_command_encoder(&Default::default());
        renderer.draw(
            &q,
            &mut enc,
            stage,
            Surface {
                target: &t.create_view(&Default::default()),
                size: [256, 160],
                format,
                depth: None,
                scissor: None,
                clear: true,
            },
            Projection::canvas(256., 160.),
            Plane::default(),
        )?;
        let p = take(&d, &q, &t, enc).map_err(|e| e.to_string())?;
        Ok([p[(80 * 256 + 148) * 4], p[(22 * 256 + 148) * 4]])
    };
    let alpha = samples(&stage)?;
    assert!(
        alpha[0] > 30 && alpha[1] < 3,
        "hole and material were {alpha:?}"
    );
    stage.draws[1].material.shadow = ShadowSource::Mesh;
    assert!(samples(&stage)?[0] < 3);
    stage.draws[1].material.shadow = ShadowSource::Outline;
    stage.draws[1].silhouette = vec![Contour {
        vertices: vec![[0., 0.], [1., 0.], [1., 0.15], [0., 0.15]],
    }];
    let custom = samples(&stage)?;
    assert!(
        custom[0] > 30 && custom[1] > 20,
        "custom shape was {custom:?}"
    );
    stage.draws[1].material.shadow = ShadowSource::Alpha;
    stage.draws[1].material.dissolve = 1.;
    assert!(stage.lighting_for_pose()?.edges.is_empty());
    assert_eq!(samples(&stage)?, custom);
    Ok(())
}

#[test]
fn a_contact_storm_uses_bounded_listeners_and_keeps_exact_totals_when_debug_history_fills() -> Test
{
    use xrack::effects::{Director, RegionPool};
    let graph = EffectGraph {
        space: Space::Canvas,
        frequency: 60,
        event_capacity: 128,
        channels: vec!["hit".into()],
        payloads: [("hit".into(), Channel::new())].into(),
        emitters: vec![Layer {
            name: "burst".into(),
            capacity: 128,
            rate: 0,
            ..Default::default()
        }],
        links: vec![Link::new(None, Signal::Channel("hit".into()), "burst", 1)],
        ..Default::default()
    };
    let mut pool = RegionPool::new(
        Source(100),
        "sparks.xrvfx",
        graph,
        Default::default(),
        EffectType::default(),
        DeviceTier::Desktop,
        false,
    )?;
    let mut bus = Bus::default();
    let mut director = Director::new(Governor::new(4096, 0, 10.)?);
    let messages = (0..3072)
        .map(|sequence| RegionMessage {
            sequence,
            channel: "hit".into(),
            message: Message {
                point: [5., 2., 0.],
                values: Default::default(),
            },
        })
        .collect::<Vec<_>>();
    let stats = pool.step(3, &messages, &[], &mut director, &mut bus)?;
    assert_eq!((stats.active, stats.delivered), (24, 3072));
    director.frame(&mut bus, None)?;
    let capture = director.capture(0).unwrap();
    assert_eq!(capture.delivery.delivered, 3072);
    assert_eq!((capture.trace.len(), capture.omitted), (2048, 1024));
    assert_eq!(capture.rows.iter().map(|v| v.target).sum::<u64>(), 24);
    pool.clear(&mut director, &mut bus);
    assert_eq!(director.players().count(), 0);
    Ok(())
}

#[test]
fn nested_wide_expression_and_its_typed_parameter_match_the_device() -> Test {
    let mut graph = EffectGraph {
        space: Space::Canvas,
        frequency: 60,
        parameters: [("weight".into(), [2., 0., 0., 0.])].into(),
        types: [("weight".into(), FieldType::Integer)].into(),
        emitters: vec![Layer {
            burst: 8,
            capacity: 7,
            rate: 60,
            lifetime: 0.12,
            ..Default::default()
        }],
        ..Default::default()
    };
    graph.kernels.insert(
        "gain".into(),
        Kernel {
            inputs: vec![FieldType::Integer],
            output: FieldType::Vector,
            expression: "a 0.25 *".into(),
        },
    );
    let mut inner = Graph {
        arguments: vec!["power".into()],
        ..Default::default()
    };
    inner.result = Some(inner.push(
        Operation::Kernel {
            function: "gain".into(),
            sockets: 1,
        },
        [Input::Argument("power".into())],
    ));
    graph.subgraphs.insert("scalar".into(), inner);
    let mut outer = Graph {
        arguments: (0..MAX_ARGUMENTS).map(|i| format!("p{i}")).collect(),
        ..Default::default()
    };
    let mut out = outer.push(
        Operation::Call {
            group: "scalar".into(),
            sockets: 1,
        },
        [Input::Argument(format!("p{}", MAX_ARGUMENTS - 1))],
    );
    for i in 0..MAX_ARGUMENTS - 1 {
        out = outer.push(
            Operation::Add,
            [Input::Socket(out), Input::Argument(format!("p{i}"))],
        );
    }
    outer.result = Some(out);
    graph.subgraphs.insert("color".into(), outer);
    let args = (0..MAX_ARGUMENTS - 1)
        .map(|i| Input::scalar(i as f32 / 256.))
        .chain([Input::Parameter("weight".into())])
        .collect::<Vec<_>>();
    let update = &mut graph.emitters[0].update;
    let out = update.push(
        Operation::Call {
            group: "color".into(),
            sockets: MAX_ARGUMENTS as u8,
        },
        args,
    );
    update.push(Operation::Store(Attribute::Color), [Input::Socket(out)]);
    let mut sim = graph.compile(Limits::desktop())?.instance();
    sim.step();
    assert_eq!(sim.emitter_stats()[0].rejected, 2);
    assert_eq!(sim.particles()[0].color()[0], 0.5 + 105. / 256.);
    let mut invalid = graph.clone();
    invalid.types.insert("weight".into(), FieldType::Scalar);
    assert!(invalid.validate().is_err());
    run(graph, 24)
}

#[test]
fn wgsl_multi_output_and_streamed_volume_match_cpu_during_a_batched_upload() -> Test {
    let (dev, q) = device()?;
    let mut graph = EffectGraph {
        space: Space::Canvas,
        frequency: 60,
        emitters: vec![Layer {
            burst: 1,
            rate: 0,
            ..Default::default()
        }],
        ..Default::default()
    };
    let table = DataGrid::filled([2, 2, 2], Sampling::Linear, Datum::Vector([0.; 4]))?;
    graph.tables.insert("lights".into(), Table::Data(table));
    graph.kernels.insert(
        "grade".into(),
        Kernel::from_wgsl(
            "fn grade(x:vec4f,r:f32,g:f32,b:f32)->vec4f {
    let mask=smoothstep(0.0,1.0,x.x);
    let tint=vec3f(r,g,b);
    return vec4f(mix(tint,tint.bgr,mask),select(0.25,1.0,x.x>=0.5));
 }",
        )?,
    );
    let mut child = Graph::default();
    let light = child.push(Operation::Lookup("lights".into()), [Input::scalar(0.5)]);
    let color = child.push(
        Operation::Kernel {
            function: "grade".into(),
            sockets: 4,
        },
        [
            Input::Socket(light),
            Input::scalar(0.25),
            Input::scalar(0.5),
            Input::scalar(0.75),
        ],
    );
    child.result = Some(color);
    child.outputs.insert("sample".into(), light);
    graph.subgraphs.insert("tone".into(), child);
    let g = &mut graph.emitters[0].update;
    let call = g.push(
        Operation::Call {
            group: "tone".into(),
            sockets: 0,
        },
        [],
    );
    g.push(Operation::Store(Attribute::Color), [Input::Socket(call)]);
    g.push(
        Operation::Store(Attribute::Style),
        [Input::Output {
            call,
            port: "sample".into(),
        }],
    );
    let program = graph.compile(Limits::desktop())?;
    let mut gpu = GpuSystem::new(&dev, program.clone())?;
    let mut cpu = program.instance();
    let mut enc = dev.create_command_encoder(&Default::default());
    let mut reads = vec![];
    for i in 0..3 {
        let patch = DataWrite {
            name: "lights".into(),
            first: if i == 0 { 0 } else { 4 },
            values: vec![
                Datum::Vector([if i == 1 { 1. } else { 0.25 }; 4]);
                if i == 0 { 8 } else { 4 }
            ],
        };
        if i == 1 {
            let mut provider = |req: DataRequest<'_>| {
                assert_eq!(req.tick, 1);
                assert_eq!(req.size, [2, 2, 2]);
                Ok((patch.first, patch.values.clone()))
            };
            let source: &mut dyn DataInterface = &mut provider;
            cpu.pull("lights", source)?;
            gpu.pull(&mut enc, "lights", source)?;
        } else {
            cpu.write_data(&patch)?;
            gpu.write_data(&mut enc, &patch)?;
        }
        cpu.step();
        gpu.step(&mut enc, &[])?;
        assert_eq!(
            cpu.particles()[0].data[STYLE][0],
            if i == 1 { 0.625 } else { 0.25 }
        );
        reads.push((cpu.particles()[0], gpu.snapshot(&mut enc, true)));
        if i == 1 {
            gpu.restore(&mut enc, &cpu.checkpoint()?)?;
        }
    }
    q.submit([enc.finish()]);
    let mut reads: Vec<_> = reads.into_iter().map(|(p, t)| (p, t.map())).collect();
    dev.poll(w::PollType::wait_indefinitely())?;
    for (expected, pending) in &mut reads {
        let actual = pending.poll()?.ok_or("Pending grid probe")?;
        compare(expected, &actual.particles[0]);
    }
    Ok(())
}
