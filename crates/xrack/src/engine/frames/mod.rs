//! Shared viewport transport for trusted, independently built local players.
use crate::renderer::wgpu;
use std::{
    fs::File,
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use xrack_game::studio::{FrameSize, SLOTS, invalid};

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod metal;

#[cfg(any(target_os = "linux", windows))]
mod vulkan;

pub const SUPPORTED: bool = cfg!(all(target_os = "macos", target_arch = "aarch64"));
fn extent(raster: FrameSize) -> wgpu::Extent3d {
    let [width, height] = raster.dimensions();
    wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    }
}
pub struct Frames {
    file: File,
    staged: bool,
    external: bool,
    #[cfg(target_os = "linux")]
    peer: Option<File>,
    #[cfg(any(target_os = "linux", windows))]
    imported: std::sync::Mutex<Option<vulkan::Images>>,
    #[cfg(any(target_os = "linux", windows))]
    destinations: std::sync::Mutex<Option<(wgpu::Device, Vec<wgpu::Texture>)>>,
    #[cfg(windows)]
    path: Option<tempfile::TempPath>,
    slots: [Arc<AtomicBool>; SLOTS],
}
impl Frames {
    pub fn allocate() -> io::Result<Self> {
        let file = tempfile::tempfile()?;
        file.set_len((xrack_game::studio::FRAME_BYTES * SLOTS) as u64)?;
        Ok(Self::new(file))
    }
    pub fn new(file: File) -> Self {
        Self {
            file,
            staged: false,
            external: false,
            #[cfg(target_os = "linux")]
            peer: None,
            #[cfg(any(target_os = "linux", windows))]
            imported: Default::default(),
            #[cfg(any(target_os = "linux", windows))]
            destinations: Default::default(),
            #[cfg(windows)]
            path: None,
            slots: std::array::from_fn(|_| Arc::new(AtomicBool::new(false))),
        }
    }
    pub fn external(&self) -> bool {
        self.external
    }
    pub fn allocate_external() -> io::Result<Self> {
        #[cfg(target_os = "linux")]
        {
            use std::os::{fd::OwnedFd, unix::net::UnixDatagram};
            let (local, peer) = UnixDatagram::pair()?;
            local.set_read_timeout(Some(Duration::from_secs(3)))?;
            let mut frames = Self::new(File::from(OwnedFd::from(local)));
            frames.peer = Some(File::from(OwnedFd::from(peer)));
            frames.external = true;
            Ok(frames)
        }
        #[cfg(windows)]
        {
            let (file, path) = tempfile::Builder::new()
                .rand_bytes(32)
                .tempfile()?
                .into_parts();
            let mut frames = Self::new(file);
            frames.external = true;
            frames.path = Some(path);
            Ok(frames)
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        Err(invalid(
            "Vulkan sharing requires a Linux or Windows Vulkan device",
        ))
    }
    pub fn allocate_staged() -> io::Result<Self> {
        #[cfg(windows)]
        let (file, path) = tempfile::NamedTempFile::new()?.into_parts();
        #[cfg(not(windows))]
        let file = tempfile::tempfile()?;
        file.set_len(xrack_game::studio::staging::CAPACITY)?;
        let mut frames = Self::new(file);
        frames.staged = true;
        #[cfg(windows)]
        {
            frames.path = Some(path);
        }
        Ok(frames)
    }
    #[cfg(windows)]
    pub fn path(&self) -> Option<&std::path::Path> {
        self.path.as_deref()
    }
    pub fn staged(&self) -> bool {
        self.staged
    }
    pub fn upload(
        &self,
        device: &wgpu::Device,
        _queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        texture: &wgpu::Texture,
        lease: &Lease,
    ) -> io::Result<()> {
        if !(self.staged || self.external)
            || !self
                .slots
                .get(lease.index)
                .is_some_and(|s| Arc::ptr_eq(s, &lease.flag))
            || texture.size() != extent(lease.raster)
        {
            return Err(invalid("Invalid staged frame lease"));
        }
        #[cfg(any(target_os = "linux", windows))]
        if self.external {
            let targets = self
                .destinations
                .lock()
                .map_err(|_| invalid("External texture list unavailable"))?;
            if !targets.as_ref().is_some_and(|(owner, textures)| {
                owner == device && textures.get(lease.index) == Some(texture)
            }) {
                return Err(invalid("The current device does not own this frame slot"));
            }
            let mut imported = self
                .imported
                .lock()
                .map_err(|_| invalid("Lost external texture store"))?;
            if imported.is_none() {
                *imported = Some(vulkan::Images::open(&self.file, device, false)?);
            }
            return imported
                .as_ref()
                .ok_or_else(|| invalid("Missing Vulkan textures"))?
                .copy(device, _queue, texture, lease.index, false);
        }
        let bytes = xrack_game::studio::staging::read(&self.file, lease.index, lease.raster)?;
        let [w, h] = lease.raster.dimensions();
        let row = 4 * w;
        let stride = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let mut padded = Vec::new();
        let data = if stride == row {
            bytes.as_slice()
        } else {
            padded.resize(stride as usize * h as usize, 0u8);
            for (dst, src) in padded
                .chunks_mut(stride as usize)
                .zip(bytes.chunks_exact(row as usize))
            {
                dst[..row as usize].copy_from_slice(src);
            }
            &padded
        };
        use wgpu::util::DeviceExt;
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Studio frame upload"),
            contents: data,
            usage: wgpu::BufferUsages::COPY_SRC,
        });
        encoder.copy_buffer_to_texture(
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: None,
                },
            },
            texture.as_image_copy(),
            extent(lease.raster),
        );
        Ok(())
    }
    pub fn file(&self) -> io::Result<File> {
        #[cfg(target_os = "linux")]
        if let Some(peer) = self.peer.as_ref() {
            return peer.try_clone();
        }
        self.file.try_clone()
    }
    pub fn acquire(&self) -> Option<Arc<Lease>> {
        self.acquire_at(FrameSize::default())
    }
    pub fn acquire_at(&self, raster: FrameSize) -> Option<Arc<Lease>> {
        self.slots.iter().enumerate().find_map(|(index, flag)| {
            flag.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .ok()?;
            Some(Arc::new(Lease {
                index,
                raster,
                flag: flag.clone(),
            }))
        })
    }
    pub fn textures(
        &self,
        device: &wgpu::Device,
        writing: bool,
        raster: FrameSize,
    ) -> io::Result<Vec<wgpu::Texture>> {
        if (self.staged || self.external) && !writing {
            let textures = (0..SLOTS)
                .map(|_| Producer::target(device, raster))
                .collect::<Vec<_>>();
            #[cfg(any(target_os = "linux", windows))]
            if self.external {
                *self
                    .destinations
                    .lock()
                    .map_err(|_| invalid("External texture list unavailable"))? =
                    Some((device.clone(), textures.clone()));
            }
            return Ok(textures);
        }
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        {
            (0..SLOTS)
                .map(|n| metal::texture(&self.file, device, n, writing, raster))
                .collect()
        }
        #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
        {
            let _ = (device, writing, raster);
            Err(invalid("Shared Metal frames are unavailable"))
        }
    }
}

pub struct Lease {
    pub index: usize,
    pub raster: FrameSize,
    flag: Arc<AtomicBool>,
}
impl Drop for Lease {
    fn drop(&mut self) {
        self.flag.store(false, Ordering::Release)
    }
}

pub struct Producer {
    frames: Frames,
    raster: FrameSize,
    target: wgpu::Texture,
    textures: Vec<wgpu::Texture>,
    #[cfg(any(target_os = "linux", windows))]
    external: Option<vulkan::Images>,
}
impl Producer {
    pub fn new(file: File, device: &wgpu::Device) -> io::Result<Self> {
        Self::with_density(file, device, false)
    }
    pub fn with_density(file: File, device: &wgpu::Device, native: bool) -> io::Result<Self> {
        // Reserve fixed slot offsets before either peer imports a texture.
        // Never truncate an existing mapping while it may still be sampled.
        if native {
            if file.metadata()?.len() != (xrack_game::studio::FRAME_BYTES * SLOTS) as u64 {
                return Err(invalid("Invalid initial frame store size"));
            }
            file.set_len((xrack_game::studio::MAX_FRAME_BYTES * SLOTS) as u64)?;
        }
        let frames = Frames::new(file);
        let raster = FrameSize::default();
        let textures = frames.textures(device, true, raster)?;
        Ok(Self {
            frames,
            raster,
            textures,
            #[cfg(any(target_os = "linux", windows))]
            external: None,
            target: Self::target(device, raster),
        })
    }
    #[cfg(any(target_os = "linux", windows))]
    pub(crate) fn external(file: File, device: &wgpu::Device) -> io::Result<Self> {
        let raster = FrameSize::default();
        let external = vulkan::Images::open(&file, device, true)?;
        Ok(Self {
            frames: Frames::new(file),
            raster,
            target: Self::target(device, raster),
            textures: vec![],
            external: Some(external),
        })
    }
    fn target(device: &wgpu::Device, raster: FrameSize) -> wgpu::Texture {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Studio player output"),
            size: extent(raster),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
    }
    pub fn resize(&mut self, device: &wgpu::Device, raster: FrameSize) -> io::Result<()> {
        if self.raster != raster {
            #[cfg(any(target_os = "linux", windows))]
            if self.external.is_some() {
                self.target = Self::target(device, raster);
                self.raster = raster;
                return Ok(());
            }
            let textures = self.frames.textures(device, true, raster)?;
            self.target = Self::target(device, raster);
            self.textures = textures;
            self.raster = raster;
        }
        Ok(())
    }
    /// A slot cannot be handed back until the final copy completes. The
    /// caller may assemble a simulation report in parallel with GPU work.
    pub fn submit(
        &self,
        scene: &mut xrack_renderer_wgpu::preview::PreviewScene,
        renderer: &mut xrack_renderer_wgpu::Renderer,
        slot: usize,
    ) -> io::Result<PendingFrame> {
        let output = self
            .textures
            .get(slot)
            .ok_or_else(|| invalid("Invalid frame slot"))?;
        scene.advance(renderer);
        scene
            .draw_embedded(renderer, &self.target, self.raster.scale())
            .map_err(io::Error::other)?;
        self.copy(&renderer.device, &renderer.queue, output)
    }
    pub fn draw_view(
        &self,
        view: &mut xrack_renderer_wgpu::EmbeddedView,
        slot: usize,
    ) -> io::Result<()> {
        #[cfg(any(target_os = "linux", windows))]
        if let Some(images) = &self.external {
            view.draw(&self.target).map_err(io::Error::other)?;
            let (device, queue) = view.gpu();
            return images.copy(device, queue, &self.target, slot, true);
        }
        let output = self
            .textures
            .get(slot)
            .ok_or_else(|| invalid("Invalid frame slot"))?;
        view.draw(&self.target).map_err(io::Error::other)?;
        let (device, queue) = view.gpu();
        self.copy(device, queue, output)?.complete()
    }
    fn copy(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        output: &wgpu::Texture,
    ) -> io::Result<PendingFrame> {
        let mut commands = device.create_command_encoder(&Default::default());
        commands.copy_texture_to_texture(
            self.target.as_image_copy(),
            output.as_image_copy(),
            extent(self.raster),
        );
        let submitted = queue.submit([commands.finish()]);
        Ok(PendingFrame {
            device: device.clone(),
            submitted,
        })
    }

    pub fn draw(
        &self,
        scene: &mut xrack_renderer_wgpu::preview::PreviewScene,
        renderer: &mut xrack_renderer_wgpu::Renderer,
        slot: usize,
    ) -> io::Result<()> {
        self.submit(scene, renderer, slot)?.complete()
    }
}

/// A GPU submission for one shared output slot, not a CPU copy of its pixels.
#[must_use]
pub struct PendingFrame {
    device: wgpu::Device,
    submitted: wgpu::SubmissionIndex,
}
impl PendingFrame {
    pub fn complete(self) -> io::Result<()> {
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(self.submitted),
                timeout: Some(Duration::from_secs(8)),
            })
            .map_err(io::Error::other)?;
        Ok(())
    }
}

pub use xrack_game::studio::{Reader, Writer, child_io};
