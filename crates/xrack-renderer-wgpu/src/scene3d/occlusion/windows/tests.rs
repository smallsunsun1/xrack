//! Actual renderer dispatches, with independent viewport timing. Only this
//! harness waits for the device and drains the disk queue.
use super::super::{
    AmbientOcclusion, DEPTH_FORMAT, OcclusionFrame, OcclusionSettings, SceneCamera, append_floats,
    attachment_view, buffer,
};
use super::*;
use crate::frame::{viewport_commands::ViewportCommands, viewport_gpu_timing::ViewportGpuTimer};
use std::time::{Duration, Instant};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Clone, Copy, Debug)]
enum Coverage {
    Dense,
    Blocks,
    Horizon,
}

struct Rig {
    device: wgpu::Device,
    queue: wgpu::Queue,
    timer: ViewportGpuTimer,
    commands: ViewportCommands,
    serial: u64,
}

impl Rig {
    fn new() -> Result<Option<Self>> {
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
        if !adapter.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return Ok(None);
        }
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                required_features: wgpu::Features::TIMESTAMP_QUERY,
                ..Default::default()
            }))?;
        println!(
            "device={} backend={:?}",
            device.adapter_info().name,
            device.adapter_info().backend
        );
        Ok(Some(Self {
            device,
            queue,
            timer: ViewportGpuTimer::default(),
            commands: ViewportCommands::new(false),
            serial: 0,
        }))
    }

    fn ao(&self, windows: Option<Windows>) -> AmbientOcclusion {
        let mut ao = AmbientOcclusion::new(&self.device, &self.queue);
        ao.windows = windows;
        ao
    }

    fn tune(&self, background: bool, cache: Option<PathBuf>) -> Result<AmbientOcclusion> {
        let mut windows = Windows::fixed(WindowPass::Predicate, background);
        let profile =
            Profile::new(&self.device, &self.queue, cache).ok_or("missing window profile")?;
        windows.profile = Some(Box::new(profile));
        Ok(self.ao(Some(windows)))
    }

    fn input(&self, size: [u32; 2], coverage: Coverage) -> OcclusionFrame {
        let mut raw = Vec::with_capacity(16 + size[0] as usize * size[1] as usize * 8);
        for n in [size[0], size[1], 0, 0] {
            raw.extend(n.to_le_bytes());
        }
        for y in 0..size[1] {
            for x in 0..size[0] {
                let id = y * size[0] + x;
                let empty = match coverage {
                    Coverage::Dense => false,
                    Coverage::Blocks => (x / 32 + y / 32) % 4 != 0,
                    // Oblique silhouette with a non-aligned sky boundary.
                    Coverage::Horizon => y < size[1] / 2 + x * size[1] / size[0] / 4 + (x % 59) / 2,
                } || id % 79 == 13;
                let z = if empty {
                    0.
                } else {
                    1. + (x % 31) as f32 * 0.002
                        + (y % 29) as f32 * 0.003
                        + if x > size[0] / 2 { 12. } else { 0. }
                };
                let hash = id.wrapping_mul(2654435761) ^ x.rotate_left(13);
                let value = if empty {
                    0.
                } else {
                    (hash & 65535) as f32 / 65535.
                };
                append_floats(&mut raw, [value, z]);
            }
        }
        let depth = attachment_view(
            &self.device,
            size,
            DEPTH_FORMAT,
            1,
            wgpu::TextureUsages::TEXTURE_BINDING,
            "AO test",
        );
        OcclusionFrame {
            area: [0, 0, size[0], size[1]],
            depth_dirty: false,
            occlusion_dirty: false,
            softening_dirty: true,
            size,
            depth,
            map: self.device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: raw.len() as u64,
                usage: wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::COPY_SRC
                    | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            raw: buffer(
                &self.device,
                "AO reference map",
                &raw,
                wgpu::BufferUsages::STORAGE,
            ),
        }
    }

    fn draw(
        &mut self,
        ao: &mut AmbientOcclusion,
        frame: &OcclusionFrame,
        softness: f32,
        viewport: bool,
    ) -> Result<(u64, u128)> {
        let mut encoder = self.device.create_command_encoder(&Default::default());
        self.serial += 1;
        let guard = viewport.then(|| {
            self.timer.start_frame(Some(self.serial));
            self.timer
                .enter(&self.device, &[0], None, &[], &self.commands)
        });
        let camera =
            SceneCamera::reflection_face([0.; 3], 0, u64::MAX).ok_or("missing AO camera")?;
        let start = Instant::now();
        ao.evaluate(
            &self.device,
            &mut encoder,
            frame,
            camera,
            OcclusionSettings {
                strength: 0.8,
                radius: 1.5,
                bias: 0.025,
                samples: 16,
                dither: false,
                softness,
            },
        );
        let cpu = start.elapsed().as_nanos();
        drop(guard);
        let mut encoder = Some(encoder);
        if viewport {
            self.timer.finish(&self.device, &mut encoder);
        }
        self.queue
            .submit([encoder.ok_or("missing AO encoder")?.finish()]);
        self.device.poll(wgpu::PollType::wait_indefinitely())?;
        let ns = if viewport {
            let sample = self
                .timer
                .poll(&self.device, &self.queue)
                .0
                .ok_or("no viewport measurement")?;
            assert_eq!(sample.frame, self.serial);
            assert!(!sample.truncated);
            let [view] = sample.views.as_slice() else {
                panic!("unexpected viewport count")
            };
            assert_eq!(view.passes.len(), 1);
            assert_eq!(view.passes[0].count, 1);
            assert!(view.gpu_nanos > 0);
            view.gpu_nanos
        } else {
            0
        };
        if let Some(p) = ao.windows.as_mut().and_then(|w| w.profile.as_mut()) {
            p.poll(&self.device);
        }
        Ok((ns, cpu))
    }

    fn snapshot(&self, frame: &OcclusionFrame) -> Result<Vec<u8>> {
        let len = frame.map.size();
        let staging = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: len,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_buffer_to_buffer(&frame.map, 0, &staging, 0, len);
        self.queue.submit([enc.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        staging.slice(..).map_async(wgpu::MapMode::Read, move |v| {
            let _ = tx.send(v);
        });
        self.device.poll(wgpu::PollType::wait_indefinitely())?;
        rx.recv()??;
        let bytes = staging.slice(..).get_mapped_range()?.to_vec();
        staging.unmap();
        Ok(bytes)
    }
}

fn profile(ao: &AmbientOcclusion) -> Result<&Profile> {
    Ok(ao
        .windows
        .as_ref()
        .and_then(|w| w.profile.as_deref())
        .ok_or("missing AO window profile")?)
}

#[test]
fn no_timestamp_queries_use_the_static_variant() -> Result<()> {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    assert!(Profile::new(&device, &queue, None).is_none());
    if crate::optimization::setting("XRACK_XRG_AO").as_deref() == Ok("tune") {
        let mut windows = Windows::selected(&device, &queue).unwrap();
        assert!(windows.profile.is_none());
        windows.background = false;
        let (e, p) = windows.get(&device, [413, 217], 0.2, None).unwrap();
        assert_eq!(e.group, [8, 8]);
        assert!(p.is_none());
    }
    Ok(())
}

#[test]
fn tune_real_windows_and_restore_one_pipeline() -> Result<()> {
    let Some(mut g) = Rig::new()? else {
        return Ok(());
    };
    let tmp = tempfile::tempdir()?;
    let dir = std::env::var_os("XRACK_TEST_AO_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| tmp.path().into());
    let phases: &[bool] = match std::env::var("XRACK_TEST_AO_PHASE").as_deref() {
        Ok("write") => &[false],
        Ok("read") => &[true],
        _ => &[false, true],
    };
    let size = [513, 257];
    let input = g.input(size, Coverage::Blocks);
    let mut expected = g.ao(Some(Windows::fixed(WindowPass::Predicate, false)));
    g.draw(&mut expected, &input, 0.2, true)?;
    let reference = g.snapshot(&input)?;
    let key = Key {
        size,
        radius: 1,
        evaluation: None,
    };
    let mut saved = None;
    for &restore in phases {
        let mut ao = g.tune(!restore, Some(dir.clone()))?;
        xrs_profile::drain();
        let mut seen = [false; 3];
        let start = Instant::now();
        for i in 0.. {
            assert!(start.elapsed() < Duration::from_secs(20));
            g.draw(&mut ao, &input, 0.2, i % 2 == 0)?;
            let p = profile(&ao)?;
            if let Some(group) = p.actual
                && !seen[group.index()]
            {
                let bytes = g.snapshot(&input)?;
                assert_eq!(&reference[..16], &bytes[..16]);
                for (a, b) in reference[16..]
                    .as_chunks::<8>()
                    .0
                    .iter()
                    .zip(bytes[16..].as_chunks::<8>().0)
                {
                    assert_eq!(&a[4..], &b[4..]);
                    assert!(
                        (f32::from_le_bytes(a[..4].try_into()?)
                            - f32::from_le_bytes(b[..4].try_into()?))
                        .abs()
                            <= 1e-6
                    );
                }
                seen[group.index()] = true;
            }
            if let Some(stable) = p.selector.stable(key) {
                let w = ao.windows.as_ref().unwrap();
                let built = w
                    .slots
                    .iter()
                    .flatten()
                    .filter(|s| matches!(s.get(), Some(Some(_))))
                    .count();
                assert_eq!(built, if restore { 1 } else { 3 });
                assert!(w.programs[0].get().is_some() && w.programs[1].get().is_none());
                if restore {
                    assert_eq!(i, 0);
                    assert_eq!(p.restored, 1);
                    assert_eq!(p.actual, Some(stable.0));
                    if let Some(previous) = saved {
                        assert_eq!(previous, stable);
                    }
                } else {
                    assert!(seen.into_iter().all(|x| x));
                    assert_eq!(p.reports.len(), 1);
                    saved = Some(stable);
                }
                println!(
                    "restore={restore} call={i} group={:?} baseline_ns={} pipelines={built}",
                    stable.0, stable.1
                );
                break;
            }
        }
        xrs_profile::drain();
    }
    Ok(())
}

#[test]
#[ignore = "dynamic SSAO comparison with paired viewport timestamps"]
fn benchmark_dynamic_windows() -> Result<()> {
    let Some(mut g) = Rig::new()? else {
        return Err("GPU timestamps required".into());
    };
    use Coverage::*;
    let fixed = |group| {
        let mut windows = Windows::fixed(WindowPass::Predicate, false);
        windows.initial = group;
        g.ao(Some(windows))
    };
    let mut programs = [
        g.ao(None),
        fixed(Group::Square),
        fixed(Group::Wide),
        fixed(Group::Row),
        g.tune(false, None)?,
    ];
    let orders: [[usize; 5]; 10] = std::array::from_fn(|i| {
        std::array::from_fn(|j| ([0, 1, 4, 2, 3][if i < 5 { j } else { 4 - j }] + i) % 5)
    });
    let rotation = std::env::var("XRACK_AO_ROUND")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0)
        % 10;
    let hd = [1920, 1080];
    for (phase, (size, coverage, radius)) in [
        (hd, Dense, 1),
        (hd, Blocks, 1),
        (hd, Dense, 1),
        ([967, 543], Blocks, 1),
        (hd, Dense, 2),
        (hd, Blocks, 2),
        ([2048, 128], Dense, 2),
        ([128, 2048], Dense, 2),
        (hd, Horizon, 1),
        (hd, Blocks, 1),
    ]
    .into_iter()
    .enumerate()
    {
        let input = g.input(size, coverage);
        let key = Key {
            size,
            radius,
            evaluation: None,
        };
        let mut decisions = profile(&programs[4])?.reports.len();
        for round in 0..120 {
            // Animated uniform, never part of the shader cache key.
            let amount = (if radius == 1 { 0.17 } else { 0.76 }) + 0.002 * (round % 19) as f32;
            let mut timings = [(0, 0); 5];
            for i in orders[(round + rotation) % orders.len()] {
                timings[i] = g.draw(&mut programs[i], &input, amount, true)?;
            }
            let p = profile(&programs[4])?;
            let winner = p.actual.ok_or("expected a resident tuned variant")?;
            if p.reports.len() != decisions {
                println!("decision,{phase},{round},{:?}", p.reports.last().unwrap());
                decisions = p.reports.len();
            }
            let [a, b, c, d, e] = timings;
            println!(
                "dynamic,{phase},{round},{},{},{coverage:?},{radius},{winner:?},{},{},{},{},{},{},{},{},{},{},{}",
                size[0],
                size[1],
                p.selector.stable(key).is_some(),
                a.0,
                b.0,
                c.0,
                d.0,
                e.0,
                a.1,
                b.1,
                c.1,
                d.1,
                e.1
            );
        }
    }
    let windows = programs[4].windows.as_ref().unwrap();
    assert_eq!(
        windows
            .programs
            .iter()
            .filter(|s| s.get().is_some())
            .count(),
        2
    );
    assert_eq!(
        windows
            .slots
            .iter()
            .flatten()
            .filter(|s| s.get().is_some())
            .count(),
        6
    );
    println!("programs=2 pipelines=6");
    Ok(())
}
