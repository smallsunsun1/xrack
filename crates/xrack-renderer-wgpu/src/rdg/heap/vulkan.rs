use super::*;
use ash::vk;
use std::sync::Arc;
use wgpu::hal::api::Vulkan;

fn error(e: vk::Result) -> String {
    format!("Vulkan transient placement: {e:?}")
}
pub(super) struct Memory {
    raw: Arc<ash::Device>,
    memory: vk::DeviceMemory,
}
impl Drop for Memory {
    fn drop(&mut self) {
        // SAFETY: the last image callback has already destroyed its image.
        unsafe {
            self.raw.free_memory(self.memory, None);
        }
    }
}
struct Allocation {
    raw: Arc<ash::Device>,
    handle: vk::Image,
    block: Option<Arc<Memory>>,
}
impl Drop for Allocation {
    fn drop(&mut self) {
        // SAFETY: only one owner, either a pending allocation or the HAL's
        // deferred destruction callback. The block outlives this operation.
        unsafe {
            self.raw.destroy_image(self.handle, None);
        }
    }
}
fn usages(image: Image) -> (vk::ImageUsageFlags, wgpu::TextureUses) {
    use vk::ImageUsageFlags as V;
    use wgpu::{TextureUsages as T, TextureUses as U};
    let t = image.usage;
    let (mut usage, mut state) = if image.format.is_depth_stencil_format() {
        (
            V::DEPTH_STENCIL_ATTACHMENT,
            U::DEPTH_STENCIL_READ | U::DEPTH_STENCIL_WRITE,
        )
    } else {
        (V::COLOR_ATTACHMENT, U::COLOR_TARGET)
    };
    for (bit, flag, uses) in [
        (T::TEXTURE_BINDING, V::SAMPLED, U::RESOURCE),
        (
            T::STORAGE_BINDING,
            V::STORAGE,
            U::STORAGE_WRITE_ONLY | U::STORAGE_READ_ONLY | U::STORAGE_READ_WRITE,
        ),
        (T::COPY_SRC, V::TRANSFER_SRC, U::COPY_SRC),
        (T::COPY_DST, V::TRANSFER_DST, U::COPY_DST),
    ] {
        if t.contains(bit) {
            usage |= flag;
            state |= uses;
        }
    }
    (usage, state)
}

fn descriptor(image: Image) -> wgpu::hal::TextureDescriptor<'static> {
    wgpu::hal::TextureDescriptor {
        label: Some("XRack Vulkan alias"),
        size: image.size,
        mip_level_count: image.mips,
        sample_count: image.samples,
        dimension: wgpu::TextureDimension::D2,
        format: image.format,
        usage: usages(image).1,
        memory_flags: wgpu::hal::MemoryFlags::empty(),
        view_formats: vec![],
    }
}

/// A compute snapshot may be copied by a different Vulkan family. The
/// image is never suballocated or exposed outside the two queues.
pub(in crate::rdg) fn shared_texture(
    d: &wgpu::Device,
    lane: &crate::rdg::vulkan::Lane,
    desc: &wgpu::TextureDescriptor<'_>,
) -> Result<wgpu::Texture, String> {
    let image = Image {
        slot: 0,
        first: 0,
        last: 0,
        last_access: Access::CopyDst,
        size: desc.size,
        format: desc.format,
        samples: 1,
        mips: desc.mip_level_count,
        usage: desc.usage,
        payload: 0,
    };
    // SAFETY: the descriptor is a non-aliased, single-sample 2D image.
    // The device and both distinct families were opened together.
    let hal = unsafe { d.as_hal::<Vulkan>() }.ok_or("missing Vulkan compute device")?;
    let raw = lane.shared_device(hal.raw_device())?;
    let (graphics, compute) = lane.families();
    let families = [graphics, compute];
    let instance = hal.shared_instance().raw_instance();
    let physical = hal.raw_physical_device();
    if hal.shared_instance().instance_api_version() < vk::API_VERSION_1_1
        || unsafe { instance.get_physical_device_properties(physical) }.api_version
            < vk::API_VERSION_1_1
    {
        return Err("concurrent images require dedicated allocation".into());
    }
    let format = formats::vulkan(desc.format)?;
    let flags = if descriptor(image).is_cube_compatible() {
        vk::ImageCreateFlags::CUBE_COMPATIBLE
    } else {
        vk::ImageCreateFlags::empty()
    };
    let create = vk::ImageCreateInfo::default()
        .flags(flags)
        .image_type(vk::ImageType::TYPE_2D)
        .extent(vk::Extent3D {
            width: desc.size.width,
            height: desc.size.height,
            depth: 1,
        })
        .format(format)
        .mip_levels(desc.mip_level_count)
        .array_layers(desc.size.depth_or_array_layers)
        .samples(vk::SampleCountFlags::TYPE_1)
        .tiling(vk::ImageTiling::OPTIMAL)
        .usage(usages(image).0)
        .sharing_mode(vk::SharingMode::CONCURRENT)
        .queue_family_indices(&families);
    // SAFETY: on every error path Allocation destroys the image before
    // releasing its memory. The callback owns it after HAL wrapping.
    let native = unsafe {
        let support = instance
            .get_physical_device_image_format_properties(
                physical,
                format,
                create.image_type,
                create.tiling,
                create.usage,
                create.flags,
            )
            .map_err(error)?;
        if support.max_extent.width < desc.size.width
            || support.max_extent.height < desc.size.height
            || support.max_array_layers < desc.size.depth_or_array_layers
            || support.max_mip_levels < desc.mip_level_count
            || !support.sample_counts.contains(vk::SampleCountFlags::TYPE_1)
        {
            return Err("unsupported native compute dimensions".into());
        }
        let handle = raw.create_image(&create, None).map_err(error)?;
        let mut allocation = Allocation {
            raw: raw.clone(),
            handle,
            block: None,
        };
        let req = raw.get_image_memory_requirements(handle);
        let props = instance.get_physical_device_memory_properties(physical);
        let memory_type = props
            .memory_types_as_slice()
            .iter()
            .enumerate()
            .position(|(i, m)| {
                let flags = m.property_flags;
                req.memory_type_bits & (1 << i) != 0
                    && flags.contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
                    && !flags.intersects(
                        vk::MemoryPropertyFlags::PROTECTED
                            | vk::MemoryPropertyFlags::LAZILY_ALLOCATED,
                    )
            })
            .ok_or("missing compute image memory")?;
        let mut owner = vk::MemoryDedicatedAllocateInfo::default().image(handle);
        let info = vk::MemoryAllocateInfo::default()
            .memory_type_index(memory_type as u32)
            .allocation_size(req.size)
            .push_next(&mut owner);
        let memory = raw.allocate_memory(&info, None).map_err(error)?;
        allocation.block = Some(Arc::new(Memory {
            raw: raw.clone(),
            memory,
        }));
        raw.bind_image_memory(handle, memory, 0).map_err(error)?;
        hal.texture_from_raw(
            handle,
            &descriptor(image),
            Some(Box::new(move || drop(allocation))),
            wgpu::hal::vulkan::TextureMemory::External,
        )
    };
    drop(hal);
    // SAFETY: membership and usage match the HAL descriptor. Every fork
    // starts with a complete copy or attachment clear on the primary queue.
    Ok(unsafe {
        d.create_texture_from_hal::<Vulkan>(native, desc, wgpu::TextureUses::UNINITIALIZED)
    })
}

pub(super) fn allocate(
    device: &wgpu::Device,
    plan: &Plan,
    images: &[Image],
    budget: Option<u64>,
    pool: &Pool,
) -> Result<PlacementResult, String> {
    // SAFETY: borrow only while querying or creating native resources. No
    // wgpu device method is called with its HAL guard held.
    let hal = unsafe { device.as_hal::<Vulkan>() }.ok_or("Vulkan device unavailable")?;
    let raw = Arc::new(hal.raw_device().clone());
    let instance = hal.shared_instance().raw_instance();
    let physical = hal.raw_physical_device();
    let props = unsafe { instance.get_physical_device_properties(physical) };
    if props.api_version < vk::API_VERSION_1_1
        || hal.shared_instance().instance_api_version() < vk::API_VERSION_1_1
    {
        return PlacementResult::ordinary(plan, budget);
    }
    let memory = unsafe { instance.get_physical_device_memory_properties(physical) };
    let mask = memory
        .memory_types_as_slice()
        .iter()
        .enumerate()
        .fold(0u32, |m, (i, t)| {
            if t.property_flags
                .contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
                && !t.property_flags.intersects(
                    vk::MemoryPropertyFlags::LAZILY_ALLOCATED | vk::MemoryPropertyFlags::PROTECTED,
                )
            {
                m | (1 << i)
            } else {
                m
            }
        });
    let mut pending = BTreeMap::new();
    let mut requirements = Vec::new();
    for &image in images {
        let mut flags = vk::ImageCreateFlags::ALIAS;
        if descriptor(image).is_cube_compatible() {
            flags |= vk::ImageCreateFlags::CUBE_COMPATIBLE;
        }
        let (usage, _) = usages(image);
        let format = formats::vulkan(image.format)?;
        // SAFETY: check the complete tuple, including ALIAS, before creation.
        let Ok(support) = (unsafe {
            instance.get_physical_device_image_format_properties(
                physical,
                format,
                vk::ImageType::TYPE_2D,
                vk::ImageTiling::OPTIMAL,
                usage,
                flags,
            )
        }) else {
            continue;
        };
        let samples = vk::SampleCountFlags::from_raw(image.samples);
        if !support.sample_counts.contains(samples)
            || support.max_extent.width < image.size.width
            || support.max_extent.height < image.size.height
            || support.max_mip_levels < image.mips
            || support.max_array_layers < image.size.depth_or_array_layers
        {
            continue;
        }
        let info = vk::ImageCreateInfo::default()
            .flags(flags)
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D {
                width: image.size.width,
                height: image.size.height,
                depth: 1,
            })
            .mip_levels(image.mips)
            .array_layers(image.size.depth_or_array_layers)
            .samples(samples)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(usage)
            .initial_layout(vk::ImageLayout::UNDEFINED)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        let handle = unsafe { raw.create_image(&info, None) }.map_err(error)?;
        let allocation = Allocation {
            raw: raw.clone(),
            handle,
            block: None,
        };
        let mut dedicated = vk::MemoryDedicatedRequirements::default();
        let mut out = vk::MemoryRequirements2::default().push_next(&mut dedicated);
        unsafe {
            raw.get_image_memory_requirements2(
                &vk::ImageMemoryRequirementsInfo2::default().image(handle),
                &mut out,
            )
        };
        let r = out.memory_requirements;
        if dedicated.requires_dedicated_allocation != 0 {
            continue;
        }
        requirements.push(Requirement {
            image,
            bytes: r.size,
            offset: 0,
            alignment: r.alignment,
            mask: mask & r.memory_type_bits,
        });
        pending.insert(image.slot, allocation);
    }
    let mut placement = Placement::schedule(requirements, plan, budget)?;
    if placement.blocks.is_empty() {
        return PlacementResult::ordinary(plan, budget);
    }
    let mut wrapped = Vec::new();
    let mut leases = Vec::new();
    for block in placement.blocks {
        let info = vk::MemoryAllocateInfo::default()
            .allocation_size(block.bytes)
            .memory_type_index(block.mask.trailing_zeros());
        let key = pool::Key {
            bytes: block.bytes,
            class: u64::from(info.memory_type_index),
        };
        let (value, lease, hit) = pool.acquire(key, || {
            // SAFETY: only non-dedicated blocks of this exact memory type,
            // size and logical device enter the queue-retired pool.
            Ok(pool::Block::Vulkan(Arc::new(Memory {
                raw: raw.clone(),
                memory: unsafe { raw.allocate_memory(&info, None) }.map_err(error)?,
            })))
        })?;
        let mem = match value {
            pool::Block::Vulkan(v) => v,
            #[cfg(target_os = "windows")]
            _ => return Err("incorrect Vulkan heap backend".into()),
        };
        if hit {
            placement.report.recycled_bytes += block.bytes;
        }
        leases.push(lease);
        for r in block.images {
            let image = r.image;
            let mut allocation = pending.remove(&image.slot).ok_or("missing Vulkan image")?;
            // SAFETY: placement checked alignment, extent and memory type.
            // Overlapping coordinates are confined to disjoint lifetimes.
            unsafe { raw.bind_image_memory(allocation.handle, mem.memory, r.offset) }
                .map_err(error)?;
            allocation.block = Some(mem.clone());
            let desc = descriptor(image);
            let texture = unsafe {
                hal.texture_from_raw(
                    allocation.handle,
                    &desc,
                    Some(Box::new(move || drop(allocation))),
                    wgpu::hal::vulkan::TextureMemory::External,
                )
            };
            wrapped.push((image, texture));
        }
    }
    drop(hal);
    let mut textures = BTreeMap::new();
    for (image, texture) in wrapped {
        // SAFETY: single-use wrappers start in UNDEFINED. The activation
        // initializes all planes after the prior owner's visibility fence.
        let t = unsafe {
            device.create_texture_from_hal::<Vulkan>(
                texture,
                &image.descriptor(),
                wgpu::TextureUses::UNINITIALIZED,
            )
        };
        textures.insert(image.slot, t);
    }
    let mut markers = Markers {
        _leases: leases,
        _device: device.clone(),
        raw,
        events: Vec::new(),
        edges: Vec::new(),
    };
    for s in &placement.report.switches {
        let event = if s.split() {
            let event = unsafe {
                markers
                    .raw
                    .create_event(&vk::EventCreateInfo::default(), None)
            }
            .map_err(error)?;
            markers.events.push(event);
            Some(event)
        } else {
            None
        };
        markers.edges.push((s.release + 1, s.acquire, event));
    }
    Ok(PlacementResult {
        report: placement.report,
        textures,
        markers: super::Markers::Vulkan(markers),
    })
}

pub(super) struct Markers {
    _leases: Vec<pool::Lease>,
    _device: wgpu::Device,
    raw: Arc<ash::Device>,
    events: Vec<vk::Event>,
    edges: Vec<(usize, usize, Option<vk::Event>)>,
}
impl Drop for Markers {
    fn drop(&mut self) {
        // SAFETY: retained through queue retirement, or never submitted.
        for e in self.events.drain(..) {
            unsafe { self.raw.destroy_event(e, None) };
        }
    }
}
impl Markers {
    pub fn submit(
        &self,
        d: &wgpu::Device,
        q: &wgpu::Queue,
        pieces: Vec<(usize, wgpu::CommandBuffer)>,
    ) -> Result<wgpu::SubmissionIndex, String> {
        self.submit_epoch(d, q, pieces, false)
    }
    pub fn submit_epoch(
        &self,
        d: &wgpu::Device,
        q: &wgpu::Queue,
        pieces: Vec<(usize, wgpu::CommandBuffer)>,
        prior_view: bool,
    ) -> Result<wgpu::SubmissionIndex, String> {
        // SAFETY: use the same graphics queue as the device that owns the events.
        let raw_queue = unsafe { d.as_hal::<Vulkan>() }
            .ok_or("expected Vulkan device")?
            .raw_queue();
        if unsafe { q.as_hal::<Vulkan>() }
            .ok_or("expected Vulkan queue")?
            .as_raw()
            != raw_queue
        {
            return Err("incorrect Vulkan queue".into());
        }
        let mut buffers = Vec::with_capacity(pieces.len() * 2);
        for (start, commands) in pieces {
            if start != 0 || prior_view {
                // A separate command buffer puts the memory dependency before
                // wgpu's submission-time UNDEFINED-to-attachment transition.
                let mut marker = d.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("XRack alias dependency"),
                });
                let stage = vk::PipelineStageFlags::ALL_COMMANDS;
                let access = vk::AccessFlags::MEMORY_WRITE | vk::AccessFlags::MEMORY_READ;
                let barriers = [vk::MemoryBarrier::default()
                    .src_access_mask(access)
                    .dst_access_mask(access)];
                // SAFETY: the callback only appends synchronization commands.
                // Events are single-use, set and waited on the same queue.
                unsafe {
                    marker.as_hal_mut::<Vulkan, _, _>(|v| {
                        let cmd = v?.raw_handle();
                        // A new view has fresh image handles sharing a
                        // previous view's bytes. Complete every old access
                        // before the first UNDEFINED layout transition.
                        if prior_view && start == 0 {
                            self.raw.cmd_pipeline_barrier(
                                cmd,
                                stage,
                                stage,
                                vk::DependencyFlags::empty(),
                                &barriers,
                                &[],
                                &[],
                            );
                        }
                        for &(a, b, event) in &self.edges {
                            if a == start
                                && let Some(ev) = event
                            {
                                self.raw.cmd_set_event(cmd, ev, stage);
                            }
                            if b == start {
                                if let Some(ev) = event {
                                    self.raw.cmd_wait_events(
                                        cmd,
                                        &[ev],
                                        stage,
                                        stage,
                                        &barriers,
                                        &[],
                                        &[],
                                    );
                                } else {
                                    self.raw.cmd_pipeline_barrier(
                                        cmd,
                                        stage,
                                        stage,
                                        vk::DependencyFlags::empty(),
                                        &barriers,
                                        &[],
                                        &[],
                                    );
                                }
                            }
                        }
                        Some(())
                    })
                }
                .ok_or("Vulkan encoder unavailable")?;
                buffers.push(marker.finish());
            }
            buffers.push(commands);
        }
        Ok(q.submit(buffers))
    }
}
