use super::*;
use ash::vk;
use std::sync::Arc;
use wgpu::hal::api::Vulkan;

fn error(e: vk::Result) -> String {
    format!("Vulkan transient placement: {e:?}")
}
struct Memory {
    raw: ash::Device,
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
    raw: ash::Device,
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
fn format(f: wgpu::TextureFormat) -> Result<vk::Format, String> {
    use wgpu::TextureFormat as T;
    Ok(match f {
        T::Rgba8Unorm => vk::Format::R8G8B8A8_UNORM,
        T::Bgra8Unorm => vk::Format::B8G8R8A8_UNORM,
        T::Rgba16Float => vk::Format::R16G16B16A16_SFLOAT,
        T::Rg16Float => vk::Format::R16G16_SFLOAT,
        T::R32Float => vk::Format::R32_SFLOAT,
        T::Depth32Float => vk::Format::D32_SFLOAT,
        T::Depth16Unorm => vk::Format::D16_UNORM,
        _ => return Err("unsupported Vulkan heap format".into()),
    })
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

pub(super) fn allocate(
    device: &wgpu::Device,
    plan: &Plan,
    images: &[Image],
    budget: Option<u64>,
) -> Result<PlacementResult, String> {
    // SAFETY: borrow only while querying or creating native resources. No
    // wgpu device method is called with its HAL guard held.
    let hal = unsafe { device.as_hal::<Vulkan>() }.ok_or("Vulkan device unavailable")?;
    let raw = hal.raw_device().clone();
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
        let format = format(image.format)?;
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
    let placement = Placement::schedule(requirements, plan, budget)?;
    if placement.blocks.is_empty() {
        return PlacementResult::ordinary(plan, budget);
    }
    let mut wrapped = Vec::new();
    for block in placement.blocks {
        let info = vk::MemoryAllocateInfo::default()
            .allocation_size(block.bytes)
            .memory_type_index(block.mask.trailing_zeros());
        let mem = Arc::new(Memory {
            raw: raw.clone(),
            memory: unsafe { raw.allocate_memory(&info, None) }.map_err(error)?,
        });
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
        // SAFETY: single-use wrappers start in UNDEFINED. The first operation
        // on each is a full attachment clear, after the prior owner's visibility fence.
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
    _device: wgpu::Device,
    raw: ash::Device,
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
            if start != 0 {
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
