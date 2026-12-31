//! Execute the validated live program or the MLIR-generated offline table.
use super::*;
mod program;
pub(super) use program::scratch;
use std::sync::OnceLock;
use xrg_plans::{Command, Pipeline, Shape};

// The benchmark chooses one pipeline per process. Never inspect the environment
// or decode the AOT table on a cache hit.
pub(in super::super) fn compile(work: Work, chain: &[WorldPass]) -> Result<Option<Vec<Command>>> {
    let variant = crate::optimization::setting("XRACK_XRG").unwrap_or_else(|_| "baseline".into());
    if variant == "baseline" {
        return Ok(None);
    }
    let expected = (0..4)
        .filter(|i| work.levels & (1 << i) != 0)
        .flat_map(|i| {
            [ProbeGrid(i), Inject]
                .into_iter()
                .chain((0..work.bounces).map(Bounce))
                .chain([Accumulate])
        });
    if !expected.eq(chain.iter().copied()) {
        return Err("unrecognized world GI region".into());
    }
    schedule(&variant, Shape::new(work.levels, work.bounces)?)
}

fn schedule(variant: &str, shape: Shape) -> Result<Option<Vec<Command>>> {
    if variant == "baseline" {
        return Ok(None);
    }
    if program::policy().is_some() {
        return Ok(Some(shape.mlir(Pipeline::Fused)?));
    }
    let name = variant.strip_prefix("mlir-").ok_or("expected mlir-NAME")?;
    let pipeline = Pipeline::parse(name).ok_or("unknown XRG pipeline")?;
    Ok(Some(shape.mlir(pipeline)?))
}

pub(super) struct Bindings<'a> {
    pub uniforms: &'a Buffer,
    pub lights: &'a Buffer,
    pub solids: &'a Buffer,
    pub injection: &'a Buffer,
    pub ping: &'a Buffer,
    pub pong: &'a Buffer,
    pub actors: &'a Buffer,
    pub voxels: &'a Buffer,
    pub history: &'a Buffer,
}

#[derive(Default)]
pub(super) struct Kernels {
    generated: Option<Box<program::Engine>>,
    cached: Option<(Compute, Compute)>,
    terminal: Option<Compute>,
}

impl Kernels {
    pub fn begin(
        &mut self,
        solids: usize,
        active: u8,
        invalid: u8,
        regions: &[scene::ProbeRegion; 4],
        volume: Volume,
    ) {
        if let Some(engine) = &mut self.generated {
            let mut full = 0;
            for (i, region) in regions.iter().enumerate() {
                if region.low == [0; 3] && region.high == volume.size {
                    full |= 1 << i;
                }
            }
            engine.begin(solids, active, full, invalid);
        }
    }
    pub fn new(d: &Device, bounces: u32, b: Bindings<'_>) -> Result<Self> {
        if let Some(policy) = program::policy() {
            return Ok(Self {
                generated: Some(Box::new(program::Engine::new(d, policy, bounces, b)?)),
                ..Self::default()
            });
        }
        // Each level uses identical kernels. Inspect one live level to avoid
        // allocating material scratch or compiling unused shader variants.
        let variant =
            crate::optimization::setting("XRACK_XRG").unwrap_or_else(|_| "baseline".into());
        let Some(plan) = schedule(&variant, Shape::new(1, bounces)?)? else {
            return Ok(Self::default());
        };
        let cache = plan
            .iter()
            .any(|op| matches!(op, Command::Compute { albedo: true, .. }));
        let fuse = plan
            .iter()
            .any(|op| matches!(op, Command::Compute { finish: true, .. }));
        if !cache && !fuse {
            return Ok(Self::default());
        }
        let shader = shader(
            d,
            "XRG irradiance",
            concat!(
                include_str!("../../visibility.wgsl"),
                "\n",
                include_str!("../../radiance.wgsl"),
                "\n",
                include_str!("../xrg.wgsl")
            ),
        );
        let material = cache.then(|| {
            d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("XRG albedo scratch"),
                size: b.injection.size(),
                usage: Use::STORAGE,
                mapped_at_creation: false,
            })
        });
        let cached = material.as_ref().map(|m| {
            let inject = Compute::new(
                d,
                &shader,
                "inject_cached",
                &[&[
                    (0, b.uniforms),
                    (1, b.lights),
                    (2, b.solids),
                    (3, b.injection),
                    (5, b.ping),
                    (7, b.actors),
                    (8, m),
                    (11, b.voxels),
                ]],
            );
            let bounce = Compute::new(
                d,
                &shader,
                "propagate_cached",
                &[
                    &[
                        (0, b.uniforms),
                        (3, b.injection),
                        (4, b.ping),
                        (5, b.pong),
                        (8, m),
                    ],
                    &[
                        (0, b.uniforms),
                        (3, b.injection),
                        (4, b.pong),
                        (5, b.ping),
                        (8, m),
                    ],
                ],
            );
            (inject, bounce)
        });
        let terminal = fuse.then(|| {
            let prev = if bounces.is_multiple_of(2) {
                b.pong
            } else {
                b.ping
            };
            let mut entries = vec![(0, b.uniforms), (3, b.injection), (4, prev), (6, b.history)];
            let name = if let Some(m) = &material {
                entries.push((8, m));
                "finish_cached"
            } else {
                entries.push((2, b.solids));
                "finish_direct"
            };
            Compute::new(d, &shader, name, &[&entries])
        });
        Ok(Self {
            cached,
            terminal,
            generated: None,
        })
    }
}

pub(super) fn encode(
    program: &super::super::graph::LightProgram,
    encoder: &mut wgpu::CommandEncoder,
    (base, logical): (usize, &[WorldPass]),
    select_grid: &impl Fn(&mut wgpu::CommandEncoder, u8),
    ([inject, bounce, accumulate], kernels): ([&Compute; 3], &mut Kernels),
    regions: &[scene::ProbeRegion; 4],
    volume: Volume,
    stats: &mut Statistics,
) -> Result<()> {
    let bounces = volume.bounces;
    for command in &program.commands {
        match *command {
            Command::Copy(i) => select_grid(encoder, i),
            Command::Compute {
                level,
                first,
                last,
                albedo,
                finish,
            } => {
                // One physical XRG kernel may finish several logical GI
                // stages. Preserve the level and the exact covered interval.
                let start = logical
                    .iter()
                    .position(|p| *p == WorldPass::ProbeGrid(level))
                    .ok_or("missing world propagation level")?
                    + 1;
                let end = if finish { bounces + 1 } else { last };
                let _stage = crate::viewport_gpu_timing::deferred::resident(
                    base + start + first as usize,
                    (end + 1 - first) as usize,
                );
                let region = regions[level as usize];
                let [x, y, z] = region.groups(volume);
                if let Some(engine) = &mut kernels.generated {
                    if first != 0 || last != bounces || !finish {
                        return Err("incompatible XRS schedule".into());
                    }
                    engine.level(encoder, level, [x, y, z], bounces, program.slots.as_deref())?;
                    stats.probe_updates += 1;
                    stats.updated_probe_cells += u64::from(region.cells());
                    stats.level_updates[level as usize] += 1;
                    continue;
                }
                let (inject, bounce) = if albedo {
                    let (a, b) = kernels
                        .cached
                        .as_ref()
                        .ok_or("missing XRG material buffer")?;
                    (a, b)
                } else {
                    (inject, bounce)
                };
                let terminal = if finish {
                    kernels
                        .terminal
                        .as_ref()
                        .ok_or("missing XRG history kernel")?
                } else {
                    accumulate
                };
                let kernel = |step: u32| match step {
                    0 => (inject, 0),
                    n if finish && n == last => (terminal, 0),
                    n if n <= bounces => (bounce, ((n - 1) % 2) as usize),
                    _ => (accumulate, 0),
                };
                let mut pass = crate::viewport_gpu_timing::compute_pass(
                    encoder,
                    &wgpu::ComputePassDescriptor {
                        // Preserve the existing GI timestamp category.
                        label: Some(if first == 0 {
                            "inject"
                        } else {
                            kernel(first).0.label
                        }),
                        timestamp_writes: None,
                    },
                );
                for step in first..=last {
                    let (compute, set) = kernel(step);
                    pass.set_pipeline(&compute.pipeline);
                    pass.set_bind_group(0, &compute.groups[set], &[]);
                    pass.dispatch_workgroups(x, y, z);
                }
                if finish || last == bounces + 1 {
                    stats.updated_probe_cells += u64::from(region.cells());
                    stats.probe_updates += 1;
                    stats.level_updates[level as usize] += 1;
                }
            }
        }
    }
    Ok(())
}

pub(super) fn report(start: std::time::Instant, kernels: &Kernels, plan_ns: u128, missed: bool) {
    let ns = start.elapsed().as_nanos();
    static TRACE: OnceLock<bool> = OnceLock::new();
    if *TRACE.get_or_init(|| std::env::var_os("XRACK_XRG_TRACE").is_some()) {
        eprintln!("xrg-lookup,{plan_ns},{}", u8::from(missed));
        eprintln!("xrg-encode,{ns}");
        if let Some(engine) = &kernels.generated {
            engine.trace();
        }
    }
}

// Validate every probe, including grids that happen to be invisible to this
// camera. This extra copy is opt-in and never used by the timing runs.
pub(super) fn capture_path() -> Option<&'static std::path::Path> {
    static PATH: OnceLock<Option<std::path::PathBuf>> = OnceLock::new();
    PATH.get_or_init(|| std::env::var_os("XRACK_XRG_PROBES").map(Into::into))
        .as_deref()
}

pub(super) fn capture(device: &Device, encoder: &mut wgpu::CommandEncoder, history: &Buffer) {
    use std::io::Write;
    let Some(path) = capture_path() else { return };
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("XRG history validation"),
        usage: Use::COPY_DST | Use::MAP_READ,
        size: history.size(),
        mapped_at_creation: false,
    });
    encoder.copy_buffer_to_buffer(history, 0, &readback, 0, history.size());
    let mapped = readback.clone();
    encoder.map_buffer_on_submit(&readback, wgpu::MapMode::Read, .., move |result| {
        let write = || -> std::io::Result<()> {
            result.map_err(std::io::Error::other)?;
            let bytes = mapped
                .slice(..)
                .get_mapped_range()
                .map_err(std::io::Error::other)?;
            std::fs::File::create_new(path)?.write_all(&bytes)
        };
        if let Err(error) = write() {
            eprintln!("XRG history capture failed: {error}");
        }
    });
}
