//! Independent storage producers are the only asynchronous work currently
//! accepted. A result is private until join. No graphics input is borrowed.
use super::*;
#[derive(Clone)]
pub struct ComputeLane {
    pub(super) device: wgpu::Device,
    pub(super) queue: wgpu::Queue,
    #[cfg(all(
        target_arch = "x86_64",
        any(target_os = "windows", target_os = "linux")
    ))]
    pub(super) native: Option<super::vulkan::Lane>,
}

pub(crate) async fn request(
    adapter: &wgpu::Adapter,
    desc: wgpu::DeviceDescriptor<'_>,
    allow: bool,
) -> Result<(wgpu::Device, wgpu::Queue, Option<ComputeLane>), String> {
    #[cfg(all(
        target_arch = "x86_64",
        any(target_os = "windows", target_os = "linux")
    ))]
    if allow && let Some((device, queue, lane)) = super::vulkan::open(adapter, &desc) {
        let compute = ComputeLane {
            device: device.clone(),
            queue: queue.clone(),
            native: Some(lane),
        };
        return Ok((device, queue, Some(compute)));
    }
    let (device, queue) = crate::scene3d::ray::device(adapter, desc).await?;
    let compute = allow.then(|| ComputeLane::serial(&device, &queue));
    Ok((device, queue, compute))
}

enum Work {
    Serial(wgpu::Buffer),
    #[cfg(all(
        target_arch = "x86_64",
        any(target_os = "windows", target_os = "linux")
    ))]
    Async(super::vulkan::Flight),
}
pub struct Producer {
    queue: wgpu::Queue,
    work: Work,
}
impl Producer {
    pub fn independent(&self) -> bool {
        !matches!(self.work, Work::Serial(_))
    }
    /// Call after submitting independent graphics work, before the first
    /// dependent encoder. The queue wait does not block the recording thread.
    pub fn join(self) -> Result<wgpu::Buffer, String> {
        match self.work {
            Work::Serial(buffer) => Ok(buffer),
            #[cfg(all(
                target_arch = "x86_64",
                any(target_os = "windows", target_os = "linux")
            ))]
            Work::Async(job) => job.join(&self.queue),
        }
    }
}

impl ComputeLane {
    /// Allocate graph imports and register a TimedArena on this lane's device.
    pub fn gpu(&self) -> (&wgpu::Device, &wgpu::Queue) {
        (&self.device, &self.queue)
    }
    pub fn serial(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        Self {
            device: device.clone(),
            queue: queue.clone(),
            #[cfg(all(
                target_arch = "x86_64",
                any(target_os = "windows", target_os = "linux")
            ))]
            native: None,
        }
    }
    pub fn independent(&self) -> bool {
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        ))]
        {
            self.native.is_some()
        }
        #[cfg(not(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        )))]
        {
            false
        }
    }
    pub(super) fn compile(
        &self,
        plan: &Plan,
        producer: usize,
        source: &str,
        groups: [u32; 3],
    ) -> Result<(u64, Vec<u32>), String> {
        use wgpu::naga::{self, AddressSpace, ShaderStage, TypeInner};
        let stage = plan
            .passes
            .iter()
            .find(|p| p.index == producer)
            .ok_or("producer is not live")?;
        if stage.pipe != Pipe::Compute
            || !stage.dependencies.is_empty()
            || stage.barriers.len() != 1
        {
            return Err("only independent one-buffer producers are eligible".into());
        }
        let output = &stage.barriers[0];
        let life = plan
            .lifetime(output.resource)
            .ok_or("missing producer output")?;
        let size = life.bytes;
        let limits = self.device.limits();
        if output.to != Access::StorageWrite
            || output.range != (0..size)
            || life.slot.and_then(|i| plan.slots.get(i)) != Some(&Kind::Buffer { bytes: size })
            || size < 4
            || !size.is_multiple_of(4)
            || size
                > limits
                    .max_storage_buffer_binding_size
                    .min(limits.max_buffer_size)
            || groups
                .iter()
                .any(|&g| g == 0 || g > limits.max_compute_workgroups_per_dimension)
        {
            return Err("invalid independent storage extent".into());
        }
        let m = naga::front::wgsl::parse_str(source).map_err(|e| e.emit_to_string(source))?;
        let info = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&m)
        .map_err(|e| e.emit_to_string(source))?;
        let [entry] = m.entry_points.as_slice() else {
            return Err("expected exactly one main entry".into());
        };
        let [x, y, z] = entry.workgroup_size;
        if entry.stage != ShaderStage::Compute
            || entry.name != "main"
            || !m.overrides.is_empty()
            || entry.workgroup_size_overrides.is_some()
            || x > limits.max_compute_workgroup_size_x
            || y > limits.max_compute_workgroup_size_y
            || z > limits.max_compute_workgroup_size_z
            || x.saturating_mul(y).saturating_mul(z) > limits.max_compute_invocations_per_workgroup
        {
            return Err("invalid producer workgroup".into());
        }
        let (id, var) = m.global_variables.iter().next().ok_or("missing output")?;
        if m.global_variables.len() != 1
            || var.binding
                != Some(naga::ResourceBinding {
                    group: 0,
                    binding: 0,
                })
            || !matches!(var.space,AddressSpace::Storage{access} if access.contains(naga::StorageAccess::STORE))
            || !matches!(m.types[var.ty].inner,TypeInner::Array{base,size:naga::ArraySize::Dynamic,stride:4} if m.types[base].inner==TypeInner::Scalar(naga::Scalar::U32))
            || info.get_entry_point(0)[id].is_empty()
        {
            return Err("expected one writable array<u32>".into());
        }

        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        ))]
        if self.native.is_some() && plan.passes.iter().any(|p| p.waits.contains(&producer)) {
            use naga::{back::spv, proc::BoundsCheckPolicy};
            let mut options = spv::Options::default();
            options.bounds_check_policies.index = BoundsCheckPolicy::ReadZeroSkipWrite;
            options.bounds_check_policies.buffer = BoundsCheckPolicy::ReadZeroSkipWrite;
            let words = spv::write_vec(
                &m,
                &info,
                &options,
                Some(&spv::PipelineOptions {
                    shader_stage: ShaderStage::Compute,
                    entry_point: "main".into(),
                }),
            )
            .map_err(|e| e.to_string())?;

            return Ok((size, words));
        }
        Ok((size, Vec::new()))
    }
    /// Dispatch an independent WGSL producer with one group-zero binding-zero
    /// array<u32>. No borrowed resources, external writes, or indirect commands.
    /// Device creation and storage initialization are not on the hot draw path.
    pub fn launch(
        &self,
        plan: &Plan,
        producer: usize,
        source: &str,
        groups: [u32; 3],
    ) -> Result<Producer, String> {
        let (size, _words) = self.compile(plan, producer, source, groups)?;
        let d = &self.device;
        let buffer = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("XRG private producer"),
            size,
            mapped_at_creation: false,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_SRC
                | wgpu::BufferUsages::COPY_DST,
        });
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        ))]
        if let Some(lane) = &self.native
            && plan.passes.iter().any(|p| p.waits.contains(&producer))
        {
            // Bring wgpu's initialization tracker up to date before lending a
            // fresh buffer to a foreign command pool. Never race a lazy clear.
            let mut encoder = d.create_command_encoder(&Default::default());
            encoder.clear_buffer(&buffer, 0, None);
            let index = self.queue.submit([encoder.finish()]);
            d.poll(wgpu::PollType::Wait {
                submission_index: Some(index),
                timeout: None,
            })
            .map_err(|e| e.to_string())?;
            let job = super::vulkan::Flight::launch(lane.clone(), d, buffer, &_words, groups)?;
            return Ok(Producer {
                queue: self.queue.clone(),
                work: Work::Async(job),
            });
        }
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("XRG serial producer"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let pipeline = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: None,
            layout: None,
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        });
        let mut encoder = d.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(groups[0], groups[1], groups[2]);
        }
        self.queue.submit([encoder.finish()]);
        Ok(Producer {
            queue: self.queue.clone(),
            work: Work::Serial(buffer),
        })
    }
}
