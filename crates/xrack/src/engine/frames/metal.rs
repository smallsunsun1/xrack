//! Apple silicon only. Each frame slot gets a page-aligned mapping of a
//! private inherited file. Both devices make linear Metal textures over the
//! same pages. No system-wide surface IDs, paths or borrowed Rust slices.
use crate::renderer::wgpu;
use block2::RcBlock;
use objc2::{
    class, msg_send,
    rc::Retained,
    runtime::{AnyObject, Bool},
};
use std::{ffi::c_void, fs::File, io, os::fd::AsRawFd, ptr, sync::Arc};
use wgpu::hal::{api::Metal, metal};
use xrack_game::studio::{FRAME_BYTES, FrameSize, MAX_FRAME_BYTES, SLOTS, invalid};

unsafe extern "C" {
    fn mmap(
        addr: *mut c_void,
        len: usize,
        prot: i32,
        flags: i32,
        fd: i32,
        offset: i64,
    ) -> *mut c_void;
    fn munmap(addr: *mut c_void, len: usize) -> i32;
    fn getpagesize() -> i32;
}

struct Mapping(usize, usize);
impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: the last reference is released by the Metal deallocator
        // (or the failed construction path), after GPU use has ended.
        unsafe {
            munmap(self.0 as *mut c_void, self.1);
        }
    }
}

pub(super) fn texture(
    file: &File,
    device: &wgpu::Device,
    slot: usize,
    writing: bool,
    raster: FrameSize,
) -> io::Result<wgpu::Texture> {
    let metadata = file.metadata()?;
    // SAFETY: getpagesize has no preconditions.
    let page = unsafe { getpagesize() } as usize;
    let capacity = if metadata.len() == (MAX_FRAME_BYTES * SLOTS) as u64 {
        MAX_FRAME_BYTES
    } else {
        FRAME_BYTES
    };
    let [width, height] = raster.dimensions();
    let stride = (width as usize * 4).next_multiple_of(256);
    let used = stride * height as usize;
    if slot >= SLOTS
        || !metadata.is_file()
        || metadata.len() != (capacity * SLOTS) as u64
        || used > capacity
        || page == 0
        || !capacity.is_multiple_of(page)
    {
        return Err(invalid("Invalid shared frame store"));
    }
    let length = used.next_multiple_of(page);
    // SAFETY: the fixed slot capacity is page aligned and covers length.
    // Darwin PROT_READ | PROT_WRITE = 3, MAP_SHARED = 1. Rust never reads
    // or writes the mapping. Slot leases fence GPU writers and readers.
    let address = unsafe {
        mmap(
            ptr::null_mut(),
            length,
            3,
            1,
            file.as_raw_fd(),
            (slot * capacity) as i64,
        )
    };
    if address.addr() == usize::MAX || address.is_null() {
        return Err(io::Error::last_os_error());
    }
    let mapping = Arc::new(Mapping(address.addr(), length));
    let release = RcBlock::new(move |_: *mut c_void, _: usize| {
        let _ = &mapping;
    });
    let extent = super::extent(raster);
    let format = wgpu::TextureFormat::Rgba8Unorm;
    // SAFETY: borrow the selected wgpu Metal device only for construction.
    // Use RGBA8Unorm (70), shared storage and a single 2D mip and layer.
    // The linear texture retains its backing buffer and deallocator block.
    let raw = unsafe {
        let hal = device
            .as_hal::<Metal>()
            .ok_or_else(|| invalid("Expected a Metal device"))?;
        let gpu = hal.raw_device();
        let alignment: usize = msg_send![gpu,minimumLinearTextureAlignmentForPixelFormat:70usize];
        if alignment == 0 || !stride.is_multiple_of(alignment) {
            return Err(invalid("Unsupported Metal row alignment"));
        }
        let buffer: Option<Retained<AnyObject>> = msg_send![gpu,newBufferWithBytesNoCopy:address, length:length, options:0usize, deallocator:&*release];
        let buffer = buffer.ok_or_else(|| invalid("Metal rejected shared pages"))?;
        let descriptor: Retained<AnyObject> = msg_send![class!(MTLTextureDescriptor),texture2DDescriptorWithPixelFormat:70usize, width:width as usize, height:height as usize, mipmapped:Bool::NO];
        let _: () = msg_send![&*descriptor,setStorageMode:0usize];
        let _: () = msg_send![&*descriptor,setUsage:1usize];
        let texture: Option<Retained<_>> = msg_send![&*buffer,newTextureWithDescriptor:&*descriptor, offset:0usize, bytesPerRow:stride];
        let texture = texture.ok_or_else(|| invalid("Metal linear textures are unavailable"))?;
        let ty = msg_send![&*texture, textureType];
        metal::Device::texture_from_raw(texture, format, ty, 1, 1, extent.into(), None)
    };
    let usage = if writing {
        wgpu::TextureUsages::COPY_DST
    } else {
        wgpu::TextureUsages::TEXTURE_BINDING
    };
    let state = if writing {
        wgpu::TextureUses::COPY_DST
    } else {
        wgpu::TextureUses::RESOURCE
    };
    // SAFETY: this texture was created on this device with the exact format,
    // extent and usages below. The OS zeroes the newly allocated file.
    Ok(unsafe {
        device.create_texture_from_hal::<Metal>(
            raw,
            &wgpu::TextureDescriptor {
                label: Some("Studio shared frame"),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            },
            state,
        )
    })
}
