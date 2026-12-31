//! Resident game effects. Commands are encoded on the caller's device and
//! encoder. Reading a snapshot is optional and never required to spawn children.
use crate::game::vfx as fx;
use crate::renderer::wgpu::{self as w, util::DeviceExt};
use std::sync::{Arc, mpsc};
use w::BufferUsages as Usage;
pub mod art;
#[cfg(not(target_arch = "wasm32"))]
mod bake;
pub mod stage2d;
#[cfg(not(target_arch = "wasm32"))]
pub use bake::{BakeSettings, Baker};
mod director;
mod display;
pub use director::{Diagnosis, Director, EmitterStats, SceneFrame, SceneStats, TraceFilter};
mod draw;
mod flipbook;
mod flow;
pub use flipbook::Flipbook;
mod inputs;
mod lower;
mod meter;
pub use meter::{DeviceProfile, DeviceSample, Interval, IntervalStats, ResidentBytes};
mod player;
mod regions;
pub use regions::{RegionPool, RegionStats};
mod probe;
pub use probe::SlotSample;
mod restore;
pub use draw::{Painter, Projection, Streams, Surface, Upload, Vertex};
pub use lower::shader;
pub use player::{Assets, Backend, Binding, Picture, Player, Preference};
const WORDS: usize = fx::EVENT_WORDS;
const STRIDE: u64 = 4 * WORDS as u64;
const HEADER: u64 = 4 * fx::HEADER_WORDS as u64;
const _: () = assert!(fx::LANES == 15 && STRIDE == 272);

/// Read an external manifest and independently stored pages. The loader
/// can resolve an installed package, a compressed archive or a browser cache.
pub fn load_atlas(
    manifest: &[u8],
    mut read: impl FnMut(&str) -> Result<Vec<u8>, String>,
) -> Result<(crate::game::art2d::Book, crate::game::art2d::Atlas), String> {
    use crate::game::art2d::{Book, Image};
    let book = Book::decode(manifest)?;
    let atlas = book.load(|page| {
        let bytes = read(&page.file)?;
        if !crate::game::asset_id::matches(&page.file, &bytes) {
            return Err("Broken atlas page checksum".into());
        }
        let raster = xrack_assets::decode_png(&bytes)?;
        Image::new(raster.size, raster.rgba)
    })?;
    Ok((book, atlas))
}

fn data(device: &w::Device, label: &'static str, src: &[u32], usage: Usage) -> w::Buffer {
    let bytes: Vec<_> = src.iter().flat_map(|x| x.to_le_bytes()).collect();
    device.create_buffer_init(&w::util::BufferInitDescriptor {
        label: Some(label),
        contents: &bytes,
        usage,
    })
}
fn storage(device: &w::Device, label: &'static str, size: u64) -> w::Buffer {
    device.create_buffer(&w::BufferDescriptor {
        label: Some(label),
        size,
        usage: Usage::STORAGE | Usage::COPY_SRC | Usage::COPY_DST,
        mapped_at_creation: false,
    })
}
pub fn device_limits(device: &w::Device, mut limits: fx::Limits) -> fx::Limits {
    let cap = device.limits();
    let max = cap.max_storage_buffer_binding_size.min(cap.max_buffer_size);
    limits.compute &= cap.max_storage_buffers_per_shader_stage >= 8
        && cap.max_compute_invocations_per_workgroup >= 64
        && cap.max_compute_workgroup_size_x >= 64
        && cap.max_compute_workgroups_per_dimension > 0
        && cap.max_compute_workgroup_storage_size >= 256
        && cap.max_uniform_buffer_binding_size >= 4128;
    // CPU simulation uploads state for the raster passes. It does not
    // dispatch workgroups and must still work without a compute queue.
    let batch = if limits.compute {
        u64::from(cap.max_compute_workgroups_per_dimension) * 64
    } else {
        u64::from(u32::MAX)
    };
    limits.particles = limits.particles.min((max / STRIDE).min(batch) as u32);
    limits.events = limits
        .events
        .min((max.saturating_sub(HEADER) / STRIDE) as u32);
    limits.trails = limits.trails.min((max / 16) as usize);
    limits.volume_cells = limits.volume_cells.min((max / 32).min(batch) as usize);
    limits
}

/// One owner records the simulation. Any number of 2D and 3D draws may consume
/// the committed buffers without advancing the clock a second time.
pub struct GpuSystem {
    device: w::Device,
    program: Arc<fx::Compiled>,
    tick: u64,
    config: w::Buffer,
    tables: w::Buffer,
    data_offsets: Vec<u64>,
    live_data: std::collections::BTreeMap<usize, fx::DataGrid>,
    particles: w::Buffer,
    events: w::Buffer,
    requests: w::Buffer,
    scratch: w::Buffer,
    trails: w::Buffer,
    empty: w::Buffer,
    values: Vec<fx::V4>,
    admissions: Vec<u32>,
    flow: Option<flow::Fluid>,
    pipeline: [w::ComputePipeline; 5],
    layout: w::BindGroupLayout,
}
impl GpuSystem {
    pub fn new(device: &w::Device, program: Arc<fx::Compiled>) -> Result<Self, String> {
        let limits = device_limits(device, program.capacities);
        if !limits.compute
            || limits.particles < program.count
            || limits.events < program.event_capacity
            || limits.trails < program.trail_points
        {
            return Err("Effect exceeds this GPU's limits. Compile with device_limits or use the headless instance.".into());
        }
        let n = u64::from(program.count.max(1));
        let config_data = lower::constants(&program, &program.scene, &program.fields)?;
        Self::check_tables(device, &config_data)?;
        let source = shader(&program)?;
        let module =
            w::naga::front::wgsl::parse_str(&source).map_err(|e| e.emit_to_string(&source))?;
        w::naga::valid::Validator::new(
            w::naga::valid::ValidationFlags::all(),
            w::naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .map_err(|e| e.emit_to_string(&source))?;
        let module = device.create_shader_module(w::ShaderModuleDescriptor {
            label: Some("XRack effect graph"),
            source: w::ShaderSource::Wgsl(source.into()),
        });
        let entries: Vec<_> = (0u32..=8)
            .map(|binding| w::BindGroupLayoutEntry {
                binding,
                visibility: w::ShaderStages::COMPUTE,
                ty: w::BindingType::Buffer {
                    ty: if binding == 0 {
                        w::BufferBindingType::Uniform
                    } else {
                        w::BufferBindingType::Storage {
                            read_only: binding < 4,
                        }
                    },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            })
            .collect();
        let layout = device.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
            label: Some("Effect state"),
            entries: &entries,
        });
        let pl = device.create_pipeline_layout(&w::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = [
            "route",
            "simulate",
            "local_offsets",
            "block_offsets",
            "scatter",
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
            device: device.clone(),
            values: program.uniforms(),
            admissions: program.admissions(program.count),
            flow: program
                .flow
                .as_ref()
                .map(|p| flow::Fluid::new(device, p, &program.scene))
                .transpose()?,
            tick: 0,
            layout,
            pipeline,
            config: data(device, "Effect emitters", &config_data.0, Usage::STORAGE),
            tables: data(
                device,
                "Effect colliders and fields",
                &config_data.1,
                Usage::STORAGE | Usage::COPY_DST,
            ),

            data_offsets: Self::offsets(&program, &config_data.1, program.scene.shapes.len()),
            live_data: Default::default(),
            particles: storage(device, "Effect state", n * STRIDE),
            events: storage(
                device,
                "Effect channels",
                HEADER + u64::from(program.event_capacity) * STRIDE,
            ),
            requests: storage(device, "Birth slots", n * 16),
            scratch: storage(
                device,
                "Serial numbers and block offsets",
                (128 + n.div_ceil(64)) * 4,
            ),
            trails: storage(
                device,
                "Ribbon positions",
                program.trail_points.max(1) as u64 * 16,
            ),
            empty: storage(device, "No external events", STRIDE),
            program,
        })
    }
    pub fn program(&self) -> &Arc<fx::Compiled> {
        &self.program
    }
    pub fn tick(&self) -> u64 {
        self.tick
    }
    fn check_tables(d: &w::Device, tables: &(Vec<u32>, Vec<u32>)) -> Result<(), String> {
        let limit = d
            .limits()
            .max_storage_buffer_binding_size
            .min(d.limits().max_buffer_size);
        if 4 * tables.0.len().max(tables.1.len()) as u64 > limit {
            return Err("Effect lookup table exceeds the adapter binding limit".into());
        }
        Ok(())
    }
    pub fn set_scene(
        &mut self,
        scene: fx::Scene,
        fields: &[(String, fx::VectorField)],
    ) -> Result<(), String> {
        let scene = fx::Scene::new(scene.shapes)?;
        if !self
            .program
            .fields
            .iter()
            .map(|p| &p.0)
            .eq(fields.iter().map(|p| &p.0))
        {
            return Err("Vector field bindings changed".into());
        }
        for f in fields {
            f.1.validate()?
        }
        let mut tables = lower::constants(&self.program, &scene, fields)?;
        Self::check_tables(&self.device, &tables)?;
        self.data_offsets = Self::offsets(&self.program, &tables.1, scene.shapes.len());
        for (&index, grid) in &self.live_data {
            let start = (self.data_offsets[index] / 4) as usize;
            for (slot, value) in tables.1[start..]
                .iter_mut()
                .zip(grid.values.iter().flatten())
            {
                *slot = value.to_bits();
            }
        }

        if let (Some(flow), Some(p)) = (&mut self.flow, &self.program.flow) {
            flow.scene(&self.device, p, &scene);
        }
        self.config = data(&self.device, "Effect emitters", &tables.0, Usage::STORAGE);
        self.tables = data(
            &self.device,
            "Effect colliders and fields",
            &tables.1,
            Usage::STORAGE | Usage::COPY_DST,
        );
        Ok(())
    }
    pub fn parameter(&mut self, name: &str, value: fx::V4) -> Result<(), String> {
        if !value.into_iter().all(|v| v.is_finite() && v.abs() <= 1e7) {
            return Err("Invalid effect parameter".into());
        }
        self.program.check_parameter(name, value)?;
        let id = self
            .program
            .parameter(name)
            .ok_or_else(|| format!("Unknown parameter '{name}'"))?;
        self.values[id] = value;
        Ok(())
    }
    pub fn volume_buffer(&self) -> Option<&w::Buffer> {
        self.flow.as_ref().map(|v| &v.cells)
    }

    fn offsets(program: &fx::Compiled, words: &[u32], shapes: usize) -> Vec<u64> {
        let base = shapes + program.fields.len();
        (0..program.tables.len())
            .map(|i| 4 * u64::from(words[16 * (base + i) + 3]))
            .collect()
    }
    fn upload_values(
        &self,
        encoder: &mut w::CommandEncoder,
        index: usize,
        first: u32,
        values: &[fx::V4],
    ) {
        let words: Vec<u32> = values.iter().flatten().map(|v| v.to_bits()).collect();
        let staging = data(&self.device, "Effect data update", &words, Usage::COPY_SRC);
        encoder.copy_buffer_to_buffer(
            &staging,
            0,
            &self.tables,
            self.data_offsets[index] + 16 * u64::from(first),
            staging.size(),
        );
    }

    /// Fetch a typed slice for this system's current simulation boundary.
    pub fn pull(
        &mut self,
        encoder: &mut w::CommandEncoder,
        name: &str,
        provider: &mut (impl fx::DataInterface + ?Sized),
    ) -> Result<(), String> {
        let write = self.program.read_data(name, self.tick, provider)?;
        self.write_data(encoder, &write)
    }
    /// Record the copy at the command boundary. A later write to the same
    /// grid can share this encoder without changing the previous tick.
    pub fn write_data(
        &mut self,
        encoder: &mut w::CommandEncoder,
        update: &fx::DataWrite,
    ) -> Result<(), String> {
        let (index, grid) = self.program.grid(&update.name)?;
        update.validate(grid)?;
        let entry = self.live_data.entry(index).or_insert_with(|| grid.clone());
        update.apply(entry)?;
        let values = update.values.iter().map(|v| v.values()).collect::<Vec<_>>();
        self.upload_values(encoder, index, update.first, &values);
        Ok(())
    }
    pub fn admit(&mut self, slots: u32) {
        self.admissions = self.program.admissions(slots);
    }
    pub fn inject(&mut self, jet: fx::Injection) -> Result<(), String> {
        self.flow
            .as_mut()
            .ok_or("No fluid simulation in this effect")?
            .inject(jet)
    }
    pub fn reset(&mut self, encoder: &mut w::CommandEncoder) {
        for (&index, _) in &self.live_data {
            self.upload_values(encoder, index, 0, self.program.tables[index].values());
        }
        self.live_data.clear();

        if let Some(flow) = &mut self.flow {
            flow.reset(encoder);
        }
        for b in [
            &self.particles,
            &self.events,
            &self.scratch,
            &self.requests,
            &self.trails,
        ] {
            encoder.clear_buffer(b, 0, None);
        }
        self.tick = 0;
    }
    pub fn particle_buffer(&self) -> &w::Buffer {
        &self.particles
    }
    pub fn trail_buffer(&self) -> &w::Buffer {
        &self.trails
    }
    /// Use a fresh uniform and inbox per tick so multiple steps can be
    /// recorded into a single command buffer without aliasing a queue write.
    pub fn step(
        &mut self,
        encoder: &mut w::CommandEncoder,
        events: &[fx::Event],
    ) -> Result<(), String> {
        let p = &self.program;
        if events.len() > p.event_capacity as usize
            || events
                .iter()
                .any(|e| !e.valid(p) || e.particle.tag[0] != u32::MAX)
        {
            return Err("Invalid or oversized external particle event batch".into());
        }
        let dt = p.step();
        let mut words = vec![
            self.tick as u32,
            events.len() as u32,
            p.count,
            p.event_capacity,
        ];
        words.extend(
            [
                dt,
                self.tick as f32 * dt,
                if p.space == fx::Space::Canvas { 1. } else { 0. },
                0.,
            ]
            .map(f32::to_bits),
        );
        for v in &self.values {
            words.extend(v.map(f32::to_bits));
        }
        words.resize(8 + 128 * 4, 0);
        for (e, &limit) in p.emitters.iter().zip(&self.admissions) {
            words.extend([e.births(self.tick, p.frequency), limit, 0, 0]);
        }
        words.resize(8 + 256 * 4, 0);
        let params = data(&self.device, "Effect tick", &words, Usage::UNIFORM);
        let input = (!events.is_empty()).then(|| {
            data(
                &self.device,
                "Game event inbox",
                &events
                    .iter()
                    .flat_map(|e| e.particle.words())
                    .collect::<Vec<_>>(),
                Usage::STORAGE,
            )
        });
        let entries: Vec<_> = [
            &params,
            &self.config,
            &self.tables,
            input.as_ref().unwrap_or(&self.empty),
            &self.particles,
            &self.events,
            &self.requests,
            &self.scratch,
            &self.trails,
        ]
        .into_iter()
        .enumerate()
        .map(|(i, b)| w::BindGroupEntry {
            binding: i as u32,
            resource: b.as_entire_binding(),
        })
        .collect();
        let bind = self.device.create_bind_group(&w::BindGroupDescriptor {
            layout: &self.layout,
            label: Some("Effect graph inputs"),
            entries: &entries,
        });
        // Keep the previous event count until the allocator consumes it.
        encoder.clear_buffer(&self.events, 0, Some(16));
        encoder.clear_buffer(&self.events, 20, Some(12));
        let mut pass = encoder.begin_compute_pass(&w::ComputePassDescriptor {
            label: Some("Simulate effect graph"),
            timestamp_writes: None,
        });
        pass.set_bind_group(0, &bind, &[]);
        let groups = p.count.div_ceil(64);
        for (pipeline, count) in
            self.pipeline
                .iter()
                .zip([p.emitters.len() as u32, groups, groups, 1, groups])
        {
            if count > 0 {
                pass.set_pipeline(pipeline);
                pass.dispatch_workgroups(count, 1, 1);
            }
        }
        drop(pass);
        if let Some(flow) = &mut self.flow {
            flow.step(
                &self.device,
                encoder,
                p,
                &self.values,
                &self.particles,
                self.tick,
            );
        }
        self.tick += 1;
        Ok(())
    }
    /// Copy just the channel queue for ECS events, or include particle state
    /// and trails for tools. Mapping begins only after the caller submits.
    pub fn snapshot(&self, encoder: &mut w::CommandEncoder, inspect: bool) -> Readback {
        let len = self.events.size()
            + if inspect {
                self.particles.size() + self.trails.size()
            } else {
                0
            };
        let buffer = self.device.create_buffer(&w::BufferDescriptor {
            label: Some("Effect event staging"),
            size: len,
            usage: Usage::MAP_READ | Usage::COPY_DST,
            mapped_at_creation: false,
        });
        let mut at = 0;
        for src in [&self.events, &self.particles, &self.trails] {
            encoder.copy_buffer_to_buffer(src, 0, &buffer, at, src.size());
            at += src.size();
            if !inspect {
                break;
            }
        }
        Readback {
            tick: self.tick.saturating_sub(1),
            buffer,
            program: self.program.clone(),
            inspect,
        }
    }
}
pub struct Readback {
    tick: u64,
    buffer: w::Buffer,
    program: Arc<fx::Compiled>,
    inspect: bool,
}
#[derive(Debug)]
pub struct Capture {
    pub tick: fx::Tick,
    pub particles: Vec<fx::Particle>,
    pub trails: Vec<fx::TrailPoint>,
}
impl Capture {
    pub fn publish(&self, bus: &mut fx::Bus, id: fx::Source) {
        bus.publish_gpu(id, self.tick.index, &self.tick.events);
    }
}
pub struct Pending {
    readback: Readback,
    status: mpsc::Receiver<Result<(), w::BufferAsyncError>>,
}
impl Readback {
    pub fn on_submit(self, encoder: &w::CommandEncoder) -> Pending {
        let (send, status) = mpsc::sync_channel(1);
        encoder.map_buffer_on_submit(&self.buffer, w::MapMode::Read, .., move |r| {
            let _ = send.send(r);
        });
        Pending {
            readback: self,
            status,
        }
    }

    pub fn map(self) -> Pending {
        let (send, status) = mpsc::sync_channel(1);
        self.buffer.slice(..).map_async(w::MapMode::Read, move |r| {
            let _ = send.send(r);
        });
        Pending {
            readback: self,
            status,
        }
    }
    fn decode(&self) -> Result<Capture, String> {
        let bytes = self
            .buffer
            .slice(..)
            .get_mapped_range()
            .map_err(|e| e.to_string())?;
        let words: Vec<_> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .copied()
            .map(u32::from_le_bytes)
            .collect();
        let stats = fx::Statistics::from_words(
            words[..fx::HEADER_WORDS]
                .try_into()
                .map_err(|_| "Malformed effect header")?,
        );
        if stats.events > self.program.event_capacity {
            return Err("Invalid effect queue length".into());
        }
        let parse = |at| {
            fx::Particle::from_words(&words[at..at + WORDS])
                .ok_or_else(|| "Malformed particle data".to_string())
        };
        let events = (0..stats.events as usize)
            .map(|i| {
                Ok(fx::Event {
                    particle: parse(fx::HEADER_WORDS + WORDS * i)?,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let mut particles = Vec::new();
        let mut trails = Vec::new();
        if self.inspect {
            let start = fx::HEADER_WORDS + self.program.event_capacity as usize * WORDS;
            for i in 0..self.program.count as usize {
                particles.push(parse(start + i * WORDS)?);
            }
            let base = start + self.program.count.max(1) as usize * WORDS;
            for &v in &words[base..].as_chunks::<4>().0[..self.program.trail_points] {
                let [x, y, z, width] = v.map(f32::from_bits);
                trails.push(fx::TrailPoint {
                    position: [x, y, z],
                    width,
                });
            }
        }
        drop(bytes);
        self.buffer.unmap();
        Ok(Capture {
            tick: fx::Tick {
                index: self.tick,
                events,
                stats,
            },
            particles,
            trails,
        })
    }
}
impl Pending {
    pub fn poll(&mut self) -> Result<Option<Capture>, String> {
        match self.status.try_recv() {
            Ok(Ok(())) => self.readback.decode().map(Some),
            Ok(Err(e)) => Err(e.to_string()),
            Err(mpsc::TryRecvError::Empty) => Ok(None),
            Err(mpsc::TryRecvError::Disconnected) => Err("Effect readback already consumed".into()),
        }
    }
}
