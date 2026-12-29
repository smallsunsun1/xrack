use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

const BASE_BYTES: u64 = 24 << 20;
pub(crate) const MAX_BYTES: u64 = if cfg!(any(
    target_os = "android",
    target_os = "ios",
    target_family = "wasm"
)) {
    BASE_BYTES
} else {
    128 << 20
};
const MAX_TEXTURES: usize = 32;

/// Only ordered, renderer-private view attachments may be recycled within
/// one recording. Exported images, canvas sources and history require a fence.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scratch {
    Depth,
    InlineDepth,
    Multisample,
}

struct Entry {
    scratch: Option<Scratch>,
    texture: wgpu::Texture,
    size: [u32; 2],
    render_format: wgpu::TextureFormat,
    last_use: u64,
}

impl Entry {
    fn bytes(&self) -> u64 {
        render_bytes(self.size, self.render_format) * u64::from(self.texture.sample_count())
    }
}

/// Logical attachment bytes in the shared transient pool. In-flight bytes
/// include both reusable and uncached submissions until their fence retires.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TransientUsage {
    pub cache_limit: u64,
    pub cached_bytes: u64,
    pub idle_bytes: u64,
    pub in_flight_bytes: u64,
    pub uncached_bytes: u64,
    pub peak_bytes: u64,
    pub evictions: u64,
}

struct Submitted {
    uncached: u64,
    textures: Vec<Entry>,
    finished: Arc<AtomicBool>,
}

/// A single device's reusable color and depth attachments. A texture can be
/// sampled by the outer canvas after rendering a nested layer into it.
#[derive(Default)]
pub(crate) struct TransientTextures {
    pub(crate) feature_buffers: crate::feature_graph::Scratch,
    frame: u64,
    available: Vec<Entry>,
    active: Vec<Entry>,
    submitted: VecDeque<Submitted>,
    resident_bytes: u64,
    resident_count: usize,
    ceiling: Option<u64>,
    cache_limit: Option<u64>,
    active_uncached: u64,
    uncached: u64,
    peak: u64,
    evictions: u64,
    pub(crate) reuses: u64,
}

impl TransientTextures {
    fn limit(&self) -> u64 {
        self.cache_limit
            .unwrap_or(u64::MAX)
            .min(self.ceiling.unwrap_or(BASE_BYTES))
    }

    pub(crate) fn configure(&mut self, kind: wgpu::DeviceType) {
        self.ceiling = Some(match kind {
            wgpu::DeviceType::DiscreteGpu => MAX_BYTES,
            wgpu::DeviceType::IntegratedGpu => MAX_BYTES.min(64 << 20),
            _ => BASE_BYTES,
        });
    }
    pub(crate) fn usage(&self) -> TransientUsage {
        let idle = self.available.iter().map(Entry::bytes).sum::<u64>();
        TransientUsage {
            cache_limit: self.limit(),
            cached_bytes: self.resident_bytes,
            idle_bytes: idle,
            in_flight_bytes: self.resident_bytes - idle + self.uncached,
            uncached_bytes: self.uncached,
            peak_bytes: self.peak,
            evictions: self.evictions,
        }
    }
    pub(crate) fn set_limit(&mut self, limit: u64) {
        self.cache_limit = Some(limit.min(MAX_BYTES));
        self.retire();
        self.trim(0);
    }
    fn trim(&mut self, extra: u64) {
        // If the incoming target cannot possibly fit alongside active
        // leases, keep the idle working set and use a one-shot allocation.
        if extra != 0 && self.resident_bytes.saturating_add(extra) > self.limit() {
            let idle = self.available.iter().map(Entry::bytes).sum::<u64>();
            if (self.resident_bytes - idle).saturating_add(extra) > self.limit() {
                return;
            }
        }
        while (self.resident_count == MAX_TEXTURES && extra != 0
            || self.resident_bytes.saturating_add(extra) > self.limit())
            && let Some((index, _)) = self
                .available
                .iter()
                .enumerate()
                .max_by_key(|(_, entry)| self.frame.wrapping_sub(entry.last_use))
        {
            let evicted = self.available.swap_remove(index);
            self.resident_count -= 1;
            self.resident_bytes -= evicted.bytes();
            self.evictions += 1;
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn trim_idle(&mut self, limit: u64) -> u64 {
        self.retire();
        // One-frame pressure must not lower the configured persistent limit.
        let previous = self.cache_limit;
        self.cache_limit = Some(self.limit().min(limit.saturating_sub(self.uncached)));
        self.trim(0);
        self.cache_limit = previous;
        self.resident_bytes.saturating_add(self.uncached)
    }
    pub(crate) fn begin_frame(&mut self) {
        self.frame = self.frame.wrapping_add(1);
        self.retire();
        self.trim(0);
    }
    fn retire(&mut self) {
        // An independently submitted window job can finish ahead of an
        // earlier batch still waiting on a worker. Each owns its own fence.
        self.submitted.retain_mut(|batch| {
            if !batch.finished.load(Ordering::Acquire) {
                return true;
            }
            self.uncached -= batch.uncached;
            self.available.append(&mut batch.textures);
            false
        });
    }

    pub(crate) fn acquire(
        &mut self,
        device: &wgpu::Device,
        size: [u32; 2],
    ) -> (wgpu::Texture, bool) {
        self.acquire_render_view(device, size, wgpu::TextureFormat::Rgba8Unorm)
    }

    pub(crate) fn acquire_render_view(
        &mut self,
        device: &wgpu::Device,
        size: [u32; 2],
        render_format: wgpu::TextureFormat,
    ) -> (wgpu::Texture, bool) {
        if let Some(index) = self.available.iter().position(|entry| {
            entry.scratch.is_none() && entry.size == size && entry.render_format == render_format
        }) {
            let mut entry = self.available.swap_remove(index);
            entry.last_use = self.frame;
            let texture = entry.texture.clone();
            self.active.push(entry);
            self.reuses += 1;
            return (texture, true);
        }
        let bytes = render_bytes(size, render_format);
        // Drop idle resources before allocating their replacement.
        if bytes <= self.limit() {
            self.trim(bytes);
        }
        let attachment =
            create_render_texture(device, size, render_format, "XRack transient attachment");
        if self.resident_count < MAX_TEXTURES
            && self.resident_bytes.saturating_add(bytes) <= self.limit()
        {
            self.resident_count += 1;
            self.resident_bytes += bytes;
            self.active.push(Entry {
                scratch: None,
                texture: attachment.clone(),
                last_use: self.frame,
                size,
                render_format,
            });
        } else {
            self.active_uncached += bytes;
            self.uncached += bytes;
        }
        self.peak = self.peak.max(self.resident_bytes + self.uncached);
        (attachment, false)
    }

    // The previous view is fully encoded. Its private scratch has reached
    // last use. The next owner must clear it, and all view encoders submit in
    // order. Across frames keep the normal retirement fence.
    pub(crate) fn swap_scratch(
        &mut self,
        role: Scratch,
        previous: wgpu::Texture,
        size: [u32; 2],
        format: wgpu::TextureFormat,
        samples: u32,
        usage: wgpu::TextureUsages,
    ) -> Option<wgpu::TextureView> {
        let matches = |entry: &Entry| {
            entry.scratch == Some(role)
                && entry.size == size
                && entry.render_format == format
                && entry.texture.sample_count() == samples
                && entry.texture.usage() == usage
        };
        let next = [&mut self.active, &mut self.available]
            .into_iter()
            .find_map(|list| list.iter().position(matches).map(|i| list.swap_remove(i)));
        if let Some(entry) = &next {
            self.resident_bytes -= entry.bytes();
            self.resident_count -= 1;
            self.reuses += 1;
        }
        let old = Entry {
            scratch: Some(role),
            size: [previous.width(), previous.height()],
            render_format: previous.format(),
            texture: previous,
            last_use: self.frame,
        };
        let bytes = old.bytes();
        // Auxiliary sizes use only spare capacity. Never evict a canvas
        // working set just because the user resized the window.
        if self.resident_count < MAX_TEXTURES
            && self.resident_bytes.saturating_add(bytes) <= self.limit()
        {
            self.active.push(old);
            self.resident_count += 1;
            self.resident_bytes += bytes;
            self.peak = self.peak.max(self.resident_bytes + self.uncached);
        }
        next.map(|entry| entry.texture.create_view(&Default::default()))
    }

    pub(crate) fn finish_frame(&mut self, queue: &wgpu::Queue) {
        if let Some(done) = self.take_retirement() {
            queue.on_submitted_work_done(move || done.store(true, Ordering::Release));
        }
    }

    /// Transfer the retirement signal with the batch. A previously submitted
    /// frame must never recycle attachments still waiting for encoding.
    pub(crate) fn take_retirement(&mut self) -> Option<Arc<AtomicBool>> {
        if self.active.is_empty() && self.active_uncached == 0 {
            return None;
        }
        let finished = Arc::new(AtomicBool::new(false));
        let signal = finished.clone();
        self.submitted.push_back(Submitted {
            textures: std::mem::take(&mut self.active),
            uncached: std::mem::take(&mut self.active_uncached),
            finished,
        });
        Some(signal)
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn independent_fences_retain_the_hot_attachment_under_pressure()
-> Result<(), Box<dyn std::error::Error>> {
    let gpu = pollster::block_on(crate::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut pool = TransientTextures::default();
    pool.set_limit(2048);
    pool.begin_frame();
    let (slow, _) = pool.acquire(&gpu.device, [16, 16]);
    let slow_done = pool.take_retirement().unwrap();
    pool.begin_frame();
    let (hot, _) = pool.acquire(&gpu.device, [32, 8]);
    let fast_done = pool.take_retirement().unwrap();
    fast_done.store(true, Ordering::Release);
    pool.begin_frame();
    assert_eq!(pool.usage().in_flight_bytes, 1024);
    // A transient too large to fit with the slow frame must not flush hot.
    let (_, reused) = pool.acquire(&gpu.device, [16, 24]);
    assert!(!reused);
    assert_eq!(pool.usage().idle_bytes, 1024);
    assert_eq!(pool.acquire(&gpu.device, [32, 8]), (hot.clone(), true));
    let done = pool.take_retirement().unwrap();
    slow_done.store(true, Ordering::Release);
    done.store(true, Ordering::Release);
    pool.begin_frame();
    assert_eq!(pool.usage().uncached_bytes, 0);
    pool.trim_idle(1024);
    assert_eq!(pool.acquire(&gpu.device, [32, 8]), (hot, true));
    assert_ne!(pool.acquire(&gpu.device, [16, 16]).0, slow);
    Ok(())
}

pub(crate) fn create_render_texture(
    device: &wgpu::Device,
    size: [u32; 2],
    render_format: wgpu::TextureFormat,
    label: &str,
) -> wgpu::Texture {
    // The 2D canvas samples encoded bytes through the non-sRGB view.
    let format = render_format.remove_srgb_suffix();
    let render_formats = [render_format];
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | if format == wgpu::TextureFormat::Rgba8Unorm {
                wgpu::TextureUsages::COPY_SRC
            } else {
                wgpu::TextureUsages::empty()
            },
        view_formats: if render_format == format {
            &[]
        } else {
            &render_formats
        },
    })
}

pub(crate) fn bytes([width, height]: [u32; 2]) -> u64 {
    u64::from(width)
        .saturating_mul(u64::from(height))
        .saturating_mul(4)
}

pub(crate) fn render_bytes(size: [u32; 2], format: wgpu::TextureFormat) -> u64 {
    size.into_iter().map(u64::from).product::<u64>()
        * u64::from(format.block_copy_size(None).unwrap_or(4))
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn view_scratch_reuses_only_compatible_retired_sizes() -> Result<(), Box<dyn std::error::Error>> {
    let gpu = pollster::block_on(crate::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut pool = TransientTextures::default();
    pool.configure(wgpu::DeviceType::DiscreteGpu);
    let format = wgpu::TextureFormat::Depth32Float;
    let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
    let depth = |width| {
        gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width,
                height: 16,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
    };
    let a = depth(16);
    assert!(
        pool.swap_scratch(Scratch::Depth, a.clone(), [32, 16], format, 1, usage)
            .is_none()
    );
    assert!(
        pool.swap_scratch(Scratch::InlineDepth, depth(32), [16, 16], format, 1, usage)
            .is_none()
    );
    assert!(
        pool.swap_scratch(Scratch::Depth, depth(64), [16, 16], format, 4, usage)
            .is_none()
    );
    let restored = pool
        .swap_scratch(Scratch::Depth, depth(32), [16, 16], format, 1, usage)
        .unwrap();
    assert_eq!(restored.texture(), &a);
    let done = pool.take_retirement().unwrap();
    assert!(
        pool.swap_scratch(Scratch::Depth, depth(16), [32, 16], format, 1, usage)
            .is_none()
    );
    done.store(true, Ordering::Release);
    pool.begin_frame();
    assert!(
        pool.swap_scratch(Scratch::Depth, depth(16), [32, 16], format, 1, usage)
            .is_some()
    );
    Ok(())
}

#[test]
fn desktop_attachment_limits_allow_uhd_and_respect_smaller_budgets() {
    let mut pool = TransientTextures::default();
    pool.configure(wgpu::DeviceType::DiscreteGpu);
    assert_eq!(pool.limit(), MAX_BYTES);
    if MAX_BYTES > BASE_BYTES {
        assert!(pool.limit() >= render_bytes([3840, 2160], wgpu::TextureFormat::Rgba16Float));
    }
    pool.set_limit(8 << 20);
    assert_eq!(pool.limit(), 8 << 20);
    pool.configure(wgpu::DeviceType::Cpu);
    pool.set_limit(u64::MAX);
    assert_eq!(pool.limit(), BASE_BYTES);
}
