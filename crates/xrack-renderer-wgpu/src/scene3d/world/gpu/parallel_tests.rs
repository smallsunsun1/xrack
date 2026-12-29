//! Compare parallel kernels against their single-workgroup reference, including
//! unused output slots, range metadata, equal-depth order and indirect commands.
use super::*;

fn read_words(
    device: &Device,
    queue: &Queue,
    mut enc: wgpu::CommandEncoder,
    buffers: &[&Buffer],
) -> Vec<u32> {
    let out = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: buffers.iter().map(|b| b.size()).sum(),
        usage: Use::COPY_DST | Use::MAP_READ,
        mapped_at_creation: false,
    });
    let mut offset = 0;
    for b in buffers {
        enc.copy_buffer_to_buffer(b, 0, &out, offset, b.size());
        offset += b.size();
    }
    queue.submit([enc.finish()]);
    let (tx, rx) = mpsc::channel();
    out.slice(..)
        .map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    rx.recv().unwrap().unwrap();
    out.slice(..)
        .get_mapped_range()
        .unwrap()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&b| u32::from_le_bytes(b))
        .collect()
}

fn data(d: &Device, values: impl IntoIterator<Item = u32>, usage: Use) -> Buffer {
    let mut bytes = Vec::new();
    words(&mut bytes, values);
    buffer(d, "test data", &bytes, usage)
}

#[test]
fn ordered_visibility_matches_reference() -> std::result::Result<(), Box<dyn std::error::Error>> {
    check_visibility(false)
}

#[test]
#[ignore = "requires encoder timestamp queries"]
fn benchmark_visibility_passes() -> std::result::Result<(), Box<dyn std::error::Error>> {
    check_visibility(true)
}

fn check_visibility(profile: bool) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (d, q) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: if profile {
            wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS
        } else {
            wgpu::Features::empty()
        },
        ..Default::default()
    }))?;
    eprintln!(
        "Visibility validation on {:?} {:?}",
        adapter.get_info().name,
        adapter.get_info().backend
    );
    let n = 16403u32;
    let groups = 7u32;
    let mut values = [0; 128];
    values[16] = n;
    values[40] = n;
    values[41] = groups;
    values[52] = 1;
    let u = data(&d, values, Use::UNIFORM);
    let flags = data(
        &d,
        (0..n).map(|i| ((i * 13) % groups) | ((i % 2) << 31)),
        Use::STORAGE,
    );
    let ranges = data(
        &d,
        (0..groups).flat_map(|i| [i * 192, 192, 0, groups]),
        Use::STORAGE,
    );
    let masks = data(
        &d,
        vec![0; n.div_ceil(32) as usize * 2 * groups as usize],
        Use::STORAGE,
    );
    let program = if profile {
        visibility::Program::Rows256
    } else {
        visibility::Program::Rows64
    };
    let bins = shader(&d, "bins", program.source());
    let run = |joined: Option<bool>| {
        let mut enc = d.create_command_encoder(&Default::default());
        let indices = data(
            &d,
            vec![0; ((n + 1) * groups) as usize],
            Use::STORAGE | Use::COPY_SRC | Use::COPY_DST,
        );
        let args = data(
            &d,
            vec![0; (4 + 12 * groups) as usize],
            Use::STORAGE | Use::COPY_SRC | Use::COPY_DST,
        );
        let mut dispatch = |name, bindings: &[(u32, &Buffer)], x| {
            Compute::new(&d, &bins, name, &[bindings]).dispatch(&mut enc, 0, [x, 1, 1])
        };
        if let Some(joined) = joined {
            let chain = visibility::Chain::build(
                &d,
                &bins,
                program,
                &[
                    (0, &u),
                    (1, &flags),
                    (2, &ranges),
                    (3, &indices),
                    (4, &args),
                    (5, &masks),
                ],
                groups,
            )
            .unwrap();
            if profile && joined {
                measure_visibility("rows", &d, &q, &chain, &args, n);
            }
            chain.encode(&mut enc, n, joined);
        } else {
            dispatch(
                "compact",
                &[
                    (0, &u),
                    (1, &flags),
                    (2, &ranges),
                    (3, &indices),
                    (4, &args),
                ],
                groups,
            );
        }
        read_words(&d, &q, enc, &[&args, &indices])
    };
    let reference = run(None);
    assert!(reference == run(Some(false)));
    assert!(reference == run(Some(true)));
    let program = visibility::Program::Meshlets;
    let src = shader(&d, "clusters", program.source());
    let clusters = data(
        &d,
        (0..n).flat_map(|i| {
            [
                i,
                0,
                if i % 7 == 0 { 0 } else { 3 + (i % 64) * 3 },
                i * groups / n,
            ]
        }),
        Use::STORAGE,
    );
    let pack = |joined: Option<bool>| {
        let mut enc = d.create_command_encoder(&Default::default());
        let indices = data(
            &d,
            vec![0; (n + groups) as usize],
            Use::STORAGE | Use::COPY_SRC | Use::COPY_DST,
        );
        let args = data(
            &d,
            vec![0; (12 + 4 * groups) as usize],
            Use::STORAGE | Use::COPY_SRC | Use::COPY_DST,
        );
        let mut dispatch = |name, bindings: &[(u32, &Buffer)], x| {
            Compute::new(&d, &src, name, &[bindings]).dispatch(&mut enc, 0, [x, 1, 1])
        };
        let summary = [
            (0, &u),
            (6, &ranges),
            (8, &clusters),
            (9, &args),
            (10, &indices),
        ];
        if let Some(joined) = joined {
            let mut bindings = summary.to_vec();
            bindings.push((15, &masks));
            let chain = visibility::Chain::build(&d, &src, program, &bindings, 1).unwrap();
            if profile && joined {
                measure_visibility("meshlets", &d, &q, &chain, &args, n);
            }
            chain.encode(&mut enc, n, joined);
        } else {
            dispatch("pack_meshlets", &summary, 1);
        }
        read_words(&d, &q, enc, &[&args, &indices])
    };
    let reference = pack(None);
    assert!(reference == pack(Some(false)));
    assert!(reference == pack(Some(true)));
    Ok(())
}

fn measure_visibility(
    label: &str,
    d: &Device,
    q: &Queue,
    chain: &visibility::Chain,
    args: &Buffer,
    n: u32,
) {
    const ROUNDS: u32 = 96;
    const BATCH: u32 = 16;
    let queries = d.create_query_set(&wgpu::QuerySetDescriptor {
        label: None,
        ty: wgpu::QueryType::Timestamp,
        count: 4 * ROUNDS,
    });
    let dst = d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(4 * ROUNDS) * 8,
        usage: Use::QUERY_RESOLVE | Use::COPY_SRC,
        mapped_at_creation: false,
    });
    let mut enc = d.create_command_encoder(&Default::default());
    let mut rows = Vec::new();
    for round in 0..ROUNDS {
        for joined in [round % 2 == 0, round % 2 != 0] {
            enc.clear_buffer(args, 0, None);
            let id = 2 * rows.len() as u32;
            enc.write_timestamp(&queries, id);
            let start = std::time::Instant::now();
            for _ in 0..BATCH {
                chain.encode(&mut enc, n, joined);
            }
            let cpu = start.elapsed().as_nanos() / u128::from(BATCH);
            enc.write_timestamp(&queries, id + 1);
            rows.push((round, joined, cpu));
        }
    }
    enc.resolve_query_set(&queries, 0..4 * ROUNDS, &dst, 0);
    // The following parity draw must start from the same counters as the reference.
    enc.clear_buffer(args, 0, None);
    let values = read_words(d, q, enc, &[&dst]);
    for ((round, joined, cpu), times) in rows.into_iter().zip(values.chunks_exact(4)) {
        let word = |i: usize| u64::from(times[i]) | (u64::from(times[i + 1]) << 32);
        let ticks = word(2) - word(0);
        assert!(ticks > 0);
        let gpu = ticks as f64 * f64::from(q.get_timestamp_period()) / f64::from(BATCH);
        println!("vis,{label},{round},{},{cpu},{gpu:.2}", u8::from(joined));
    }
    if crate::rdg::adaptive() {
        check_visibility_selection(d, q, chain, args, n);
    }
}

fn check_visibility_selection(
    d: &Device,
    q: &Queue,
    chain: &visibility::Chain,
    args: &Buffer,
    n: u32,
) {
    use crate::frame::{
        viewport_commands::ViewportCommands, viewport_gpu_timing::ViewportGpuTimer,
    };
    let service = crate::specialization::Service::default();
    let mut timer = ViewportGpuTimer::default();
    let commands = ViewportCommands::new(false);
    for frame in 0..64 {
        timer.start_frame(Some(frame));
        let mut enc = d.create_command_encoder(&Default::default());
        enc.clear_buffer(args, 0, None);
        {
            let _scope = service.enter(d, q, &mut timer, false);
            let _view = timer.enter(d, &[0], None, &[], &commands);
            chain.record(&mut enc, n);
            assert!(service.started() <= 1);
        }
        enc.clear_buffer(args, 0, None);
        let mut enc = Some(enc);
        timer.finish(d, &mut enc);
        q.submit([enc.unwrap().finish()]);
        d.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let _ = timer.poll(d, q);
        if let Some(choice) = service.feedback().into_iter().find(|f| f.settled) {
            assert!(choice.kernel_ns.is_some() && choice.frame_ns.is_some());
            println!("visibility choice at {frame} {choice:?}");
            return;
        }
    }
    panic!(
        "visibility calibration did not finish: {:?}",
        service.feedback()
    );
}

#[test]
fn queued_poses_match_direct_sampling_and_offscreen_casters()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (d, q) = pollster::block_on(adapter.request_device(&Default::default()))?;
    let module = shader(&d, "pose test", include_str!("../pose.wgsl"));
    let n = 2051u32;
    let joints = 17u32;
    let one = 1f32.to_bits();
    let actors = data(
        &d,
        (0..n).flat_map(|i| {
            let mut a = [0; 20];
            if i % 3 == 0 {
                a[0] = 3f32.to_bits();
            }
            a[3] = one;
            a[9] = one;
            a[11] = ((i % 3) as f32).to_bits();
            a[15] = one;
            a
        }),
        Use::STORAGE,
    );
    let ranges = data(&d, [0, 3, 0, 1], Use::STORAGE);
    let keys = data(
        &d,
        (0..joints).flat_map(|i| [0, 0, 0, one, (i as f32).to_bits(), 0, 0, one]),
        Use::STORAGE,
    );
    let rig = data(
        &d,
        (0..joints).flat_map(|joint| {
            let mut bone = [0; 48];
            bone[0] = joint.wrapping_sub(1);
            bone[1] = 1;
            for i in 0..4 {
                bone[4 + i * 5] = one;
                bone[20 + i * 5] = one;
            }
            bone[16] = one;
            bone
        }),
        Use::STORAGE,
    );
    let run = |queued: bool, raw: bool, casters: bool| {
        let mut frame = [0; 128];
        for i in 0..4 {
            frame[5 * i] = one;
        }
        frame[16] = n;
        frame[17] = joints;
        frame[40] = n;
        frame[41] = 1;
        frame[55] = if casters { 2 } else { 0 };
        let u = data(&d, frame, Use::UNIFORM);
        let flags = data(&d, vec![0; n as usize], Use::STORAGE);
        let owners = data(
            &d,
            vec![0; 2 + n as usize * if queued { 3 } else { 2 }],
            Use::STORAGE | Use::COPY_SRC,
        );
        let poses = data(
            &d,
            vec![0; (n * joints * 12) as usize],
            Use::STORAGE | Use::COPY_SRC,
        );
        let locals = data(&d, vec![0; (n * joints * 16) as usize], Use::STORAGE);
        let jobs = data(&d, [0, 1, 1], Use::COPY_DST | Use::INDIRECT);
        let mut enc = d.create_command_encoder(&Default::default());
        let kernel =
            |name, bindings: &[(u32, &Buffer)]| Compute::new(&d, &module, name, &[bindings]);
        kernel(
            "classify",
            &[
                (0, &u),
                (1, &actors),
                (8, &flags),
                (9, &ranges),
                (10, &owners),
            ],
        )
        .dispatch(&mut enc, 0, [n.div_ceil(64), 1, 1]);
        if queued {
            kernel(
                "elect_poses",
                &[(0, &u), (1, &actors), (8, &flags), (10, &owners)],
            )
            .dispatch(&mut enc, 0, [n.div_ceil(64), 1, 1]);
            enc.copy_buffer_to_buffer(&owners, 0, &jobs, 0, 4);
        }
        let mut dispatch = |k: Compute| {
            if queued {
                k.indirect(&mut enc, &jobs);
            } else {
                k.dispatch(
                    &mut enc,
                    0,
                    [if raw { (n * joints).div_ceil(64) } else { n }, 1, 1],
                );
            }
        };
        if raw {
            dispatch(kernel(
                if queued { "sample_rigs" } else { "animate_rig" },
                &[
                    (0, &u),
                    (1, &actors),
                    (2, &keys),
                    (6, &rig),
                    (7, &locals),
                    (8, &flags),
                    (10, &owners),
                ],
            ));
            let mut bindings = vec![(0, &u), (3, &poses), (6, &rig), (7, &locals), (10, &owners)];
            if !queued {
                bindings.push((8, &flags));
            }
            dispatch(kernel(
                if queued { "assemble_rigs" } else { "assemble" },
                &bindings,
            ));
        } else {
            dispatch(kernel(
                if queued { "sample_poses" } else { "animate" },
                &[
                    (0, &u),
                    (1, &actors),
                    (2, &keys),
                    (3, &poses),
                    (8, &flags),
                    (10, &owners),
                ],
            ));
        }
        let mut output = read_words(&d, &q, enc, &[&poses, &owners]);
        output.truncate((n * joints * 12 + 2 + 2 * n) as usize);
        output
    };
    for raw in [true, false] {
        for casters in [true, false] {
            let reference = run(false, raw, casters);
            assert_eq!(
                reference[(n * joints * 12) as usize],
                if casters { 3 } else { 2 }
            );
            let palette_words = (n * joints * 12) as usize;
            // Read a visible follower through its actual owner and verify the
            // three independent rows, including the translation column.
            let representative = reference[palette_words + 2 + n as usize + 1];
            for j in 0..joints {
                let index = ((representative * joints + j) * 12) as usize;
                let shift = ((j + u32::from(raw)) as f32).to_bits();
                assert_eq!(
                    reference[index..index + 12],
                    [one, 0, 0, shift, 0, one, 0, 0, 0, 0, one, 0]
                );
            }
            assert!(reference == run(true, raw, casters));
        }
    }
    Ok(())
}
