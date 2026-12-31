//! Native compute submission. Only private storage is shared across queues.
//! Imported handles remain on the graphics family. Binary semaphores order
//! the input snapshots and each group's first consumer.
use super::managed::native::NativeGrid;
use super::{Access, managed::native::View};
use ash::vk;
use std::sync::{Arc, Mutex};
use wgpu::hal::api::Vulkan;

#[derive(Clone)]
pub(crate) struct Lane {
    queue: Arc<Mutex<vk::Queue>>,
    family: u32,
    graphics: u32,
    raw: Arc<ash::Device>,
    pub(super) clock: bool,
    cache: super::native_cache::Pipelines<[u32], Arc<Compiled>>,
    samplers: super::native_cache::Samplers<Sampler>,
}

impl Lane {
    pub(super) fn families(&self) -> (u32, u32) {
        (self.graphics, self.family)
    }
    /// The dispatch table is immutable. Share it across private allocations,
    /// kernels, signals and flights. Wgpu retains ownership of the device.
    pub(super) fn shared_device(&self, device: &ash::Device) -> Result<Arc<ash::Device>, String> {
        if self.graphics == self.family || self.raw.handle() != device.handle() {
            return Err(
                "Vulkan compute allocation uses a different device or a single family".into(),
            );
        }
        Ok(self.raw.clone())
    }
}

fn select(
    available: &[vk::QueueFamilyProperties],
    graphics: u32,
    prefer_dedicated: bool,
    allow_shared: bool,
) -> Option<(u32, u32)> {
    use vk::QueueFlags as F;
    let primary = available.get(graphics as usize)?;
    let second = (primary.queue_count >= 2 && primary.queue_flags.contains(F::COMPUTE))
        .then_some((graphics, 1));
    if !prefer_dedicated && second.is_some() {
        return second;
    }
    let other = available
        .iter()
        .enumerate()
        .filter(|(i, p)| {
            allow_shared
                && *i as u32 != graphics
                && p.queue_count > 0
                && p.queue_flags.contains(F::COMPUTE)
        })
        .max_by_key(|(_, p)| {
            (
                p.timestamp_valid_bits == 64,
                !p.queue_flags.contains(F::GRAPHICS),
            )
        })
        .map(|(i, _)| (i as u32, 0));
    other.or(second)
}

pub(crate) fn open(
    adapter: &wgpu::Adapter,
    desc: &wgpu::DeviceDescriptor<'_>,
    independent: bool,
    extensions: &[&'static std::ffi::CStr],
) -> Option<(wgpu::Device, wgpu::Queue, Option<Lane>)> {
    if adapter.get_info().backend != wgpu::Backend::Vulkan {
        return None;
    }
    let prefer_dedicated =
        std::env::var_os("XRACK_RDG_QUEUE_FAMILY").is_none_or(|v| v != "graphics");
    // SAFETY: preserve the HAL feature chain, the primary family and queue
    // index zero. Only request an advertised queue with compute support.
    let (open, selection, clock) = unsafe {
        let hal = adapter.as_hal::<Vulkan>()?;
        let instance = hal.shared_instance().raw_instance();
        let physical = hal.raw_physical_device();
        let available = instance.get_physical_device_queue_family_properties(physical);
        let props = instance.get_physical_device_properties(physical);
        let api = props
            .api_version
            .min(hal.shared_instance().instance_api_version());
        if extensions.is_empty() && !independent {
            return None;
        }
        // A timestamp period alone does not guarantee one time domain
        // across submissions. Request calibrated timestamps on this device
        // before using two native queues for automatic measurements.
        let supported = if independent && api >= vk::API_VERSION_1_1 {
            instance
                .enumerate_device_extension_properties(physical)
                .ok()
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let supports = |name| {
            supported
                .iter()
                .any(|p| p.extension_name_as_c_str().ok() == Some(name))
        };
        let calibration = [
            ash::khr::calibrated_timestamps::NAME,
            ash::ext::calibrated_timestamps::NAME,
        ]
        .into_iter()
        .find(|&name| supports(name));
        // wgpu-hal 30 emits primary barriers with family indices 0/0.
        // Concurrent snapshots permit those indices only with synchronization2.
        // A second queue in the graphics family needs no concurrent resources.
        let sync_ext = ash::khr::synchronization2::NAME;
        let core_sync = api >= vk::API_VERSION_1_3;
        let mut sync = vk::PhysicalDeviceSynchronization2Features::default();
        if independent && (core_sync || supports(sync_ext)) {
            let mut features = vk::PhysicalDeviceFeatures2::default().push_next(&mut sync);
            instance.get_physical_device_features2(physical, &mut features);
        }
        let shared = sync.synchronization2 == vk::TRUE;
        let mut selection = None;
        let opened = hal
            .open_with_callback(
                desc.required_features,
                &desc.required_limits,
                &desc.memory_hints,
                Some(Box::new(|args| {
                    for &name in extensions {
                        if !args.extensions.contains(&name) {
                            args.extensions.push(name);
                        }
                    }
                    if independent
                        && let [q] = args.queue_create_infos.as_mut_slice()
                        && q.queue_count == 1
                        && let Some((family, index)) =
                            select(&available, q.queue_family_index, prefer_dedicated, shared)
                    {
                        if let Some(name) = calibration
                            && !args.extensions.contains(&name)
                        {
                            args.extensions.push(name);
                        }
                        selection = Some((q.queue_family_index, family, index));
                        if index == 1 {
                            *q = q.queue_priorities(&[1., 1.]);
                        } else {
                            if !core_sync && !args.extensions.contains(&sync_ext) {
                                args.extensions.push(sync_ext);
                            }
                            *args.create_info = args.create_info.push_next(&mut sync);
                            args.queue_create_infos.push(
                                vk::DeviceQueueCreateInfo::default()
                                    .queue_family_index(family)
                                    .queue_priorities(&[1.]),
                            );
                        }
                    }
                })),
            )
            .ok()?;
        let clock = selection.is_some_and(|(a, b, _)| {
            available[a as usize].timestamp_valid_bits == 64
                && available[b as usize].timestamp_valid_bits == 64
        }) && props.limits.timestamp_compute_and_graphics != 0
            && calibration.is_some()
            && props.limits.timestamp_period.is_finite()
            && props.limits.timestamp_period > 0.;
        (opened, selection, clock)
    };
    // SAFETY: the adapter was opened with this descriptor and both exact
    // queue indices have been reserved on this logical device.
    let (device, queue) = unsafe { adapter.create_device_from_hal::<Vulkan>(open, desc) }.ok()?;
    let Some((graphics, family, index)) = selection else {
        return Some((device, queue, None));
    };
    let raw = Arc::new(unsafe { device.as_hal::<Vulkan>()? }.raw_device().clone());
    let second = unsafe { raw.get_device_queue(family, index) };
    Some((
        device,
        queue,
        Some(Lane {
            raw,
            clock,
            cache: Default::default(),
            samplers: Default::default(),
            family,
            graphics,
            queue: Arc::new(Mutex::new(second)),
        }),
    ))
}

#[cfg(test)]
#[test]
fn rdg_family_selection_keeps_primary_index_and_skips_non_compute_queues() {
    use vk::QueueFlags as F;
    let q = |flags, count, bits| vk::QueueFamilyProperties {
        queue_flags: flags,
        queue_count: count,
        timestamp_valid_bits: bits,
        ..Default::default()
    };
    let mut props = [
        q(F::TRANSFER, 2, 64),
        q(F::GRAPHICS | F::COMPUTE, 2, 64),
        q(F::COMPUTE, 1, 64),
    ];
    assert_eq!(select(&props, 1, true, true), Some((2, 0)));
    assert_eq!(select(&props, 1, false, true), Some((1, 1)));
    assert_eq!(select(&props, 1, true, false), Some((1, 1)));
    props[1].queue_count = 1;
    assert_eq!(select(&props, 1, false, true), Some((2, 0)));
    assert_eq!(select(&props, 1, true, false), None);
    props[2].queue_count = 0;
    assert_eq!(select(&props, 1, true, true), None);
    assert!(select(&props, 3, true, true).is_none());
}

struct Compiled {
    raw: Arc<ash::Device>,
    module: vk::ShaderModule,
    pipeline: vk::Pipeline,
    layout: vk::PipelineLayout,
    descriptor_layout: vk::DescriptorSetLayout,
    _device: wgpu::Device,
}
impl Drop for Compiled {
    fn drop(&mut self) {
        // SAFETY: flights retain this object through GPU retirement. All
        // handles are either valid on this device or still null.
        unsafe {
            self.raw.destroy_pipeline(self.pipeline, None);
            self.raw.destroy_shader_module(self.module, None);
            self.raw.destroy_pipeline_layout(self.layout, None);
            self.raw
                .destroy_descriptor_set_layout(self.descriptor_layout, None);
        }
    }
}
impl Compiled {
    fn new(
        d: &wgpu::Device,
        raw: &Arc<ash::Device>,
        words: &[u32],
        views: &[View],
    ) -> Result<Arc<Self>, String> {
        let mut job = Self {
            raw: raw.clone(),
            module: vk::ShaderModule::null(),
            pipeline: vk::Pipeline::null(),
            layout: vk::PipelineLayout::null(),
            descriptor_layout: vk::DescriptorSetLayout::null(),
            _device: d.clone(),
        };
        // SAFETY: the compute entry was validated and lowered against the
        // exact group-zero descriptor signature. No descriptor contents are cached.
        unsafe {
            let bindings = views
                .iter()
                .enumerate()
                .map(|(i, view)| {
                    vk::DescriptorSetLayoutBinding::default()
                        .binding(i as u32)
                        .descriptor_count(1)
                        .descriptor_type(descriptor(view))
                        .stage_flags(vk::ShaderStageFlags::COMPUTE)
                })
                .collect::<Vec<_>>();
            job.descriptor_layout = raw
                .create_descriptor_set_layout(
                    &vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings),
                    None,
                )
                .map_err(error)?;
            let layouts = [job.descriptor_layout];
            job.layout = raw
                .create_pipeline_layout(
                    &vk::PipelineLayoutCreateInfo::default().set_layouts(&layouts),
                    None,
                )
                .map_err(error)?;
            job.module = raw
                .create_shader_module(&vk::ShaderModuleCreateInfo::default().code(words), None)
                .map_err(error)?;
            let stage = vk::PipelineShaderStageCreateInfo::default()
                .module(job.module)
                .name(c"main")
                .stage(vk::ShaderStageFlags::COMPUTE);
            let desc = vk::ComputePipelineCreateInfo::default()
                .stage(stage)
                .layout(job.layout);
            job.pipeline =
                match raw.create_compute_pipelines(vk::PipelineCache::null(), &[desc], None) {
                    Ok(v) => v[0],
                    Err((partial, e)) => {
                        for p in partial {
                            raw.destroy_pipeline(p, None);
                        }
                        return Err(error(e));
                    }
                };
        }
        Ok(Arc::new(job))
    }
}

fn descriptor(view: &View) -> vk::DescriptorType {
    match view {
        View::Buffer(_, Access::Uniform) => vk::DescriptorType::UNIFORM_BUFFER,
        View::Buffer(..) => vk::DescriptorType::STORAGE_BUFFER,
        View::Image(_, _, Access::Sample, ..) => vk::DescriptorType::SAMPLED_IMAGE,
        View::Image(..) => vk::DescriptorType::STORAGE_IMAGE,
        View::Sampler(_) => vk::DescriptorType::SAMPLER,
    }
}

struct Sampler {
    raw: Arc<ash::Device>,
    handle: vk::Sampler,
    _owner: wgpu::Device,
}
impl Drop for Sampler {
    fn drop(&mut self) {
        // SAFETY: the last flight and the per-device cache released their
        // references. The owning device stays alive through destruction.
        unsafe { self.raw.destroy_sampler(self.handle, None) }
    }
}
fn sampler(raw: &ash::Device, desc: &wgpu::SamplerDescriptor<'_>) -> Result<vk::Sampler, String> {
    let address = |mode| match mode {
        wgpu::AddressMode::ClampToEdge => vk::SamplerAddressMode::CLAMP_TO_EDGE,
        wgpu::AddressMode::MirrorRepeat => vk::SamplerAddressMode::MIRRORED_REPEAT,
        wgpu::AddressMode::Repeat => vk::SamplerAddressMode::REPEAT,
        wgpu::AddressMode::ClampToBorder => vk::SamplerAddressMode::CLAMP_TO_BORDER,
    };
    let filter = |mode| {
        if mode == wgpu::FilterMode::Linear {
            vk::Filter::LINEAR
        } else {
            vk::Filter::NEAREST
        }
    };
    let info = vk::SamplerCreateInfo::default()
        .address_mode_u(address(desc.address_mode_u))
        .address_mode_v(address(desc.address_mode_v))
        .address_mode_w(address(desc.address_mode_w))
        .mag_filter(filter(desc.mag_filter))
        .min_filter(filter(desc.min_filter))
        .mipmap_mode(if desc.mipmap_filter == wgpu::MipmapFilterMode::Linear {
            vk::SamplerMipmapMode::LINEAR
        } else {
            vk::SamplerMipmapMode::NEAREST
        })
        .anisotropy_enable(desc.anisotropy_clamp > 1)
        .max_anisotropy(f32::from(desc.anisotropy_clamp))
        .border_color(match desc.border_color {
            Some(wgpu::SamplerBorderColor::OpaqueWhite) => vk::BorderColor::FLOAT_OPAQUE_WHITE,
            Some(wgpu::SamplerBorderColor::OpaqueBlack) => vk::BorderColor::FLOAT_OPAQUE_BLACK,
            _ => vk::BorderColor::FLOAT_TRANSPARENT_BLACK,
        })
        .compare_enable(desc.compare.is_some())
        .compare_op(
            match desc.compare.unwrap_or(wgpu::CompareFunction::Always) {
                wgpu::CompareFunction::Never => vk::CompareOp::NEVER,
                wgpu::CompareFunction::Less => vk::CompareOp::LESS,
                wgpu::CompareFunction::Equal => vk::CompareOp::EQUAL,
                wgpu::CompareFunction::LessEqual => vk::CompareOp::LESS_OR_EQUAL,
                wgpu::CompareFunction::Greater => vk::CompareOp::GREATER,
                wgpu::CompareFunction::NotEqual => vk::CompareOp::NOT_EQUAL,
                wgpu::CompareFunction::GreaterEqual => vk::CompareOp::GREATER_OR_EQUAL,
                wgpu::CompareFunction::Always => vk::CompareOp::ALWAYS,
            },
        )
        .min_lod(desc.lod_min_clamp)
        .max_lod(desc.lod_max_clamp);
    // SAFETY: state was validated when the shader was reflected. Each
    // descriptor's sampler is owned by the flight until queue retirement.
    unsafe { raw.create_sampler(&info, None) }.map_err(error)
}

pub(super) struct Signal {
    raw: Arc<ash::Device>,
    event: vk::Event,
    _device: wgpu::Device,
}
impl Signal {
    pub(super) fn new(lane: &Lane, d: &wgpu::Device) -> Result<Arc<Self>, String> {
        // SAFETY: one event per edge. The producer and consumer retain it
        // through their shared completion fence.
        let event = unsafe { lane.raw.create_event(&vk::EventCreateInfo::default(), None) }
            .map_err(error)?;
        Ok(Arc::new(Self {
            event,
            raw: lane.raw.clone(),
            _device: d.clone(),
        }))
    }
}
impl Drop for Signal {
    fn drop(&mut self) {
        unsafe { self.raw.destroy_event(self.event, None) }
    }
}
#[derive(Default)]
struct Images {
    bound: Vec<vk::Image>,
    initialize: Vec<(vk::Image, vk::ImageSubresourceRange)>,
    before: Vec<vk::ImageMemoryBarrier<'static>>,
    after: Vec<vk::ImageMemoryBarrier<'static>>,
    acquire: Vec<(vk::Event, vk::ImageMemoryBarrier<'static>)>,
    release: Vec<(vk::Event, vk::PipelineStageFlags)>,
}

fn image_stages(cleared: bool) -> vk::PipelineStageFlags {
    let mut stages = vk::PipelineStageFlags::COMPUTE_SHADER;
    if cleared {
        stages |= vk::PipelineStageFlags::TRANSFER;
    }
    stages
}

impl Images {
    fn bind(
        &mut self,
        image: vk::Image,
        texture: &wgpu::Texture,
        access: Access,
        moves: &super::overlap::image::States,
    ) -> vk::ImageLayout {
        let state = |kind| match kind {
            Access::Sample => (
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::AccessFlags::SHADER_READ,
            ),
            Access::CopyDst => (
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE,
            ),
            Access::StorageRead => (vk::ImageLayout::GENERAL, vk::AccessFlags::SHADER_READ),
            Access::StorageReadWrite => (
                vk::ImageLayout::GENERAL,
                vk::AccessFlags::SHADER_WRITE | vk::AccessFlags::SHADER_READ,
            ),
            _ => (vk::ImageLayout::GENERAL, vk::AccessFlags::SHADER_WRITE),
        };
        let (layout, mask) = state(access);
        // Aliased read descriptors have one transition per image per dispatch.
        if self.bound.contains(&image) {
            return layout;
        }
        self.bound.push(image);
        let range = vk::ImageSubresourceRange::default()
            .aspect_mask(if texture.format().has_depth_aspect() {
                vk::ImageAspectFlags::DEPTH
            } else {
                vk::ImageAspectFlags::COLOR
            })
            .level_count(texture.mip_level_count())
            .layer_count(texture.depth_or_array_layers());
        let mask = if moves.initialize {
            self.initialize.push((image, range));
            mask | vk::AccessFlags::TRANSFER_WRITE
        } else {
            mask
        };
        let barrier = vk::ImageMemoryBarrier::default()
            .image(image)
            .subresource_range(range)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED);
        if let Some(enter) = &moves.enter {
            let (old, mut prior) = state(enter.peer);
            if enter.source_clear {
                prior |= vk::AccessFlags::TRANSFER_WRITE;
            }
            let edge = barrier
                .old_layout(old)
                .new_layout(layout)
                .src_access_mask(prior)
                .dst_access_mask(mask);
            if let Some(signal) = &enter.signal {
                self.acquire.push((signal.event, edge));
            } else {
                self.before.push(edge);
            }
        }
        if let Some(exit) = &moves.exit {
            let (new, after) = state(exit.peer);
            if let Some(signal) = &exit.signal {
                self.release
                    .push((signal.event, image_stages(moves.initialize)));
            } else {
                self.after.push(
                    barrier
                        .old_layout(layout)
                        .new_layout(new)
                        .src_access_mask(mask)
                        .dst_access_mask(after),
                );
            }
        }
        layout
    }
}

pub(super) struct Flight {
    lane: Lane,
    device: wgpu::Device,
    views: Vec<View>,
    grid: NativeGrid,
    samplers: Vec<Arc<Sampler>>,
    command: vk::CommandBuffer,
    times: vk::QueryPool,
    pool: vk::CommandPool,
    program: Arc<Compiled>,
    descriptor_pool: vk::DescriptorPool,
    ready: vk::Semaphore,
    input: vk::Semaphore,
    fence: vk::Fence,
    submitted: bool,
}
impl Drop for Flight {
    fn drop(&mut self) {
        // SAFETY: each handle is exclusive to this dispatch. An abandoned
        // dispatch waits for its own fence. A joined flight is held until the
        // consuming queue has also retired. The owning device is still alive.
        unsafe {
            let d = &self.lane.raw;
            if self.submitted {
                let _ = d.wait_for_fences(&[self.fence], true, u64::MAX);
            }
            d.destroy_command_pool(self.pool, None);
            d.destroy_query_pool(self.times, None);
            d.destroy_descriptor_pool(self.descriptor_pool, None);
            d.destroy_semaphore(self.ready, None);
            d.destroy_semaphore(self.input, None);
            d.destroy_fence(self.fence, None);
        }
    }
}
fn error(e: vk::Result) -> String {
    format!("XRG Vulkan compute: {e:?}")
}
#[derive(Default, Clone, Copy)]
pub(super) struct Synchronization {
    pub wait_for_graphics: bool,
    pub after_compute: bool,
}

impl Flight {
    pub(super) fn launch(
        lane: Lane,
        d: &wgpu::Device,
        queue: &wgpu::Queue,
        buffer: wgpu::Buffer,
        words: &[u32],
        groups: [u32; 3],
    ) -> Result<Self, String> {
        let initialize = lane.family == lane.graphics;
        let mut job = Self::prepare(
            lane,
            d,
            vec![View::Buffer(buffer, Access::StorageWrite)],
            words,
            NativeGrid::Direct(groups),
            false,
            Synchronization {
                wait_for_graphics: initialize,
                after_compute: false,
            },
        )?;
        if initialize {
            // An ordinary wgpu buffer needs an initialization record. A
            // separate-family import is already zeroed before wrapping.
            let mut enc = d.create_command_encoder(&Default::default());
            enc.clear_buffer(job.output()?, 0, None);
            queue.submit([enc.finish()]);
            // SAFETY: the signal follows initialization even if another
            // thread submits in between. The HAL guard ends before submit.
            unsafe { queue.as_hal::<Vulkan>() }
                .ok_or("missing Vulkan queue")?
                .add_signal_semaphore(job.input, None);
            queue.submit([]);
        }
        if let Err(error) = job.start_batch(&[job.command], initialize) {
            // Keep any pending graphics signal alive after a failed launch.
            if initialize {
                queue.on_submitted_work_done(move || drop(job));
            }
            return Err(error);
        }
        Ok(job)
    }
    fn prepare(
        lane: Lane,
        d: &wgpu::Device,
        views: Vec<View>,
        words: &[u32],
        grid: NativeGrid,
        timed: bool,
        sync: Synchronization,
    ) -> Result<Self, String> {
        let raw = lane.raw.clone();
        let count = views.len() as u32;
        let program = lane
            .cache
            .acquire(words, count, || Compiled::new(d, &raw, words, &views))?;
        let mut job = Self {
            lane,
            device: d.clone(),
            views,
            grid,
            samplers: Vec::new(),
            times: vk::QueryPool::null(),
            command: vk::CommandBuffer::null(),
            pool: vk::CommandPool::null(),
            program,
            descriptor_pool: vk::DescriptorPool::null(),
            ready: vk::Semaphore::null(),
            input: vk::Semaphore::null(),
            fence: vk::Fence::null(),
            submitted: false,
        };
        // SAFETY: all descriptors reference private storage kept alive by
        // Flight. Reads come from primary snapshots or earlier private jobs.
        // Each writable descriptor has a separate private view. The
        // command pool belongs to the requested queue family.
        unsafe {
            job.pool = raw
                .create_command_pool(
                    &vk::CommandPoolCreateInfo::default()
                        .queue_family_index(job.lane.family)
                        .flags(vk::CommandPoolCreateFlags::TRANSIENT),
                    None,
                )
                .map_err(error)?;
            let layouts = [job.program.descriptor_layout];
            let mut sizes = Vec::<vk::DescriptorPoolSize>::new();
            for v in &job.views {
                let ty = descriptor(v);
                if let Some(s) = sizes.iter_mut().find(|s| s.ty == ty) {
                    s.descriptor_count += 1;
                } else {
                    sizes.push(vk::DescriptorPoolSize {
                        ty,
                        descriptor_count: 1,
                    });
                }
            }
            job.descriptor_pool = raw
                .create_descriptor_pool(
                    &vk::DescriptorPoolCreateInfo::default()
                        .max_sets(1)
                        .pool_sizes(&sizes),
                    None,
                )
                .map_err(error)?;
            let sets = raw
                .allocate_descriptor_sets(
                    &vk::DescriptorSetAllocateInfo::default()
                        .descriptor_pool(job.descriptor_pool)
                        .set_layouts(&layouts),
                )
                .map_err(error)?;
            let mut images = Images::default();
            let mut clear = Vec::new();
            for (i, v) in job.views.iter().enumerate() {
                let mut write = vk::WriteDescriptorSet::default()
                    .dst_set(sets[0])
                    .dst_binding(i as u32)
                    .descriptor_type(descriptor(v));
                let info;
                let texture;
                match v {
                    View::Buffer(b, access) => {
                        let h = b
                            .as_hal::<Vulkan>()
                            .ok_or("missing Vulkan storage")?
                            .raw_handle();
                        info = [vk::DescriptorBufferInfo::default()
                            .buffer(h)
                            .range(b.size())];
                        write = write.buffer_info(&info);
                        if *access == Access::StorageWrite {
                            clear.push((h, b.size()));
                        }
                    }
                    View::Image(t, view, access, moves, _) => {
                        let image = t
                            .as_hal::<Vulkan>()
                            .ok_or("missing Vulkan image")?
                            .raw_handle();
                        let handle = view
                            .as_hal::<Vulkan>()
                            .ok_or("missing Vulkan image view")?
                            .raw_handle();
                        let layout = images.bind(image, t, *access, moves);
                        texture = [vk::DescriptorImageInfo::default()
                            .image_view(handle)
                            .image_layout(layout)];
                        write = write.image_info(&texture);
                    }
                    View::Sampler(desc) => {
                        let state =
                            job.lane.samplers.prepare(std::slice::from_ref(desc), || {
                                Ok(Sampler {
                                    raw: raw.clone(),
                                    handle: sampler(&raw, desc)?,
                                    _owner: d.clone(),
                                })
                            })?;
                        texture = [vk::DescriptorImageInfo::default().sampler(state.handle)];
                        job.samplers.push(state);
                        write = write.image_info(&texture);
                    }
                }
                raw.update_descriptor_sets(&[write], &[]);
            }
            let command = raw
                .allocate_command_buffers(
                    &vk::CommandBufferAllocateInfo::default()
                        .command_pool(job.pool)
                        .level(vk::CommandBufferLevel::PRIMARY)
                        .command_buffer_count(1),
                )
                .map_err(error)?[0];
            job.command = command;
            raw.begin_command_buffer(command, &vk::CommandBufferBeginInfo::default())
                .map_err(error)?;
            if timed && job.lane.clock {
                job.times = raw
                    .create_query_pool(
                        &vk::QueryPoolCreateInfo::default()
                            .query_type(vk::QueryType::TIMESTAMP)
                            .query_count(3),
                        None,
                    )
                    .map_err(error)?;
                raw.cmd_reset_query_pool(command, job.times, 0, 3);
                raw.cmd_write_timestamp(command, vk::PipelineStageFlags::TOP_OF_PIPE, job.times, 0);
            }
            if sync.wait_for_graphics {
                job.input = raw
                    .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)
                    .map_err(error)?;
            }
            if sync.after_compute {
                // Synchronize previous dispatches on this same queue, including
                // WAW and read-before-overwrite edges. A fill is a transfer.
                let stages =
                    vk::PipelineStageFlags::COMPUTE_SHADER | vk::PipelineStageFlags::TRANSFER;
                let access = vk::AccessFlags::SHADER_WRITE
                    | vk::AccessFlags::SHADER_READ
                    | vk::AccessFlags::UNIFORM_READ
                    | vk::AccessFlags::TRANSFER_WRITE;
                let memory = vk::MemoryBarrier::default()
                    .src_access_mask(access)
                    .dst_access_mask(access);
                raw.cmd_pipeline_barrier(
                    command,
                    stages,
                    stages,
                    vk::DependencyFlags::empty(),
                    &[memory],
                    &[],
                    &[],
                );
            }
            // The sparse writer only touches part of the new image. The
            // clear must remain visible for every other texel at handoff.
            let image_scope = image_stages(!images.initialize.is_empty());
            for &(event, barrier) in &images.acquire {
                raw.cmd_wait_events(
                    command,
                    &[event],
                    image_stages(
                        barrier
                            .src_access_mask
                            .contains(vk::AccessFlags::TRANSFER_WRITE),
                    ),
                    image_scope,
                    &[],
                    &[],
                    &[barrier],
                );
            }
            if !images.before.is_empty() {
                raw.cmd_pipeline_barrier(
                    command,
                    vk::PipelineStageFlags::ALL_COMMANDS,
                    image_scope,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &images.before,
                );
            }
            if !clear.is_empty() || !images.initialize.is_empty() {
                for (image, range) in &images.initialize {
                    raw.cmd_clear_color_image(
                        command,
                        *image,
                        vk::ImageLayout::GENERAL,
                        &vk::ClearColorValue { uint32: [0; 4] },
                        std::slice::from_ref(range),
                    );
                }
                for (handle, size) in clear {
                    raw.cmd_fill_buffer(command, handle, 0, size, 0);
                }
                let barrier = vk::MemoryBarrier::default()
                    .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                    .dst_access_mask(vk::AccessFlags::SHADER_WRITE | vk::AccessFlags::SHADER_READ);
                raw.cmd_pipeline_barrier(
                    command,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::PipelineStageFlags::COMPUTE_SHADER,
                    vk::DependencyFlags::empty(),
                    &[barrier],
                    &[],
                    &[],
                );
            }
            raw.cmd_bind_pipeline(
                command,
                vk::PipelineBindPoint::COMPUTE,
                job.program.pipeline,
            );
            raw.cmd_bind_descriptor_sets(
                command,
                vk::PipelineBindPoint::COMPUTE,
                job.program.layout,
                0,
                &sets,
                &[],
            );
            if job.times != vk::QueryPool::null() {
                raw.cmd_write_timestamp(
                    command,
                    vk::PipelineStageFlags::COMPUTE_SHADER,
                    job.times,
                    1,
                );
            }
            match &job.grid {
                NativeGrid::Direct(n) => raw.cmd_dispatch(command, n[0], n[1], n[2]),
                NativeGrid::Indirect(args) => {
                    // The graphics semaphore follows the guarded 12-byte
                    // snapshot. Its wait covers DRAW_INDIRECT as well.
                    if !sync.wait_for_graphics {
                        return Err("unguarded indirect command".into());
                    }
                    let handle = args
                        .as_hal::<Vulkan>()
                        .ok_or("missing Vulkan indirect buffer")?
                        .raw_handle();
                    raw.cmd_dispatch_indirect(command, handle, 0);
                }
            }
            for (event, stages) in images.release {
                raw.cmd_set_event(command, event, stages);
            }
            if !images.after.is_empty() {
                raw.cmd_pipeline_barrier(
                    command,
                    image_scope,
                    vk::PipelineStageFlags::ALL_COMMANDS,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &images.after,
                );
            }
            if job.times != vk::QueryPool::null() {
                raw.cmd_write_timestamp(
                    command,
                    vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                    job.times,
                    2,
                );
            }
            raw.end_command_buffer(command).map_err(error)?;
            job.ready = raw
                .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)
                .map_err(error)?;
            job.fence = raw
                .create_fence(&vk::FenceCreateInfo::default(), None)
                .map_err(error)?;
        }
        Ok(job)
    }

    fn start_batch(&mut self, commands: &[vk::CommandBuffer], wait: bool) -> Result<(), String> {
        // SAFETY: a slot is returned only after the primary wait and copy
        // retire. The prior signal was consumed and the command is idle.
        unsafe {
            let raw = &self.lane.raw;
            raw.reset_fences(&[self.fence]).map_err(error)?;
            let signal = [self.ready];
            let submit = vk::SubmitInfo::default()
                .command_buffers(commands)
                .signal_semaphores(&signal);
            let inputs = [self.input];
            let stages = [vk::PipelineStageFlags::ALL_COMMANDS];
            let submit = if wait {
                submit.wait_semaphores(&inputs).wait_dst_stage_mask(&stages)
            } else {
                submit
            };
            let q = self
                .lane
                .queue
                .lock()
                .map_err(|_| "compute lane poisoned")?;
            raw.queue_submit(*q, &[submit], self.fence).map_err(error)?;
            self.submitted = true;
        }
        Ok(())
    }
    pub(super) fn output(&self) -> Result<&wgpu::Buffer, String> {
        View::output_buffer(&self.views)
    }
    pub(super) fn join(mut self, queue: &wgpu::Queue) -> Result<wgpu::Buffer, String> {
        let output = self.output()?.clone();
        let command = super::compute::publish(&self.device, &output);
        // SAFETY: the next primary submission waits for this flight. If
        // another submit wins, queue order still covers the transition.
        unsafe { queue.as_hal::<Vulkan>() }
            .ok_or("expected Vulkan queue")?
            .add_wait_semaphore(self.ready, None, vk::PipelineStageFlags::ALL_COMMANDS);
        queue.submit([command]);
        self.submitted = false;
        queue.on_submitted_work_done(move || drop(self));
        Ok(output)
    }
}

// A single reusable slot per graph bounds transient storage. If it is in
// flight the caller records the ordinary serial graph, without a fence wait.
pub(super) struct Slot {
    idle: Arc<Mutex<Option<Flight>>>,
    pub(super) timed: bool,
}

impl Slot {
    pub(super) fn new(
        lane: Lane,
        d: &wgpu::Device,
        views: Vec<View>,
        words: &[u32],
        grid: NativeGrid,
        timed: bool,
        sync: Synchronization,
    ) -> Result<Self, String> {
        let timed = timed && lane.clock;
        let job = Flight::prepare(lane, d, views, words, grid, timed, sync)?;
        let idle = Arc::new(Mutex::new(Some(job)));
        Ok(Self { idle, timed })
    }
    pub(super) fn available(&self) -> bool {
        self.idle.lock().is_ok_and(|s| {
            s.as_ref().is_some_and(|job| {
                // SAFETY: the callback retired the waiting primary submission.
                // Check the native fence too before resetting it for another use.
                !job.submitted
                    || unsafe { job.lane.raw.get_fence_status(job.fence) }.unwrap_or(false)
            })
        })
    }
    pub(super) fn submit(
        slots: &mut [Self],
        queue: &wgpu::Queue,
        prelude: Vec<super::heap::Commands>,
        first: super::heap::Commands,
        joins: Vec<super::overlap::Join>,
        stamp: Option<super::overlap::Reporter>,
        graphics_first: bool,
    ) -> Result<wgpu::SubmissionIndex, String> {
        if slots.is_empty() {
            return Err("empty native batch".into());
        }
        let mut batches = super::overlap::NativeBatch::claim(&joins, |i| slots[i].idle.clone())?;
        // SAFETY: claiming all slots proves that every previous wait on an
        // event has retired. Reset each reusable edge once, before submitting
        // any list, even for a batch split into separate native submissions.
        for job in batches.iter().flatten().flat_map(|b| b.flights()) {
            for view in &job.views {
                if let View::Image(_, _, _, states, _) = view
                    && let Some(signal) = states.exit.as_ref().and_then(|v| v.signal.as_ref())
                {
                    unsafe { signal.raw.reset_event(signal.event) }.map_err(error)?;
                }
            }
        }
        let wait = !prelude.is_empty();
        if wait
            && batches
                .iter()
                .flatten()
                .any(|batch| batch.leader.input == vk::Semaphore::null())
        {
            return Err("invalid seeded submission".into());
        }
        if !prelude.is_empty() {
            super::heap::Commands::submit_many(queue, prelude)?;
            // Publish the signal AFTER the input copy was enqueued. Even if
            // another primary submission intervenes, it cannot signal early.
            {
                // Each binary semaphore has one writer and one compute waiter.
                let hal = unsafe { queue.as_hal::<Vulkan>() }.ok_or("expected Vulkan queue")?;
                for batch in batches.iter().flatten() {
                    hal.add_signal_semaphore(batch.leader.input, None);
                }
            }
            queue.submit([]);
        }
        let mut prefix = Some(first);
        if graphics_first {
            super::heap::Commands::submit_many(queue, prefix.take())?;
        }
        for batch in batches.iter_mut().flatten() {
            let commands = batch
                .flights()
                .map(|flight| flight.command)
                .collect::<Vec<_>>();
            if let Err(error) = batch.leader.start_batch(&commands, wait) {
                queue.on_submitted_work_done(move || drop(batches));
                return Err(error);
            }
        }
        let mut index = prefix.map(|cmd| cmd.submit(queue)).transpose()?;
        // Each batch signals once. Earlier primary work can still run
        // before the first consumer of a later batch.
        for (join, group) in joins.into_iter().zip(&batches) {
            {
                // SAFETY: jobs belong to this lane's device and are retained
                // through the final primary submission. A competing submit
                // can only bring the dependency earlier on the primary queue.
                let hal = unsafe { queue.as_hal::<Vulkan>() }.ok_or("expected Vulkan queue")?;
                for batch in group {
                    hal.add_wait_semaphore(
                        batch.leader.ready,
                        None,
                        vk::PipelineStageFlags::ALL_COMMANDS,
                    );
                }
            }
            index = Some(super::heap::Commands::submit_many(queue, join.buffers)?);
        }
        queue.on_submitted_work_done(move || {
            if let Some(tx) = stamp {
                // The native interval is the envelope of the batch. A single
                // missing timestamp invalidates the entire observation.
                tx.finish(
                    batches
                        .iter()
                        .flatten()
                        .flat_map(|b| b.flights())
                        .map(|job| {
                            if job.times == vk::QueryPool::null() {
                                return None;
                            }
                            let mut ticks = [0u64; 3];
                            // SAFETY: all writes precede the semaphore waits and the
                            // consuming submission has retired. Never wait for results.
                            unsafe {
                                job.lane.raw.get_query_pool_results(
                                    job.times,
                                    0,
                                    &mut ticks,
                                    vk::QueryResultFlags::TYPE_64,
                                )
                            }
                            .ok()?;
                            Some(ticks)
                        }),
                );
            }
            for batch in batches.into_iter().flatten() {
                batch.release();
            }
        });
        index.ok_or_else(|| "missing consuming submission".into())
    }
}
