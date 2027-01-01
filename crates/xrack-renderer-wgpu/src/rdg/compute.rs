//! Compute submissions own private output and read-only input snapshots.
//! External handles stay on the primary queue until the explicit join.
use super::*;
use std::sync::Arc;

/// Device-local, immutable compute IR. Per-frame sizes, offsets, textures,
/// sampler objects and dispatch grids are checked outside this entry.
pub(super) struct ComputeCode {
    #[cfg(all(target_arch = "x86_64", target_os = "windows"))]
    pub key: String,
    pub module: wgpu::naga::Module,
    pub info: wgpu::naga::valid::ModuleInfo,
    layouts: wgpu::naga::proc::Layouter,
    #[cfg(all(
        target_arch = "x86_64",
        any(target_os = "windows", target_os = "linux")
    ))]
    words: std::sync::OnceLock<Result<Vec<u32>, String>>,
}

#[cfg(all(
    target_arch = "x86_64",
    any(target_os = "windows", target_os = "linux")
))]
impl ComputeCode {
    pub fn spirv(&self) -> Result<&[u32], String> {
        self.words
            .get_or_init(|| {
                use wgpu::naga::{self, back::spv, proc::BoundsCheckPolicy};
                let mut options = spv::Options::default();
                options.bounds_check_policies.index = BoundsCheckPolicy::ReadZeroSkipWrite;
                options.bounds_check_policies.buffer = BoundsCheckPolicy::ReadZeroSkipWrite;
                options.bounds_check_policies.image_load = BoundsCheckPolicy::ReadZeroSkipWrite;
                spv::write_vec(
                    &self.module,
                    &self.info,
                    &options,
                    Some(&spv::PipelineOptions {
                        shader_stage: naga::ShaderStage::Compute,
                        entry_point: "main".into(),
                    }),
                )
                .map_err(|e| e.to_string())
                .and_then(builtin::legalize)
            })
            .as_deref()
            .map_err(Clone::clone)
    }
}

type Remap<'a> = (&'a str, BTreeMap<(u32, u32), u32>);
impl ComputeLane {
    pub(super) fn code(
        &self,
        source: &str,
        remap: Option<Remap<'_>>,
    ) -> Result<Arc<ComputeCode>, String> {
        use std::fmt::Write;
        use wgpu::naga as n;
        // Distinguish storage programs and compacted entries even when the
        // original module is identical. Encode every binding position.
        let mut key = String::with_capacity(source.len() + 64);
        if let Some((entry, positions)) = &remap {
            write!(key, "D{}:{entry}:", entry.len()).map_err(|e| e.to_string())?;
            for ((g, b), i) in positions {
                write!(key, "{g}/{b}/{i},").map_err(|e| e.to_string())?;
            }
            key.push('|');
        } else {
            key.push('C');
        }
        key.push_str(source);
        let fields = remap
            .as_ref()
            .map_or(0, |(_, bindings)| bindings.len() as u32);
        self.code_cache
            .acquire_object("shader_ir", &key, fields, || {
                let mut module =
                    n::front::wgsl::parse_str(source).map_err(|e| e.emit_to_string(source))?;
                if let Some((entry, mut remap)) = remap {
                    module
                        .entry_points
                        .retain(|p| p.stage == n::ShaderStage::Compute && p.name == entry);
                    let [program] = module.entry_points.as_mut_slice() else {
                        return Err("missing compute entry".into());
                    };
                    program.name = "main".into();
                    n::compact::compact(&mut module, n::compact::KeepUnused::No);
                    for (_, v) in module.global_variables.iter_mut() {
                        if let Some(b) = &mut v.binding {
                            let binding = remap
                                .remove(&(b.group, b.binding))
                                .ok_or("unexpected native descriptor")?;
                            *b = n::ResourceBinding { group: 0, binding };
                        }
                    }
                    if !remap.is_empty() {
                        return Err("unused native descriptor".into());
                    }
                }
                let capabilities = n::valid::Capabilities::SHADER_FLOAT16_IN_FLOAT32;
                #[cfg(all(
                    target_arch = "x86_64",
                    any(target_os = "windows", target_os = "linux")
                ))]
                let capabilities = if self.adapter.as_ref().is_some_and(|a| {
                    a.get_downlevel_capabilities()
                        .flags
                        .contains(wgpu::DownlevelFlags::CUBE_ARRAY_TEXTURES)
                }) {
                    capabilities | n::valid::Capabilities::CUBE_ARRAY_TEXTURES
                } else {
                    capabilities
                };
                let info = n::valid::Validator::new(n::valid::ValidationFlags::all(), capabilities)
                    .validate(&module)
                    .map_err(|e| e.emit_to_string(source))?;
                let mut layouts = n::proc::Layouter::default();
                layouts.update(module.to_ctx()).map_err(|e| e.to_string())?;
                Ok(Arc::new(ComputeCode {
                    #[cfg(all(target_arch = "x86_64", target_os = "windows"))]
                    key: key.clone(),
                    module,
                    info,
                    layouts,
                    #[cfg(all(
                        target_arch = "x86_64",
                        any(target_os = "windows", target_os = "linux")
                    ))]
                    words: std::sync::OnceLock::new(),
                }))
            })
    }
}

use xrack_painter::renderer::programs::DevicePrograms;
#[derive(Clone)]
pub struct ComputeLane {
    #[cfg(all(
        target_arch = "x86_64",
        any(target_os = "linux", target_os = "windows")
    ))]
    pub(super) adapter: Option<wgpu::Adapter>,
    code_cache: super::native_cache::Pipelines<str, Arc<ComputeCode>>,
    pub(super) sessions: overlap::Sessions,
    pub(super) routes: overlap::Routes,
    pub(super) heaps: heap::Pool,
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
    _allow_independent: bool,
    _extensions: &[&'static std::ffi::CStr],
) -> Result<DeviceQueues, wgpu::RequestDeviceError> {
    #[cfg(all(
        target_arch = "x86_64",
        any(target_os = "windows", target_os = "linux")
    ))]
    if _allow_independent || !_extensions.is_empty() {
        let opened =
            super::vulkan::open(adapter, desc, _allow_independent, _extensions).or_else(|| {
                // Preserve optional extension support on a driver that rejects
                // a second queue. Never weaken the requested feature chain.
                if _allow_independent && !_extensions.is_empty() {
                    super::vulkan::open(adapter, desc, false, _extensions)
                } else {
                    None
                }
            });
        if let Some((device, queue, native)) = opened {
            let compute = ComputeLane {
                native,
                adapter: Some(adapter.clone()),
                ..ComputeLane::serial(&device, &queue)
            };
            return Ok((device, queue, compute));
        }
    }
    let (device, queue) = adapter.request_device(desc).await?;
    let compute = ComputeLane::serial(&device, &queue);
    #[cfg(all(target_arch = "x86_64", target_os = "windows"))]
    let compute = ComputeLane {
        adapter: Some(adapter.clone()),
        direct: _allow_independent
            .then(|| super::directx::Lane::open(&device))
            .flatten(),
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
/// Hand the actual result to wgpu at the first consumer boundary. The
/// transition registers the buffer with the primary submission's lifetime
/// tracker even when the caller immediately drops or destroys the result.
#[cfg(all(
    target_arch = "x86_64",
    any(target_os = "windows", target_os = "linux")
))]
pub(super) fn publish(d: &wgpu::Device, output: &wgpu::Buffer) -> wgpu::CommandBuffer {
    let mut enc = d.create_command_encoder(&Default::default());
    enc.transition_resources(
        std::iter::once(wgpu::BufferTransition {
            buffer: output,
            state: wgpu::BufferUses::COPY_SRC,
        }),
        std::iter::empty(),
    );
    enc.finish()
}

impl Producer {
    #[cfg(all(test, not(target_family = "wasm")))]
    pub(super) fn allocation(&self) -> Result<&wgpu::Buffer, String> {
        match &self.work {
            Work::Serial(buffer) => Ok(buffer),
            #[cfg(all(
                target_arch = "x86_64",
                any(target_os = "windows", target_os = "linux")
            ))]
            Work::Async(job) => job.output(),
            #[cfg(all(target_arch = "x86_64", target_os = "windows"))]
            Work::Dx12(job) => job.output(),
        }
    }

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
        budget: GraphBudget,
    ) -> Result<OverlapArena, String> {
        OverlapArena::compile(&self.compute, graph, budget, None)
    }
}

impl ComputeLane {
    /// Empty the idle pool with zero. In-flight allocations remain valid.
    pub fn set_heap_cache_limit(&self, bytes: u64) {
        self.heaps.limit(bytes);
    }
    pub fn heap_cache_stats(&self) -> HeapCacheStats {
        self.heaps.stats()
    }

    /// Allocate graph imports and register a TimedArena on this lane's device.
    pub fn gpu(&self) -> (&wgpu::Device, &wgpu::Queue) {
        (&self.device, &self.queue)
    }
    pub fn serial(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        Self {
            device: device.clone(),
            code_cache: Default::default(),
            sessions: Default::default(),
            routes: Default::default(),
            heaps: heap::Pool::new(device),
            queue: queue.clone(),
            #[cfg(all(
                target_arch = "x86_64",
                any(target_os = "windows", target_os = "linux")
            ))]
            native: None,
            #[cfg(all(
                target_arch = "x86_64",
                any(target_os = "linux", target_os = "windows")
            ))]
            adapter: None,
            #[cfg(all(target_arch = "x86_64", target_os = "windows"))]
            direct: None,
        }
    }
    /// Graphics and compute queue families, when running native Vulkan.
    pub fn vulkan_families(&self) -> Option<(u32, u32)> {
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        ))]
        if let Some(native) = &self.native {
            return Some(native.families());
        }
        None
    }

    #[cfg(all(
        target_arch = "x86_64",
        any(target_os = "windows", target_os = "linux")
    ))]
    pub(super) fn sharing_lane(&self) -> Option<&super::vulkan::Lane> {
        self.native.as_ref().filter(|native| {
            let (graphics, compute) = native.families();
            graphics != compute
        })
    }

    pub(super) fn private_buffer(
        &self,
        size: u64,
        extra: wgpu::BufferUsages,
    ) -> Result<wgpu::Buffer, String> {
        let desc = wgpu::BufferDescriptor {
            label: Some("RDG private compute slot"),
            size,
            mapped_at_creation: false,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::UNIFORM
                | wgpu::BufferUsages::COPY_SRC
                | wgpu::BufferUsages::COPY_DST
                | extra,
        };
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        ))]
        if let Some(native) = self.sharing_lane() {
            return super::sharing::concurrent(&self.device, native, &desc);
        }
        Ok(self.device.create_buffer(&desc))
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
        stage: &Scheduled,
        source: &str,
        groups: [u32; 3],
        in_place: bool,
        inputs: &[u64],
    ) -> Result<(u64, Arc<ComputeCode>), String> {
        use wgpu::naga::{self, AddressSpace, ShaderStage};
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
        let code = self.code(source, None)?;
        let m = &code.module;
        let info = &code.info;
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
        let layouts = &code.layouts;
        for (id, var) in m.global_variables.iter() {
            let b = var.binding.as_ref().ok_or("expected storage binding")?;
            let AddressSpace::Storage { access } = var.space else {
                return Err("expected storage binding".into());
            };
            if b.group != 0
                || b.binding as usize > inputs.len()
                || !seen.insert(b.binding)
                || access.contains(naga::StorageAccess::STORE) != (b.binding == 0)
                || u64::from(layouts[var.ty].size)
                    > if b.binding == 0 {
                        size
                    } else {
                        inputs[b.binding as usize - 1]
                    }
                || info.get_entry_point(0)[id].is_empty()
            {
                return Err(
                    "expected compatible storage output at binding 0 and read-only inputs".into(),
                );
            }
        }

        Ok((size, code))
    }
    /// Dispatch an independent WGSL producer with one group-zero binding-zero
    /// storage binding. No borrowed resources, external writes, or indirect commands.
    /// Device creation and storage initialization are not on the hot draw path.
    pub fn launch(
        &self,
        plan: &Plan,
        producer: usize,
        source: &str,
        groups: [u32; 3],
    ) -> Result<Producer, String> {
        let stage = plan
            .passes
            .iter()
            .find(|p| p.index == producer)
            .ok_or("producer is not live")?;
        if !stage.dependencies.is_empty() {
            return Err("standalone dispatch cannot depend on another pass".into());
        }
        let (size, _code) = self.compile(plan, stage, source, groups, false, &[])?;
        let d = &self.device;
        let buffer = self.private_buffer(size, wgpu::BufferUsages::empty())?;
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        ))]
        if let Some(lane) = &self.native
            && plan.passes.iter().any(|p| p.waits.contains(&producer))
        {
            let job = super::vulkan::Flight::launch(
                lane.clone(),
                d,
                &self.queue,
                buffer,
                _code.spirv()?,
                groups,
            )?;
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
                &_code,
                groups,
            )?;
            return Ok(Producer {
                queue: self.queue.clone(),
                work: Work::Dx12(job),
            });
        }
        let module = d.cached_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("XRG serial producer"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let pipeline = d.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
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
