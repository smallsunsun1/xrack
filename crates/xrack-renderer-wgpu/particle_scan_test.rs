//! Run both packing algorithms on the adapter and compare the entire ordered
//! prefix, the indirect draw arguments and the public live-particle count.
use wgpu::BufferUsages as Usage;

#[test]
fn stable_particle_compaction() -> Result<(), Box<dyn std::error::Error>> {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let timing = adapter.features() & wgpu::Features::TIMESTAMP_QUERY;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: timing,
        ..Default::default()
    }))?;
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Particle test"),
        source: wgpu::ShaderSource::Wgsl(
            concat!(
                include_str!("src/scene3d/world/shared.wgsl"),
                "\n",
                include_str!("src/scene3d/world/particle.wgsl")
            )
            .into(),
        ),
    });
    let buffer = |size, usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage,
            mapped_at_creation: false,
        })
    };
    let n = 65535u32;
    let uniform = buffer(512, Usage::UNIFORM | Usage::COPY_DST);
    let state = buffer(n as u64 * 48, Usage::STORAGE | Usage::COPY_DST);
    let output = Usage::STORAGE | Usage::COPY_SRC | Usage::COPY_DST;
    let ids = buffer(n as u64 * 4, output);
    let args = buffer(16, output);
    let summary = buffer(16, output);
    let masks = buffer(u64::from(n.div_ceil(32)) * 8, Usage::STORAGE);
    let read = buffer(48 + n as u64 * 4, Usage::MAP_READ | Usage::COPY_DST);
    let timestamps = (!timing.is_empty()).then(|| {
        (
            device.create_query_set(&wgpu::QuerySetDescriptor {
                label: None,
                ty: wgpu::QueryType::Timestamp,
                count: 2,
            }),
            buffer(16, Usage::QUERY_RESOLVE | Usage::COPY_SRC),
        )
    });
    let make = |entry: &str, resources: &[(u32, &wgpu::Buffer)]| {
        let pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(entry),
            module: &module,
            entry_point: Some(entry),
            layout: None,
            compilation_options: Default::default(),
            cache: None,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipe.get_bind_group_layout(0),
            entries: &resources
                .iter()
                .map(|&(binding, b)| wgpu::BindGroupEntry {
                    binding,
                    resource: b.as_entire_binding(),
                })
                .collect::<Vec<_>>(),
        });
        (pipe, group)
    };
    let single = make(
        "pack_particles",
        &[
            (0, &uniform),
            (1, &state),
            (4, &ids),
            (5, &args),
            (6, &summary),
        ],
    );
    let mark = make(
        "particle_masks",
        &[(0, &uniform), (1, &state), (10, &masks)],
    );
    let offsets = make(
        "particle_offsets",
        &[(0, &uniform), (5, &args), (6, &summary), (10, &masks)],
    );
    let scatter = make(
        "scatter_particles",
        &[(0, &uniform), (4, &ids), (10, &masks)],
    );
    let profile = std::env::var_os("XRACK_PARTICLE_PROFILE").is_some();
    let runs = if profile { 14 } else { 1 };
    for (len, mode) in [
        (1, 0),
        (31, 1),
        (32, 2),
        (63, 0),
        (64, 1),
        (513, 0),
        (1024, 0),
        (4095, 0),
        (4096, 0),
        (8193, 0),
        (16384, 0),
        (32768, 0),
        (65535, 0),
        (65535, 1),
        (65535, 2),
        (65, 0),
    ] {
        let len: u32 = len;
        let mut params = [0u32; 128];
        params[43] = len;
        let mut particles = vec![0u32; len as usize * 12];
        let expected: Vec<_> = (0..len)
            .filter(|&i| mode == 1 || (mode == 0 && (i * 47 + 3) % 11 < 7))
            .collect();
        for &i in &expected {
            particles[i as usize * 12 + 7] = 1f32.to_bits();
        }
        let bytes = |data: &[u32]| {
            data.iter()
                .flat_map(|v| v.to_le_bytes())
                .collect::<Vec<_>>()
        };
        queue.write_buffer(&uniform, 0, &bytes(&params));
        queue.write_buffer(&state, 0, &bytes(&particles));
        let mut times = [vec![], vec![]];
        for r in 0..runs {
            for variant in [r % 2, 1 - r % 2] {
                let mut enc = device.create_command_encoder(&Default::default());
                // A missing scatter may otherwise inherit the reference IDs.
                for buffer in [&ids, &args, &summary] {
                    enc.clear_buffer(buffer, 0, None);
                }
                let passes: &[_] = if variant == 0 {
                    &[(&single, 1)]
                } else {
                    &[
                        (&mark, len.div_ceil(2048)),
                        (&offsets, 1),
                        (&scatter, len.div_ceil(64)),
                    ]
                };
                for (i, ((pipe, group), groups)) in passes.iter().enumerate() {
                    let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                        label: None,
                        timestamp_writes: timestamps.as_ref().and_then(|(qs, _)| {
                            (i == 0 || i + 1 == passes.len()).then_some(
                                wgpu::ComputePassTimestampWrites {
                                    query_set: qs,
                                    beginning_of_pass_write_index: (i == 0).then_some(0),
                                    end_of_pass_write_index: (i + 1 == passes.len()).then_some(1),
                                },
                            )
                        }),
                    });
                    pass.set_pipeline(pipe);
                    pass.set_bind_group(0, group, &[]);
                    pass.dispatch_workgroups(*groups, 1, 1);
                }
                if let Some((qs, b)) = &timestamps {
                    enc.resolve_query_set(qs, 0..2, b, 0);
                    enc.copy_buffer_to_buffer(b, 0, &read, 0, 16);
                }
                enc.copy_buffer_to_buffer(&args, 0, &read, 16, 16);
                enc.copy_buffer_to_buffer(&summary, 0, &read, 32, 16);
                enc.copy_buffer_to_buffer(&ids, 0, &read, 48, u64::from(len) * 4);
                queue.submit([enc.finish()]);
                let (tx, rx) = std::sync::mpsc::channel();
                read.slice(..)
                    .map_async(wgpu::MapMode::Read, move |result| {
                        let _ = tx.send(result);
                    });
                device.poll(wgpu::PollType::wait_indefinitely())?;
                rx.recv_timeout(std::time::Duration::from_secs(10))??;
                let data = read.slice(..).get_mapped_range()?.to_vec();
                read.unmap();
                let words: Vec<_> = data
                    .chunks_exact(4)
                    .map(|w| u32::from_le_bytes(w.try_into().unwrap()))
                    .collect();
                assert_eq!(&words[4..8], &[6, expected.len() as u32, 0, 0]);
                assert_eq!(words[11], expected.len() as u32);
                assert_eq!(
                    &words[12..12 + expected.len()],
                    expected.as_slice(),
                    "len={len} variant={variant}"
                );
                if timestamps.is_some() && r >= 3 {
                    let start = u64::from_le_bytes(data[..8].try_into()?);
                    let end = u64::from_le_bytes(data[8..16].try_into()?);
                    if end > start {
                        times[variant].push(
                            (end - start) as f64 * f64::from(queue.get_timestamp_period()) / 1000.,
                        );
                    }
                }
            }
        }
        if profile {
            let us = times.map(|mut list| {
                list.sort_by(f64::total_cmp);
                list.get(list.len() / 2).copied()
            });
            println!("particles={len} mode={mode} single/parallel GPU us={us:?}");
        }
    }
    Ok(())
}
