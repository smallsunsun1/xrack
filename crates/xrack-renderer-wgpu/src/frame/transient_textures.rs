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
        while (self.resident_count == MAX_TEXTURES && extra != 0
            || self.resident_bytes.saturating_add(extra) > self.limit())
            && let Some(evicted) = self.available.pop()
        {
            self.resident_count -= 1;
            self.resident_bytes -= evicted.bytes();
            self.evictions += 1;
        }
    }
    #[cfg(all(xrg_experiment, xrg_live))]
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
        self.retire();
        self.trim(0);
    }
    fn retire(&mut self) {
        while self
            .submitted
            .front()
            .is_some_and(|batch| batch.finished.load(Ordering::Acquire))
        {
            if let Some(mut batch) = self.submitted.pop_front() {
                self.uncached -= batch.uncached;
                self.available.append(&mut batch.textures);
            }
        }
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
            let entry = self.available.swap_remove(index);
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
