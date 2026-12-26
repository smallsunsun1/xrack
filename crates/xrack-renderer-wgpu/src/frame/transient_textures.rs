use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

const MAX_BYTES: u64 = 24 * 1024 * 1024;
const MAX_TEXTURES: usize = 32;

struct Entry {
    texture: wgpu::Texture,
    size: [u32; 2],
    render_format: wgpu::TextureFormat,
    last_use: u64,
}

impl Entry {
    fn bytes(&self) -> u64 {
        render_bytes(self.size, self.render_format)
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
    frame: u64,
    available: Vec<Entry>,
    active: Vec<Entry>,
    submitted: VecDeque<Submitted>,
    resident_bytes: u64,
    resident_count: usize,
    cache_limit: Option<u64>,
    active_uncached: u64,
    uncached: u64,
    peak: u64,
    evictions: u64,
    pub(crate) reuses: u64,
}

impl TransientTextures {
    fn limit(&self) -> u64 {
        self.cache_limit.unwrap_or(MAX_BYTES)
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
        if let Some(index) = self
            .available
            .iter()
            .position(|entry| entry.size == size && entry.render_format == render_format)
        {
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
