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
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (d, q) = pollster::block_on(adapter.request_device(&Default::default()))?;
    eprintln!("Visibility validation on {:?}", adapter.get_info().name);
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
    let bins = shader(
        &d,
        "bins",
        &format!("const LANES=64u;\n{}", include_str!("../compact.wgsl")),
    );
    let run = |parallel: bool| {
        let mut enc = d.create_command_encoder(&Default::default());
        let indices = data(
            &d,
            vec![0; ((n + 1) * groups) as usize],
            Use::STORAGE | Use::COPY_SRC,
        );
        let args = data(
            &d,
            vec![0; (4 + 12 * groups) as usize],
            Use::STORAGE | Use::COPY_SRC,
        );
        let mut dispatch = |name, bindings: &[(u32, &Buffer)], x| {
            Compute::new(&d, &bins, name, &[bindings]).dispatch(&mut enc, 0, [x, 1, 1])
        };
        if parallel {
            dispatch(
                "mask_bins",
                &[(0, &u), (1, &flags), (5, &masks)],
                n.div_ceil(32),
            );
            dispatch(
                "prefix_bins",
                &[
                    (0, &u),
                    (2, &ranges),
                    (3, &indices),
                    (4, &args),
                    (5, &masks),
                ],
                groups,
            );
            dispatch(
                "scatter_bins",
                &[(0, &u), (1, &flags), (3, &indices), (5, &masks)],
                n.div_ceil(64),
            );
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
    assert!(run(false) == run(true));
    let src = shader(
        &d,
        "clusters",
        concat!(
            include_str!("../geometry.wgsl"),
            "\n",
            include_str!("../meshlet.wgsl"),
            "\n",
            include_str!("../../render_world/depth.wgsl")
        ),
    );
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
    let pack = |parallel: bool| {
        let mut enc = d.create_command_encoder(&Default::default());
        let indices = data(
            &d,
            vec![0; (n + groups) as usize],
            Use::STORAGE | Use::COPY_SRC,
        );
        let args = data(
            &d,
            vec![0; (12 + 4 * groups) as usize],
            Use::STORAGE | Use::COPY_SRC,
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
        if parallel {
            dispatch(
                "mark_meshlets",
                &[(0, &u), (8, &clusters), (9, &args), (15, &masks)],
                n.div_ceil(32),
            );
            dispatch("prefix_meshlets", &[(0, &u), (9, &args), (15, &masks)], 1);
            dispatch(
                "scatter_meshlets",
                &[(0, &u), (10, &indices), (15, &masks)],
                n.div_ceil(64),
            );
            dispatch("publish_meshlets", &summary, 1);
        } else {
            dispatch("pack_meshlets", &summary, 1);
        }
        read_words(&d, &q, enc, &[&args, &indices])
    };
    assert!(pack(false) == pack(true));
    Ok(())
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
