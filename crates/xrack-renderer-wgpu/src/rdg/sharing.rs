//! Concurrent Vulkan storage is private to a compute lane. Snapshots
//! and publications are synchronized with semaphores. The host never
//! hands the imported buffers themselves to another queue family.
use ash::vk;
use wgpu::hal::api::Vulkan;

struct Shared {
    raw: std::sync::Arc<ash::Device>,
    buffer: vk::Buffer,
    allocation: vk::DeviceMemory,
}
impl Drop for Shared {
    fn drop(&mut self) {
        // SAFETY: on failure the buffer never escaped. On success the HAL
        // releases this owner after the last native and managed commands.
        unsafe {
            self.raw.destroy_buffer(self.buffer, None);
            if self.allocation != vk::DeviceMemory::null() {
                self.raw.free_memory(self.allocation, None);
            }
        }
    }
}

pub(super) fn concurrent(
    d: &wgpu::Device,
    lane: &super::vulkan::Lane,
    desc: &wgpu::BufferDescriptor<'_>,
) -> Result<wgpu::Buffer, String> {
    use vk::MemoryPropertyFlags as M;
    use wgpu::BufferUsages as B;
    if desc.mapped_at_creation
        || desc.usage.difference(B::INDIRECT | B::INDEX | B::VERTEX)
            != (B::STORAGE | B::UNIFORM | B::COPY_SRC | B::COPY_DST)
        || desc.size == 0
        || desc.size > d.limits().max_buffer_size
        || desc.size > isize::MAX as u64
    {
        return Err("invalid shared compute descriptor".into());
    }
    let (raw, props) = {
        // SAFETY: the lane and the logical device came from a single HAL
        // open. Do not hold the HAL guard across a wgpu API call.
        let hal = unsafe { d.as_hal::<Vulkan>() }.ok_or("expected a Vulkan device")?;
        let props = unsafe {
            hal.shared_instance()
                .raw_instance()
                .get_physical_device_memory_properties(hal.raw_physical_device())
        };
        (lane.shared_device(hal.raw_device())?, props)
    };
    let (graphics, compute) = lane.families();
    let families = [graphics, compute];
    let mut usage = vk::BufferUsageFlags::STORAGE_BUFFER
        | vk::BufferUsageFlags::UNIFORM_BUFFER
        | vk::BufferUsageFlags::TRANSFER_DST
        | vk::BufferUsageFlags::TRANSFER_SRC;
    for (flag, native) in [
        (B::INDIRECT, vk::BufferUsageFlags::INDIRECT_BUFFER),
        (B::INDEX, vk::BufferUsageFlags::INDEX_BUFFER),
        (B::VERTEX, vk::BufferUsageFlags::VERTEX_BUFFER),
    ] {
        if desc.usage.contains(flag) {
            usage |= native;
        }
    }
    let create = vk::BufferCreateInfo::default()
        .size(desc.size)
        .usage(usage)
        .sharing_mode(vk::SharingMode::CONCURRENT)
        .queue_family_indices(&families);
    let error = |e: vk::Result| format!("Vulkan compute storage: {e:?}");
    // SAFETY: both family indices are distinct and enabled by the device.
    let mut shared = Shared {
        buffer: unsafe { raw.create_buffer(&create, None) }.map_err(error)?,
        raw,
        allocation: vk::DeviceMemory::null(),
    };
    let raw = &shared.raw;
    let req = unsafe { raw.get_buffer_memory_requirements(shared.buffer) };
    // HAL imports require initialized memory. Prefer the local visible
    // heap. A coherent host allocation is also legal on a discrete GPU.
    let mut types = props
        .memory_types_as_slice()
        .iter()
        .enumerate()
        .filter(|(i, ty)| {
            req.memory_type_bits & (1 << i) != 0
                && ty
                    .property_flags
                    .contains(M::HOST_VISIBLE | M::HOST_COHERENT)
                && !ty
                    .property_flags
                    .intersects(M::PROTECTED | M::LAZILY_ALLOCATED)
        })
        .collect::<Vec<_>>();
    types.sort_by_key(|(_, ty)| !ty.property_flags.contains(M::DEVICE_LOCAL));
    // The device negotiation permits this path only on Vulkan 1.1+.
    let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().buffer(shared.buffer);
    for (index, _) in types {
        let allocation = vk::MemoryAllocateInfo::default()
            .allocation_size(req.size)
            .memory_type_index(index as u32)
            .push_next(&mut dedicated);
        match unsafe { raw.allocate_memory(&allocation, None) } {
            Ok(v) => {
                shared.allocation = v;
                break;
            }
            Err(vk::Result::ERROR_OUT_OF_DEVICE_MEMORY) => continue,
            Err(e) => return Err(error(e)),
        }
    }
    if shared.allocation == vk::DeviceMemory::null() {
        return Err("no initialized concurrent storage heap available".into());
    }
    // SAFETY: dedicated, compatible memory at aligned offset zero. The
    // whole initialized range is coherent and unmapped before publication.
    let hal = unsafe {
        raw.bind_buffer_memory(shared.buffer, shared.allocation, 0)
            .map_err(error)?;
        let p = raw
            .map_memory(shared.allocation, 0, desc.size, vk::MemoryMapFlags::empty())
            .map_err(error)?;
        std::ptr::write_bytes(p.cast::<u8>(), 0, desc.size as usize);
        raw.unmap_memory(shared.allocation);
        wgpu::hal::vulkan::Buffer::from_raw_externally_owned(
            shared.buffer,
            Box::new(move || drop(shared)),
        )
    };
    // SAFETY: same device and exact buffer usage. The callback owns both
    // Vulkan handles until HAL destruction. No mapping flags are exposed.
    Ok(unsafe { d.create_buffer_from_hal::<Vulkan>(hal, desc) })
}
