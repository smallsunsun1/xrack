//! Compare every lane of the mixed-precision-sensitive propagation arithmetic.
use wgpu::{BufferUsages as Usage, util::DeviceExt};
mod particle_scan_test;

#[test]
fn generated_stencil_preserves_fp32_order() -> Result<(), Box<dyn std::error::Error>> {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    const LIB: &str = concat!(
        include_str!("src/scene3d/world/shared.wgsl"),
        "\n",
        include_str!("src/scene3d/world/visibility.wgsl"),
        "\n",
        include_str!("src/scene3d/world/radiance.wgsl")
    );
    for aligned in [false, true] {
        let program = xrg_plans::graph::shader::compile(
            LIB,
            aligned,
            xrg_plans::graph::Backend::Mlir.available(),
        )?;
        let reference_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("direct GI"),
            source: wgpu::ShaderSource::Wgsl(LIB.into()),
        });
        let generated = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("XRS GI"),
            source: wgpu::ShaderSource::Naga(std::borrow::Cow::Owned(program.module.clone())),
        });
        let init = |contents: &[u32], usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: &contents
                    .iter()
                    .flat_map(|x| x.to_le_bytes())
                    .collect::<Vec<_>>(),
                usage,
            })
        };
        // Odd extents and a non-power-of-two albedo expose reassociation.
        let mut frame = [0u32; 112];
        frame[19] = 1;
        frame[27] = 1f32.to_bits();
        frame[28..31].copy_from_slice(&[9, 7, 5]);
        frame[33] = 0.15f32.to_bits();
        frame[34] = 0.84f32.to_bits();
        // The clip box follows actor_offset, wind and surface response.
        frame[100..103].copy_from_slice(&[9, 7, 5]);
        frame[42] = 1;
        let dummy = init(&[0; 128 * 8 + 12], Usage::STORAGE);
        let params = init(&frame, Usage::UNIFORM);
        let tint = [0.9f32, 0.5, 0.4];
        let boxes = init(
            &[
                0f32, 0., 0., 0., 10., 10., 10., 0., tint[0], tint[1], tint[2], 0., 0., 0., 0., 0.,
            ]
            .map(f32::to_bits),
            Usage::STORAGE,
        );
        let cells = 9 * 7 * 5;
        let data: Vec<_> = (0..cells * 4)
            .map(|i| {
                if i % 4 == 3 {
                    1f32.to_bits()
                } else {
                    ((i * 127 % 347) as f32 / 79.).to_bits()
                }
            })
            .collect();
        let rgb: Vec<_> = data
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|v| v[..3].iter().copied())
            .collect();
        let mut words = vec![0; cells];
        // Packed red at exponent zero, then a native opaque blocker.
        words[0] = 0xa00000ff;
        words[1] = u32::MAX;
        let occupancy = init(&words, Usage::STORAGE);
        let seed = init(&data, Usage::STORAGE | Usage::COPY_SRC | Usage::COPY_DST);
        let source = init(&data, Usage::STORAGE | Usage::COPY_DST);
        let packed = init(if aligned { &data } else { &rgb }, Usage::STORAGE);
        let mut tint = tint.map(f32::to_bits).to_vec();
        if aligned {
            tint.push(0);
        }
        let material = init(&tint.repeat(cells), Usage::STORAGE);
        let output = init(&vec![0; cells * 4], Usage::STORAGE | Usage::COPY_SRC);
        let history = init(&data, Usage::STORAGE | Usage::COPY_SRC | Usage::COPY_DST);
        let memo = init(&vec![0; cells * 4], Usage::STORAGE);
        let read = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: output.size(),
            usage: Usage::MAP_READ | Usage::COPY_DST,
            mapped_at_creation: false,
        });
        let execute = |name: &str,
                       slots: &[u32],
                       result: &wgpu::Buffer|
         -> Result<Vec<u8>, Box<dyn std::error::Error>> {
            let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(name),
                layout: None,
                module: if name.starts_with("xrs_") {
                    &generated
                } else {
                    &reference_module
                },
                entry_point: Some(name),
                compilation_options: Default::default(),
                cache: None,
            });
            let entries: Vec<_> = slots
                .iter()
                .map(|&binding| {
                    let b = match binding {
                        0 => &params,
                        1 | 7 => &dummy,
                        11 => &occupancy,
                        2 => &boxes,
                        3 => &seed,
                        4 => &source,
                        5 | 10 => &output,
                        6 => &history,
                        8 => &material,
                        9 => &packed,
                        12 => &memo,
                        _ => panic!("unexpected binding {binding}"),
                    };
                    wgpu::BindGroupEntry {
                        binding,
                        resource: b.as_entire_binding(),
                    }
                })
                .collect();
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &pipeline.get_bind_group_layout(0),
                entries: &entries,
            });
            let mut enc = device.create_command_encoder(&Default::default());
            {
                let mut pass = enc.begin_compute_pass(&Default::default());
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &group, &[]);
                pass.dispatch_workgroups(3, 2, 2);
            }
            enc.copy_buffer_to_buffer(result, 0, &read, 0, read.size());
            queue.submit([enc.finish()]);
            let (tx, rx) = std::sync::mpsc::channel();
            read.slice(..)
                .map_async(wgpu::MapMode::Read, move |result| {
                    let _ = tx.send(result);
                });
            device.poll(wgpu::PollType::wait_indefinitely())?;
            rx.recv_timeout(std::time::Duration::from_secs(5))??;
            let data = read.slice(..).get_mapped_range()?.to_vec();
            read.unmap();
            Ok(data)
        };
        let expected = execute("propagate", &[0, 2, 3, 4, 5], &output)?;
        let reference: Vec<u8> = expected
            .as_chunks::<16>()
            .0
            .iter()
            .flat_map(|cell| cell[..12].iter().copied())
            .collect();
        let mut errors = vec![];
        for (name, slots) in program.entries() {
            if !name.starts_with("xrs_step") {
                continue;
            }
            let bytes = execute(name, slots, &output)?;
            let bytes = if aligned {
                bytes
                    .as_chunks::<16>()
                    .0
                    .iter()
                    .flat_map(|v| v[..12].iter().copied())
                    .collect()
            } else {
                bytes
            };
            let mismatch = reference
                .iter()
                .zip(bytes)
                .filter(|(a, b)| **a != *b)
                .count();
            if mismatch > 0 {
                errors.push((name, mismatch));
            }
        }
        // The store and replay paths must match the unfused reference, including
        // boundary tiles whose inactive lanes still participate in the barrier.
        queue.write_buffer(&source, 0, &expected);
        let reference_history = execute("accumulate", &[0, 3, 4, 6], &history)?;
        let old: Vec<u8> = data.iter().flat_map(|x| x.to_le_bytes()).collect();
        for (name, slots) in program.entries() {
            if !(name.starts_with("xrs_finish")
                || name.starts_with("xrs_record")
                || name == "xrs_replay")
            {
                continue;
            }
            queue.write_buffer(&history, 0, &old);
            let bytes = execute(name, slots, &history)?;
            let mismatch = reference_history
                .iter()
                .zip(bytes)
                .filter(|(a, b)| **a != *b)
                .count();
            if mismatch > 0 {
                errors.push((name, mismatch));
            }
        }
        assert!(errors.is_empty(), "different bytes {errors:?}");
        let expected = execute("inject", &[0, 1, 2, 3, 5, 7, 11], &seed)?;
        assert_eq!(&expected[..4], &1f32.to_le_bytes());
        assert_eq!(&expected[4..32], &[0; 28]);
        for (name, slots) in program.entries().filter(|(n, _)| n.starts_with("xrs_seed")) {
            queue.write_buffer(&seed, 0, &old);
            let actual = execute(name, slots, &seed)?;
            assert!(
                expected == actual,
                "{name}: injection mismatch (aligned={aligned})"
            );
        }
        println!(
            "probe kernels=15 aligned={aligned} live={}",
            xrg_plans::graph::Backend::Mlir.available()
        );
    }
    Ok(())
}

#[test]
fn fine_grid_walk_matches_clipped_point_shadows() -> Result<(), Box<dyn std::error::Error>> {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    // Exact face, edge and corner crossings, self hits, empty cells, rays
    // entering or leaving the volume, and foreign coarse cells inside it.
    let source = [
        include_str!("src/scene3d/world/shared.wgsl"),
        include_str!("src/scene3d/world/visibility.wgsl"),
        r#"
@group(0) @binding(1) var<storage,read_write> tally:array<atomic<u32>,5>;
@compute @workgroup_size(64)
fn compare(@builtin(global_invocation_id) id:vec3u){
    let p=vec3f(id%24u)*0.5-2.;
    let owner=(id.x+id.y)%3u+1u;
    for(var k=0u;k<16u;k++){
        let q=vec3f((id*vec3u(11u,7u,13u)+k*vec3u(5u,3u,7u))%16u)*0.5;
        let ray=select(q-p,vec3f(f32(k)-4.)*vec3f(1.,-1.,0.),k<8u);
        let a=voxel_shadow(p,ray,owner);
        let b=trace_shadow(p,ray,owner);
        atomicAdd(&tally[select(0u,1u,b)],1u);
        if a!=b {atomicAdd(&tally[2],1u);}
        let bundled=fast_disk(p,ray,owner);
        if bundled>=0. {
            var reference=0.;
            for(var j=0u;j<4u;j++){
                if !trace_shadow(p,disk_ray(ray,j),owner){reference+=0.25;}
            }
            atomicAdd(&tally[3],1u);
            if bundled!=reference {atomicAdd(&tally[4],1u);}
        }
    }
}
"#,
    ]
    .join("\n");
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &module,
        entry_point: Some("compare"),
        compilation_options: Default::default(),
        cache: None,
    });
    let init = |words: &[u32], usage| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            usage,
            contents: &words
                .iter()
                .flat_map(|x| x.to_le_bytes())
                .collect::<Vec<_>>(),
        })
    };
    let mut frame = [0u32; 112];
    frame[28..31].fill(8);
    frame[42] = 1;
    frame[64..67].copy_from_slice(&[2, 0, 512]);
    frame[71] = 1f32.to_bits();
    frame[94] = 0.2f32.to_bits();
    frame[72..76].copy_from_slice(&[-3.5f32, -3.5, -3.5, 2.].map(f32::to_bits));
    let params = init(&frame, Usage::UNIFORM);
    let cells = init(
        &(0..1024)
            .map(|i| if i % 7 < 2 { 1 + i % 3 } else { 0 })
            .collect::<Vec<_>>(),
        Usage::STORAGE,
    );
    let tally = init(&[0; 5], Usage::STORAGE | Usage::COPY_SRC);
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[(0, &params), (1, &tally), (11, &cells)].map(|(binding, b)| {
            wgpu::BindGroupEntry {
                binding,
                resource: b.as_entire_binding(),
            }
        }),
    });
    let mut enc = device.create_command_encoder(&Default::default());
    {
        let mut pass = enc.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(1, 24, 24);
    }
    queue.submit([enc.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    wgpu::util::DownloadBuffer::read_buffer(&device, &queue, &tally.slice(..), move |v| {
        let _ = tx.send(v);
    });
    device.poll(wgpu::PollType::wait_indefinitely())?;
    let bytes = rx.recv_timeout(std::time::Duration::from_secs(5))??;
    let counts = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .copied()
        .map(u32::from_le_bytes)
        .collect::<Vec<_>>();
    assert!(counts[0] > 0 && counts[1] > 0);
    assert_eq!(counts[0] + counts[1], 64 * 24 * 24 * 16);
    assert_eq!(counts[2], 0, "divergent shadow results");
    assert!(counts[3] > 1000);
    assert_eq!(counts[4], 0, "divergent disk visibility");
    Ok(())
}
