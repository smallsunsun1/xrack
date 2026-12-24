//! A fixed-size ring of dedicated VkImages shared between two trusted players.
//! Only device identifiers and OS handles cross processes. The existing slot
//! lease and completion protocol fences both sides of each ownership transfer.
use super::{PendingFrame, SLOTS, invalid, wgpu};
use ash::{khr, vk};
use std::{
    fs::File,
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use wgpu::hal::api::Vulkan;

const WIDTH: u32 = 3840;
const HEIGHT: u32 = 2160;
#[cfg(target_os = "linux")]
const KIND: vk::ExternalMemoryHandleTypeFlags = vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD;
#[cfg(windows)]
const KIND: vk::ExternalMemoryHandleTypeFlags = vk::ExternalMemoryHandleTypeFlags::OPAQUE_WIN32;
type Header = [u8; 80];

fn failure(e: vk::Result) -> io::Error {
    invalid(format!("Vulkan external image: {e}"))
}
fn usage() -> vk::ImageUsageFlags {
    vk::ImageUsageFlags::TRANSFER_SRC | vk::ImageUsageFlags::TRANSFER_DST
}
fn format() -> vk::Format {
    vk::Format::R8G8B8A8_UNORM
}

struct Allocation {
    // Keep the underlying device alive until the dedicated allocation is released.
    device: wgpu::Device,
    raw: ash::Device,
    image: vk::Image,
    memory: vk::DeviceMemory,
    family: u32,
    first: AtomicBool,
    #[cfg(windows)]
    handle: Option<std::os::windows::io::OwnedHandle>,
}
impl Drop for Allocation {
    fn drop(&mut self) {
        // SAFETY: only this wrapper owns these handles. Every recorded copy
        // keeps a reference alive until the queue reports completion.
        unsafe {
            self.raw.destroy_image(self.image, None);
            if self.memory != vk::DeviceMemory::null() {
                self.raw.free_memory(self.memory, None);
            }
        }
    }
}
#[cfg(target_os = "linux")]
mod handles {
    use super::*;
    use rustix::net::*;
    use std::{
        mem::MaybeUninit,
        os::fd::{AsFd, AsRawFd, FromRawFd, IntoRawFd, OwnedFd},
    };
    pub fn receive(file: &File, expected: &Header) -> io::Result<OwnedFd> {
        let mut bytes = [0; 80];
        let mut ancillary = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
        let mut buf = RecvAncillaryBuffer::new(&mut ancillary);
        let msg = recvmsg(
            file,
            &mut [io::IoSliceMut::new(&mut bytes)],
            &mut buf,
            RecvFlags::CMSG_CLOEXEC,
        )?;
        let mut fds = vec![];
        for item in buf.drain() {
            if let RecvAncillaryMessage::ScmRights(rights) = item {
                fds.extend(rights);
            }
        }
        if msg
            .flags
            .intersects(ReturnFlags::CTRUNC | ReturnFlags::TRUNC)
            || msg.bytes != bytes.len()
            || bytes != *expected
            || fds.len() != 1
        {
            return Err(invalid(
                "Invalid Vulkan descriptor or incompatible graphics device",
            ));
        }
        fds.pop()
            .ok_or_else(|| invalid("Missing Vulkan descriptor"))
    }
    pub fn allocate(
        slot: &mut Allocation,
        instance: &ash::Instance,
        file: &File,
        header: Header,
        export: bool,
        info: &mut vk::MemoryAllocateInfo<'_>,
    ) -> io::Result<()> {
        let loader = khr::external_memory_fd::Device::new(instance, &slot.raw);
        // SAFETY: the extension is enabled. A successful Vulkan import consumes
        // exactly one owned descriptor. On failure Rust still closes it.
        unsafe {
            if export {
                let mut out = vk::ExportMemoryAllocateInfo::default().handle_types(KIND);
                slot.memory = slot
                    .raw
                    .allocate_memory(&info.push_next(&mut out), None)
                    .map_err(failure)?;
                let get = vk::MemoryGetFdInfoKHR::default()
                    .memory(slot.memory)
                    .handle_type(KIND);
                let fd = OwnedFd::from_raw_fd(loader.get_memory_fd(&get).map_err(failure)?);
                let fds = [fd.as_fd()];
                let mut ancillary = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
                let mut buf = SendAncillaryBuffer::new(&mut ancillary);
                if !buf.push(SendAncillaryMessage::ScmRights(&fds))
                    || sendmsg(
                        file,
                        &[io::IoSlice::new(&header)],
                        &mut buf,
                        SendFlags::NOSIGNAL,
                    )? != header.len()
                {
                    return Err(invalid("Cannot send Vulkan memory descriptor"));
                }
            } else {
                let fd = receive(file, &header)?;
                let mut input = vk::ImportMemoryFdInfoKHR::default()
                    .handle_type(KIND)
                    .fd(fd.as_raw_fd());
                slot.memory = slot
                    .raw
                    .allocate_memory(&info.push_next(&mut input), None)
                    .map_err(failure)?;
                let _ = fd.into_raw_fd();
            }
        }
        Ok(())
    }
}
#[cfg(windows)]
mod handles {
    use super::*;
    use std::{
        io::{Read, Seek, SeekFrom, Write},
        os::windows::io::{FromRawHandle, OwnedHandle},
    };
    pub fn allocate(
        slot: &mut Allocation,
        instance: &ash::Instance,
        mut file: &File,
        mut header: Header,
        export: bool,
        info: &mut vk::MemoryAllocateInfo<'_>,
    ) -> io::Result<()> {
        let loader = khr::external_memory_win32::Device::new(instance, &slot.raw);
        let offset = u64::from(header[0]) * header.len() as u64;
        file.seek(SeekFrom::Start(offset))?;
        if export {
            let token = tempfile::Builder::new()
                .prefix("")
                .rand_bytes(32)
                .tempfile()?;
            let name = token
                .path()
                .file_name()
                .and_then(|s| s.to_str())
                .filter(|s| s.len() == 32)
                .ok_or_else(|| invalid("Cannot generate a local Vulkan resource name"))?;
            header[48..].copy_from_slice(name.as_bytes());
        } else {
            let mut received = [0u8; 80];
            file.read_exact(&mut received)?;
            if received[..48] != header[..48] {
                return Err(invalid("Vulkan device or memory layout mismatch"));
            }
            header = received;
        }
        let name = std::str::from_utf8(&header[48..]).map_err(io::Error::other)?;
        if !name.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(invalid("Invalid Vulkan object name"));
        }
        let wide: Vec<_> = format!("Local\\XRack-{name}")
            .encode_utf16()
            .chain([0])
            .collect();
        // SAFETY: the UTF-16 name remains live through allocation. The exported
        // NT handle stays owned by this slot until it is closed on drop.
        unsafe {
            if export {
                let mut out = vk::ExportMemoryAllocateInfo::default().handle_types(KIND);
                let mut named = vk::ExportMemoryWin32HandleInfoKHR::default()
                    .name(wide.as_ptr())
                    .dw_access(0x10000000);
                slot.memory = slot
                    .raw
                    .allocate_memory(&info.push_next(&mut out).push_next(&mut named), None)
                    .map_err(failure)?;
                let get = vk::MemoryGetWin32HandleInfoKHR::default()
                    .memory(slot.memory)
                    .handle_type(KIND);
                let handle = loader.get_memory_win32_handle(&get).map_err(failure)?;
                if handle == 0 || handle == -1 {
                    return Err(invalid("Driver returned an invalid shared handle"));
                }
                slot.handle = Some(OwnedHandle::from_raw_handle(handle as *mut _));
                file.write_all(&header)?;
            } else {
                let mut input = vk::ImportMemoryWin32HandleInfoKHR::default()
                    .handle_type(KIND)
                    .name(wide.as_ptr());
                slot.memory = slot
                    .raw
                    .allocate_memory(&info.push_next(&mut input), None)
                    .map_err(failure)?;
            }
        }
        Ok(())
    }
}

pub(super) struct Images {
    slots: Vec<Arc<Allocation>>,
    writing: bool,
}
impl Images {
    pub(super) fn open(file: &File, device: &wgpu::Device, writing: bool) -> io::Result<Self> {
        // SAFETY: the HAL device is borrowed for allocation. We never assume
        // Vulkan for a GL, DX12 or software device.
        let hal = unsafe { device.as_hal::<Vulkan>() }
            .ok_or_else(|| invalid("Select the Vulkan backend for native sharing"))?;
        #[cfg(target_os = "linux")]
        let extension = khr::external_memory_fd::NAME;
        #[cfg(windows)]
        let extension = khr::external_memory_win32::NAME;
        if !hal.enabled_device_extensions().contains(&extension) {
            return Err(invalid("Driver does not expose external memory"));
        }
        let raw = hal.raw_device();
        let instance = hal.shared_instance().raw_instance();
        let physical = hal.raw_physical_device();
        let mut props = vk::PhysicalDeviceIDProperties::default();
        let mut support = vk::ExternalImageFormatProperties::default();
        let mut query = vk::PhysicalDeviceExternalImageFormatInfo::default().handle_type(KIND);
        let desc = vk::PhysicalDeviceImageFormatInfo2::default()
            .format(format())
            .ty(vk::ImageType::TYPE_2D)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(usage())
            .push_next(&mut query);
        let mut limits = vk::ImageFormatProperties2::default().push_next(&mut support);
        // SAFETY: queried handles originate on this instance and all output
        // chains remain valid for the duration of the calls.
        let memory = unsafe {
            if instance
                .get_physical_device_properties(physical)
                .api_version
                < vk::API_VERSION_1_1
            {
                return Err(invalid("Vulkan 1.1 is required"));
            }
            instance.get_physical_device_properties2(
                physical,
                &mut vk::PhysicalDeviceProperties2::default().push_next(&mut props),
            );
            instance
                .get_physical_device_image_format_properties2(physical, &desc, &mut limits)
                .map_err(failure)?;
            instance.get_physical_device_memory_properties(physical)
        };
        let max = limits.image_format_properties.max_extent;
        let required =
            vk::ExternalMemoryFeatureFlags::EXPORTABLE | vk::ExternalMemoryFeatureFlags::IMPORTABLE;
        if max.width < WIDTH
            || max.height < HEIGHT
            || !support
                .external_memory_properties
                .external_memory_features
                .contains(required)
        {
            return Err(invalid(
                "Cannot share a dedicated 4K RGBA image on this adapter",
            ));
        }
        let mut slots = Vec::new();
        for n in 0..SLOTS {
            let mut ext = vk::ExternalMemoryImageCreateInfo::default().handle_types(KIND);
            let create = vk::ImageCreateInfo::default()
                .image_type(vk::ImageType::TYPE_2D)
                .format(format())
                .extent(vk::Extent3D {
                    width: WIDTH,
                    height: HEIGHT,
                    depth: 1,
                })
                .mip_levels(1)
                .array_layers(1)
                .samples(vk::SampleCountFlags::TYPE_1)
                .usage(usage())
                .tiling(vk::ImageTiling::OPTIMAL)
                .sharing_mode(vk::SharingMode::EXCLUSIVE)
                .push_next(&mut ext);
            // SAFETY: image limits and handle compatibility were checked above.
            let image = unsafe { raw.create_image(&create, None) }.map_err(failure)?;
            let mut slot = Allocation {
                device: device.clone(),
                raw: raw.clone(),
                image,
                memory: vk::DeviceMemory::null(),
                family: hal.queue_family_index(),
                first: AtomicBool::new(writing),
                #[cfg(windows)]
                handle: None,
            };
            // SAFETY: this device owns the new image.
            let req = unsafe { raw.get_image_memory_requirements(image) };
            let index = (0..memory.memory_type_count)
                .find(|&i| {
                    req.memory_type_bits & (1 << i) != 0
                        && memory.memory_types[i as usize]
                            .property_flags
                            .contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
                })
                .ok_or_else(|| invalid("Missing device-local image memory"))?;
            let mut header = [0u8; 80];
            header[0] = n as u8;
            header[1] = 1;
            header[4..8].copy_from_slice(&index.to_le_bytes());
            header[8..16].copy_from_slice(&req.size.to_le_bytes());
            header[16..32].copy_from_slice(&props.device_uuid);
            header[32..48].copy_from_slice(&props.driver_uuid);
            let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(image);
            let mut info = vk::MemoryAllocateInfo::default()
                .allocation_size(req.size)
                .memory_type_index(index)
                .push_next(&mut dedicated);
            handles::allocate(&mut slot, instance, file, header, writing, &mut info)?;
            // SAFETY: memory is dedicated to this matching image and the peers
            // checked UUIDs, allocation size, slot number and memory type.
            unsafe { raw.bind_image_memory(image, slot.memory, 0) }.map_err(failure)?;
            slots.push(Arc::new(slot));
        }
        Ok(Self { slots, writing })
    }

    pub(super) fn copy(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        local: &wgpu::Texture,
        index: usize,
        writing: bool,
    ) -> io::Result<()> {
        let slot = self
            .slots
            .get(index)
            .ok_or_else(|| invalid("Invalid external frame slot"))?;
        if slot.device != *device
            || self.writing != writing
            || local.width() > WIDTH
            || local.height() > HEIGHT
            || local.format() != wgpu::TextureFormat::Rgba8Unorm
        {
            return Err(invalid("External frame mismatch"));
        }
        // SAFETY: compare native device identities while the HAL guard is live.
        // Never submit handles to another logical device on the same adapter.
        if !unsafe { queue.as_hal::<Vulkan>() }
            .is_some_and(|queue| queue.raw_device().handle() == slot.raw.handle())
        {
            return Err(invalid("Vulkan queue belongs to another device"));
        }
        let mut prepare = device.create_command_encoder(&Default::default());
        if !writing {
            // Tell the wgpu initialization tracker about the imported pixels
            // before the normal compositor samples this local texture.
            let _pass = prepare.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &local.create_view(&Default::default()),
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
        }
        let state = if writing {
            wgpu::TextureUses::COPY_SRC
        } else {
            wgpu::TextureUses::COPY_DST
        };
        prepare.transition_resources(
            std::iter::empty(),
            std::iter::once(wgpu::TextureTransition {
                texture: local,
                selector: None,
                state,
            }),
        );
        let mut raw = device.create_command_encoder(&Default::default());
        let size = vk::Extent3D {
            width: local.width(),
            height: local.height(),
            depth: 1,
        };
        // SAFETY: wgpu and HAL commands use distinct encoders. The first
        // encoder establishes local's tracked transfer layout. The raw copy
        // does not change it. The caller owns this slot's exclusive lease.
        unsafe {
            let texture = local
                .as_hal::<Vulkan>()
                .ok_or_else(|| invalid("Not a Vulkan texture"))?;
            let image = texture.raw_handle();
            raw.as_hal_mut::<Vulkan, _, _>(|encoder| {
                let cmd = encoder
                    .ok_or_else(|| invalid("Missing Vulkan encoder"))?
                    .raw_handle();
                let range = vk::ImageSubresourceRange::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .level_count(1)
                    .layer_count(1);
                let layer = vk::ImageSubresourceLayers::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .layer_count(1);
                let access = if writing {
                    vk::AccessFlags::TRANSFER_WRITE
                } else {
                    vk::AccessFlags::TRANSFER_READ
                };
                let first = slot.first.swap(false, Ordering::AcqRel);
                let general = vk::ImageLayout::GENERAL;
                let acquire = vk::ImageMemoryBarrier::default()
                    .image(slot.image)
                    .subresource_range(range)
                    .old_layout(if first {
                        vk::ImageLayout::UNDEFINED
                    } else {
                        general
                    })
                    .new_layout(general)
                    .src_queue_family_index(if first {
                        vk::QUEUE_FAMILY_IGNORED
                    } else {
                        vk::QUEUE_FAMILY_EXTERNAL
                    })
                    .dst_queue_family_index(if first {
                        vk::QUEUE_FAMILY_IGNORED
                    } else {
                        slot.family
                    })
                    .dst_access_mask(access);
                slot.raw.cmd_pipeline_barrier(
                    cmd,
                    vk::PipelineStageFlags::TOP_OF_PIPE,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &[acquire],
                );
                let (src, src_layout, dst, dst_layout) = if writing {
                    (
                        image,
                        vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                        slot.image,
                        general,
                    )
                } else {
                    (
                        slot.image,
                        general,
                        image,
                        vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    )
                };
                let copy = vk::ImageCopy::default()
                    .src_subresource(layer)
                    .dst_subresource(layer)
                    .extent(size);
                slot.raw
                    .cmd_copy_image(cmd, src, src_layout, dst, dst_layout, &[copy]);
                let release = vk::ImageMemoryBarrier::default()
                    .image(slot.image)
                    .subresource_range(range)
                    .old_layout(general)
                    .new_layout(general)
                    .src_queue_family_index(slot.family)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_EXTERNAL)
                    .src_access_mask(access);
                slot.raw.cmd_pipeline_barrier(
                    cmd,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &[release],
                );
                Ok::<_, io::Error>(())
            })?;
        }
        let keep = (slot.clone(), local.clone());
        let submitted = queue.submit([prepare.finish(), raw.finish()]);
        queue.on_submitted_work_done(move || drop(keep));
        PendingFrame {
            device: device.clone(),
            submitted,
        }
        .complete()
    }
}
