//! Grid transfer and pressure projection on the same command stream as the
//! particle stages. Both the previous and solved voxel states stay resident.
use super::{Usage, data, fx, storage, w};
const WORDS: usize = (10 + 64 * 3 + 128 * 2) * 4;

pub(super) struct Fluid {
    pub cells: w::Buffer,
    tmp: w::Buffer,
    pressure: [w::Buffer; 2],
    mask: w::Buffer,
    deposits: w::Buffer,
    pipelines: [w::ComputePipeline; 7],
    vortex: w::Buffer,
    layout: w::BindGroupLayout,
    queued: Vec<fx::Injection>,
}

fn params(
    device: &w::Device,
    program: &fx::Compiled,
    plan: &fx::FlowPlan,
    jets: &[fx::Injection],
    tick: u64,
    substep: u32,
) -> w::Buffer {
    let m = &plan.medium;
    let g = &m.grid;
    let [x, y, z] = g.size;
    let mut words = vec![
        x,
        y,
        z,
        plan.cells as u32,
        program.count,
        jets.len() as u32,
        0,
        0,
    ];
    let row = |[x, y, z]: fx::V3, a: f32| [x, y, z, a].map(f32::to_bits);
    let profile = m.transport;
    let dt = program.step() / profile.substeps as f32;
    words.extend(row(g.origin, dt));
    words.extend(row(g.step, m.speed_limit));
    words.extend(row(m.wind, m.drag));
    words.extend(row(m.buoyancy, m.dissipation));
    words.extend([m.ignition, m.reaction, m.heat_yield, m.soot_yield].map(f32::to_bits));
    words.extend([m.cooling, m.confinement, m.turbulence, m.wave_number].map(f32::to_bits));
    words.extend(
        [
            profile.viscosity,
            profile.diffusivity,
            profile.expansion,
            profile.edge_loss,
        ]
        .map(f32::to_bits),
    );
    words.extend([program.step(), profile.substeps as f32, 0., 0.].map(f32::to_bits));
    words[6] = ((tick % 1_000_000) as f32 * program.step() + substep as f32 * dt).to_bits();
    words[7] = match profile.method {
        fx::Advection::Euler => 0,
        fx::Advection::Midpoint => 1,
        fx::Advection::MacCormack => 2,
    };
    for jet in jets {
        words.extend(row(jet.center, jet.radius));
        words.extend(row(jet.acceleration, jet.density));
        words.extend([jet.heat.to_bits(), jet.fuel.to_bits(), 0, 0]);
    }
    words.resize(4 * (10 + 64 * 3), 0);
    for c in &plan.channels {
        words.extend([c.density, c.heat, c.fuel, c.momentum].map(f32::to_bits));
        words.extend([c.drag.to_bits(), 0, 0, 0]);
    }
    words.resize(WORDS, 0);
    data(device, "Medium controls", &words, Usage::UNIFORM)
}

fn obstacles(device: &w::Device, plan: &fx::FlowPlan, scene: &fx::Scene) -> w::Buffer {
    let words = plan
        .obstacles(scene)
        .into_iter()
        .flat_map(|s| [0, s])
        .collect::<Vec<_>>();
    data(
        device,
        "Fluid obstacles and divergence",
        &words,
        Usage::STORAGE,
    )
}
impl Fluid {
    pub fn new(device: &w::Device, plan: &fx::FlowPlan, scene: &fx::Scene) -> Result<Self, String> {
        let limits = device.limits();
        let n = plan.cells as u64;
        if (n * 32).max(plan.auxiliary_bytes())
            > limits
                .max_storage_buffer_binding_size
                .min(limits.max_buffer_size)
            || n.div_ceil(64) > u64::from(limits.max_compute_workgroups_per_dimension)
            || limits.max_uniform_buffer_binding_size < (4 * WORDS) as u64
        {
            return Err("Fluid grid exceeds the device limits".into());
        }
        let source = include_str!("flow.wgsl");
        let parsed =
            w::naga::front::wgsl::parse_str(source).map_err(|e| e.emit_to_string(source))?;
        w::naga::valid::Validator::new(
            w::naga::valid::ValidationFlags::all(),
            w::naga::valid::Capabilities::all(),
        )
        .validate(&parsed)
        .map_err(|e| e.emit_to_string(source))?;
        let module = device.create_shader_module(w::ShaderModuleDescriptor {
            label: Some("Grid simulation"),
            source: w::ShaderSource::Wgsl(source.into()),
        });
        let entries = (0..=8)
            .map(|binding| w::BindGroupLayoutEntry {
                binding,
                visibility: w::ShaderStages::COMPUTE,
                count: None,
                ty: w::BindingType::Buffer {
                    ty: if binding == 0 {
                        w::BufferBindingType::Uniform
                    } else {
                        w::BufferBindingType::Storage {
                            read_only: binding == 3,
                        }
                    },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
            })
            .collect::<Vec<_>>();
        let layout = device.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
            label: Some("Fluid grid"),
            entries: &entries,
        });
        let pl = device.create_pipeline_layout(&w::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipelines = [
            "couple",
            "advect",
            "divergence",
            "relax",
            "project",
            "rotation",
            "predict",
        ]
        .map(|entry| {
            device.create_compute_pipeline(&w::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&pl),
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        });
        Ok(Self {
            cells: storage(device, "Resolved flow", n * 32),
            tmp: storage(device, "Advected flow", n * 32),
            pressure: std::array::from_fn(|_| storage(device, "Fluid pressure", 4 * n)),
            mask: obstacles(device, plan, scene),
            deposits: storage(device, "Particle deposits", 24 * n),
            vortex: storage(
                device,
                "Curl and MacCormack prediction",
                plan.auxiliary_bytes(),
            ),
            layout,
            pipelines,
            queued: vec![],
        })
    }
    pub fn scene(&mut self, d: &w::Device, p: &fx::FlowPlan, s: &fx::Scene) {
        self.mask = obstacles(d, p, s);
    }
    pub fn inject(&mut self, jet: fx::Injection) -> Result<(), String> {
        jet.validate()?;
        if self.queued.len() >= 32 {
            return Err("Too many fluid injections per tick".into());
        }
        self.queued.push(jet);
        Ok(())
    }
    pub fn reset(&mut self, encoder: &mut w::CommandEncoder) {
        encoder.clear_buffer(&self.cells, 0, None);
        self.queued.clear();
    }
    pub fn step(
        &mut self,
        device: &w::Device,
        encoder: &mut w::CommandEncoder,
        program: &fx::Compiled,
        values: &[fx::V4],
        particles: &w::Buffer,
        tick: u64,
    ) {
        let Some(plan) = &program.flow else {
            return;
        };
        let jets = plan.sources(values, &self.queued);
        self.queued.clear();
        encoder.clear_buffer(&self.deposits, 0, None);
        for substep in 0..plan.medium.transport.substeps {
            let uniform = params(device, program, plan, &jets, tick, substep);
            encoder.clear_buffer(&self.pressure[0], 0, None);
            let groups = [0, 1].map(|i| {
                let entries = [
                    &uniform,
                    &self.cells,
                    &self.tmp,
                    &self.pressure[i],
                    &self.pressure[1 - i],
                    &self.mask,
                    &self.deposits,
                    particles,
                    &self.vortex,
                ]
                .into_iter()
                .enumerate()
                .map(|(binding, b)| w::BindGroupEntry {
                    binding: binding as u32,
                    resource: b.as_entire_binding(),
                })
                .collect::<Vec<_>>();
                device.create_bind_group(&w::BindGroupDescriptor {
                    label: Some("Fluid tick"),
                    layout: &self.layout,
                    entries: &entries,
                })
            });
            let n = (plan.cells as u32).div_ceil(64);
            let mut pass = encoder.begin_compute_pass(&w::ComputePassDescriptor {
                label: Some("Advection, reaction and pressure"),
                timestamp_writes: None,
            });
            pass.set_bind_group(0, &groups[0], &[]);
            if plan.medium.confinement > 0. {
                pass.set_pipeline(&self.pipelines[5]);
                pass.dispatch_workgroups(n, 1, 1);
            }
            if substep == 0 && program.count > 0 {
                pass.set_pipeline(&self.pipelines[0]);
                pass.dispatch_workgroups(program.count.div_ceil(64), 1, 1);
            }

            if plan.medium.transport.method == fx::Advection::MacCormack {
                pass.set_pipeline(&self.pipelines[6]);
                pass.dispatch_workgroups(n, 1, 1);
            }
            for pipeline in &self.pipelines[1..=2] {
                pass.set_pipeline(pipeline);
                pass.dispatch_workgroups(n, 1, 1);
            }
            pass.set_pipeline(&self.pipelines[3]);
            for i in 0..plan.medium.iterations as usize {
                pass.set_bind_group(0, &groups[i % 2], &[]);
                pass.dispatch_workgroups(n, 1, 1);
            }
            pass.set_bind_group(0, &groups[plan.medium.iterations as usize % 2], &[]);
            pass.set_pipeline(&self.pipelines[4]);
            pass.dispatch_workgroups(n, 1, 1);
        }
    }
}

impl Fluid {
    pub(super) fn resident_bytes(&self) -> u64 {
        self.cells.size()
            + self.tmp.size()
            + self.pressure[0].size()
            + self.pressure[1].size()
            + self.mask.size()
            + self.deposits.size()
            + self.vortex.size()
    }
}
