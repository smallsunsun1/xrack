//! Shared viewport transport for trusted, independently built local players.
use crate::ipc::{FrameSize, SLOTS, invalid};
use std::{
    fs::File,
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod metal;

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
    slots: [Arc<AtomicBool>; SLOTS],
}
impl Frames {
    pub fn allocate() -> io::Result<Self> {
        let file = tempfile::tempfile()?;
        file.set_len((crate::ipc::FRAME_BYTES * SLOTS) as u64)?;
        Ok(Self::new(file))
    }
    pub fn new(file: File) -> Self {
        Self {
            file,
            slots: std::array::from_fn(|_| Arc::new(AtomicBool::new(false))),
        }
    }
    pub fn file(&self) -> io::Result<File> {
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
}
impl Producer {
    pub fn new(file: File, device: &wgpu::Device) -> io::Result<Self> {
        Self::with_density(file, device, false)
    }
    pub fn with_density(file: File, device: &wgpu::Device, native: bool) -> io::Result<Self> {
        // Reserve fixed slot offsets before either peer imports a texture.
        // Never truncate an existing mapping while it may still be sampled.
        if native {
            if file.metadata()?.len() != (crate::ipc::FRAME_BYTES * SLOTS) as u64 {
                return Err(invalid("Invalid initial frame store size"));
            }
            file.set_len((crate::ipc::MAX_FRAME_BYTES * SLOTS) as u64)?;
        }
        let frames = Frames::new(file);
        let raster = FrameSize::default();
        let textures = frames.textures(device, true, raster)?;
        Ok(Self {
            frames,
            raster,
            textures,
            target: Self::target(device, raster),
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
        let mut commands = renderer.device.create_command_encoder(&Default::default());
        commands.copy_texture_to_texture(
            self.target.as_image_copy(),
            output.as_image_copy(),
            extent(self.raster),
        );
        let submitted = renderer.queue.submit([commands.finish()]);
        Ok(PendingFrame {
            device: renderer.device.clone(),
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

pub type Reader = Box<dyn io::Read + Send>;
pub type Writer = Box<dyn io::Write + Send>;

/// The normal transport is stdin/stdout. On Apple silicon the standard input
/// descriptor can carry a private frame store and stdout a duplex socket.
pub fn child_io() -> io::Result<(Reader, Writer, Option<File>)> {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    if std::env::var_os("XRACK_FRAME_FD").as_deref() == Some(std::ffi::OsStr::new("stdin-v1")) {
        use std::os::{fd::AsFd, unix::net::UnixStream};
        let socket = UnixStream::from(std::io::stdout().as_fd().try_clone_to_owned()?);
        let file = File::from(std::io::stdin().as_fd().try_clone_to_owned()?);
        return Ok((Box::new(socket.try_clone()?), Box::new(socket), Some(file)));
    }
    Ok((Box::new(io::stdin()), Box::new(io::stdout()), None))
}

pub fn spawn(
    exe: &std::path::Path,
    store: Option<&Frames>,
) -> io::Result<(std::process::Child, Reader, Writer)> {
    use std::process::{Command, Stdio};
    let mut cmd = Command::new(exe);
    cmd.arg("--studio-ipc")
        .env_remove("XRACK_FRAME_FD")
        .stderr(Stdio::inherit());
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    if let Some(store) = store {
        use std::os::{fd::OwnedFd, unix::net::UnixStream};
        let (parent, child) = UnixStream::pair()?;
        let reader = parent.try_clone()?;
        let process = cmd
            .env("XRACK_FRAME_FD", "stdin-v1")
            .stdin(store.file()?)
            .stdout(Stdio::from(OwnedFd::from(child)))
            .spawn()?;
        return Ok((process, Box::new(reader), Box::new(parent)));
    }
    let _ = store;
    let mut process = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
    let input = process
        .stdout
        .take()
        .ok_or_else(|| invalid("Missing player output"))?;
    let output = process
        .stdin
        .take()
        .ok_or_else(|| invalid("Missing player input"))?;
    Ok((process, Box::new(input), Box::new(output)))
}
