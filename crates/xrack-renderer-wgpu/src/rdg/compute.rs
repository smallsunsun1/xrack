//! Compute submissions own private output and read-only input snapshots.
//! External handles stay on the primary queue until the explicit join.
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
    #[cfg(all(target_arch = "x86_64", target_os = "windows"))]
    pub(super) direct: Option<super::directx::Lane>,
}

pub(crate) type DeviceQueues = (wgpu::Device, wgpu::Queue, ComputeLane);

pub(crate) async fn request(
    adapter: &wgpu::Adapter,
    desc: &wgpu::DeviceDescriptor<'_>,
    allow: bool,
    _extensions: &[&'static std::ffi::CStr],
) -> Result<DeviceQueues, wgpu::RequestDeviceError> {
    #[cfg(all(
        target_arch = "x86_64",
        any(target_os = "windows", target_os = "linux")
    ))]
    if allow || !_extensions.is_empty() {
        let opened = super::vulkan::open(adapter, desc, allow, _extensions).or_else(|| {
            // Preserve optional extension support on a driver that rejects
            // a second queue. Never weaken the requested feature chain.
            if allow && !_extensions.is_empty() {
                super::vulkan::open(adapter, desc, false, _extensions)
            } else {
                None
            }
        });
        if let Some((device, queue, native)) = opened {
            let compute = ComputeLane {
                native,
                ..ComputeLane::serial(&device, &queue)
            };
            return Ok((device, queue, compute));
        }
    }
    let (device, queue) = adapter.request_device(desc).await?;
    let compute = ComputeLane::serial(&device, &queue);
    #[cfg(all(target_arch = "x86_64", target_os = "windows"))]
    let compute = ComputeLane {
        direct: allow.then(|| super::directx::Lane::open(&device)).flatten(),
        ..compute
    };
    Ok((device, queue, compute))
}

enum Work {
    Serial(wgpu::Buffer),
    #[cfg(all(
        target_arch = "x86_64",
        any(target_os = "windows", target_os = "linux")
    ))]
    Async(super::vulkan::Flight),
    #[cfg(all(target_arch = "x86_64", target_os = "windows"))]
    Dx12(super::directx::Flight),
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
            #[cfg(all(target_arch = "x86_64", target_os = "windows"))]
            Work::Dx12(job) => job.join(&self.queue),
        }
    }
}

impl crate::Renderer {
    /// Compile a linked graph for this renderer. Managed compute kernels and
    /// image filters share the device negotiated at renderer creation.
    /// The staging budget bounds private copies. Zero forces serial recording.
    pub fn prepare_graph(
        &self,
        graph: &FrameGraph,
        limit: Option<u64>,
        staging: u64,
    ) -> Result<OverlapArena, String> {
        TimedArena::new(&self.device, &self.queue, graph, limit)?
            .into_automatic(&self.compute, staging)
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
            #[cfg(all(target_arch = "x86_64", target_os = "windows"))]
            direct: None,
        }
    }
    pub fn independent(&self) -> bool {
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        ))]
        {
            #[cfg(target_os = "windows")]
            if self.direct.is_some() {
                return true;
            }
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
        in_place: bool,
        inputs: &[u64],
        offload: bool,
    ) -> Result<(u64, Vec<u32>), String> {
        use wgpu::naga::{self, AddressSpace, ShaderStage, TypeInner};
        let stage = plan
            .passes
            .iter()
            .find(|p| p.index == producer)
            .ok_or("producer is not live")?;
        if stage.pipe != Pipe::Compute
            || (in_place && stage.dependencies.is_empty())
            || stage.uses.len() != 1 + inputs.len()
        {
            return Err("expected one storage version at the requested queue boundary".into());
        }
        let output = stage
            .uses
            .iter()
            .find(|u| u.access.writes())
            .ok_or("missing storage output")?;
        let life = plan
            .lifetime(output.resource)
            .ok_or("missing producer output")?;
        let size = life.bytes;
        let limits = self.device.limits();
        let access = if in_place {
            Access::StorageReadWrite
        } else {
            Access::StorageWrite
        };
        if output.access != access
            || output.range.start != 0
            || !matches!(output.range.end,n if n==size||n==u64::MAX)
            || inputs.len() + 1 > limits.max_storage_buffers_per_shader_stage as usize
            || inputs.len() + 1 > limits.max_bindings_per_bind_group as usize
            || inputs.iter().any(|&bytes| {
                bytes < 4
                    || !bytes.is_multiple_of(4)
                    || bytes
                        > limits
                            .max_storage_buffer_binding_size
                            .min(limits.max_buffer_size)
            })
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
            naga::valid::Capabilities::SHADER_FLOAT16_IN_FLOAT32,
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
        if m.global_variables.len() != 1 + inputs.len() {
            return Err("producer shader and declared bindings differ".into());
        }
        let mut seen = BTreeSet::new();
        for (id, var) in m.global_variables.iter() {
            let b = var.binding.as_ref().ok_or("expected storage binding")?;
            let AddressSpace::Storage { access } = var.space else {
                return Err("expected storage binding".into());
            };
            if b.group != 0
                || b.binding as usize > inputs.len()
                || !seen.insert(b.binding)
                || access.contains(naga::StorageAccess::STORE) != (b.binding == 0)
                || !matches!(m.types[var.ty].inner,TypeInner::Array{base,size:naga::ArraySize::Dynamic,stride:4} if m.types[base].inner==TypeInner::Scalar(naga::Scalar::U32))
                || info.get_entry_point(0)[id].is_empty()
            {
                return Err(
                    "expected writable array<u32> at 0 followed by read-only arrays".into(),
                );
            }
        }

        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        ))]
        if offload && self.native.is_some() {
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
        if plan
            .passes
            .iter()
            .any(|p| p.index == producer && !p.dependencies.is_empty())
        {
            return Err("standalone dispatch cannot depend on another pass".into());
        }
        let (size, _words) = self.compile(plan, producer, source, groups, false, &[], true)?;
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
        #[cfg(all(target_arch = "x86_64", target_os = "windows"))]
        if let Some(lane) = &self.direct
            && plan.passes.iter().any(|p| p.waits.contains(&producer))
        {
            let job = super::directx::Flight::launch(
                lane.clone(),
                d,
                &self.queue,
                buffer,
                source,
                groups,
            )?;
            return Ok(Producer {
                queue: self.queue.clone(),
                work: Work::Dx12(job),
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
