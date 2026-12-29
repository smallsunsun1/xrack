//! Optional Windows startup work. The title and detached view share a device
//! and interned GPU programs, never a component, surface or mutable renderer.
use std::{
    cell::RefCell,
    hash::{Hash, Hasher},
    io,
    os::windows::ffi::OsStringExt,
    path::PathBuf,
    rc::{Rc, Weak},
    sync::mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError},
    thread,
    time::Instant,
};
use xrack_renderer_wgpu::{
    EmbeddedView, RenderDevice, Renderer,
    compilation::{VulkanArchive, VulkanCheckpoint},
};
use xrack_runtime::Component;

thread_local! {
    static NEXT: RefCell<Weak<Registration>> = const { RefCell::new(Weak::new()) };
}

pub(crate) fn take_request() -> Option<Rc<Registration>> {
    NEXT.with(|slot| slot.take().upgrade())
}

type Draw = Box<dyn FnMut(u32) -> Result<(), String>>;
type Factory = Box<dyn FnOnce(RenderDevice) -> Result<Draw, String> + Send>;

struct Step {
    index: u32,
    last: bool,
    create: Option<Factory>,
    reply: SyncSender<Result<(), String>>,
}

enum Command {
    Draw(Step),
    Reset,
}

pub(crate) struct Registration {
    namespace: &'static str,
    worker: RefCell<Option<Worker>>,
}

/// Register before opening the first native window on this thread. Poll once
/// per title update. A dropped registration cannot attach to another window.
pub struct WindowWarmup {
    registered: Rc<Registration>,
    pending: Option<(u32, Receiver<Result<(), String>>)>,
}

impl WindowWarmup {
    /// The namespace is a stable application identifier, never a path.
    pub fn new(namespace: &'static str) -> Self {
        let registered = Rc::new(Registration {
            namespace,
            worker: RefCell::new(None),
        });
        NEXT.with(|slot| slot.replace(Rc::downgrade(&registered)));
        Self {
            registered,
            pending: None,
        }
    }

    /// Discard the current reply. An in-flight driver call may finish.
    /// A subsequent batch must start at index 1 with a fresh component.
    pub fn cancel(&mut self) {
        self.pending = None;
        if let Some(worker) = &*self.registered.worker.borrow() {
            let _ = worker.tx.try_send(Command::Reset);
        }
    }

    /// Start or poll one ordered, one-based sample. Only the first factory
    /// runs. Its component and update closure are created on the worker.
    /// Return true after submission, false while busy, or an error so the
    /// caller can switch back to on-demand preparation.
    pub fn poll<C, F>(
        &mut self,
        index: u32,
        last: bool,
        create: impl FnOnce() -> (C, F) + Send + 'static,
    ) -> Result<bool, String>
    where
        C: Component + 'static,
        F: FnMut(u32) -> Result<(), String> + 'static,
    {
        if index == 0 {
            return Err("warmup indices start at one".into());
        }
        if let Some((id, rx)) = &self.pending {
            if *id != index {
                return Err("warmup advanced before its receipt".into());
            }
            let result = match rx.try_recv() {
                Ok(result) => result.map(|_| true),
                Err(TryRecvError::Empty) => return Ok(false),
                Err(TryRecvError::Disconnected) => Err("warmup worker stopped".into()),
            };
            self.pending = None;
            return result;
        }
        let worker = self.registered.worker.borrow();
        let worker = worker.as_ref().ok_or("no native warmup device")?;
        let (reply, rx) = mpsc::sync_channel(1);
        let step = Step {
            index,
            last,
            create: (index == 1).then(|| {
                Box::new(move |gpu| {
                    let (component, mut select) = create();
                    let mut view = EmbeddedView::new(
                        component,
                        Renderer::with_device(gpu)?,
                        [320, 180],
                        0.25,
                    )?;
                    let target = view.gpu().0.create_texture(&wgpu::TextureDescriptor {
                        label: Some("XRack warmup"),
                        size: wgpu::Extent3d {
                            width: 320,
                            height: 180,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: wgpu::TextureFormat::Bgra8Unorm,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                            | wgpu::TextureUsages::COPY_SRC,
                        view_formats: &[wgpu::TextureFormat::Bgra8UnormSrgb],
                    });
                    Ok(Box::new(move |i| {
                        select(i)?;
                        view.draw(&target)
                    }) as Draw)
                }) as Factory
            }),
            reply,
        };
        match worker.tx.try_send(Command::Draw(step)) {
            Ok(()) => self.pending = Some((index, rx)),
            Err(TrySendError::Full(_)) => return Ok(false),
            Err(TrySendError::Disconnected(_)) => return Err("warmup worker stopped".into()),
        }
        Ok(false)
    }
}

struct Worker {
    tx: SyncSender<Command>,
    thread: thread::JoinHandle<()>,
}

impl Registration {
    pub(crate) fn bind(&self, gpu: RenderDevice) {
        let trace = std::env::var_os("XRACK_WARMUP_TRACE").is_some_and(|v| v == "1");
        let archive = archive(&gpu, self.namespace, trace);
        let (tx, rx) = mpsc::sync_channel(1);
        let start = thread::Builder::new()
            .name("xrack-warmup".into())
            .stack_size(16 << 20)
            .spawn(move || run(rx, gpu, archive, trace));
        match start {
            Ok(thread) => *self.worker.borrow_mut() = Some(Worker { tx, thread }),
            Err(error) => eprintln!("XRack warmup disabled: {error}"),
        }
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        // Drain only on host shutdown, never on a title skip or a settings change.
        if let Some(worker) = self.worker.get_mut().take() {
            drop(worker.tx);
            if worker.thread.join().is_err() {
                eprintln!("XRack warmup worker failed");
            }
        }
    }
}

fn run(rx: Receiver<Command>, gpu: RenderDevice, mut archive: Option<VulkanArchive>, trace: bool) {
    let mut draw: Option<Draw> = None;
    let mut expected = 1;
    while let Ok(command) = rx.recv() {
        let Command::Draw(step) = command else {
            draw = None;
            expected = 1;
            continue;
        };
        let start = Instant::now();
        let result = (|| {
            if let Some(create) = step.create {
                draw = None;
                expected = 1;
                draw = Some(create(gpu.clone())?);
            }
            if step.index != expected {
                return Err("out-of-order warmup".into());
            }
            draw.as_mut().ok_or("missing warmup component")?(step.index)?;
            expected += 1;
            Ok(())
        })();
        if trace {
            eprintln!(
                "XRack warmup stage={} elapsed_ms={} ok={}",
                step.index,
                start.elapsed().as_millis(),
                result.is_ok()
            );
        }
        let finished = step.last || result.is_err();
        let abandoned = step.reply.send(result).is_err();
        if abandoned || finished {
            draw = None;
            expected = 1;
            if step.last && !abandoned {
                persist(archive.as_mut(), trace);
            }
        }
    }
    drop(draw);
    persist(archive.as_mut(), trace);
}

fn persist(archive: Option<&mut VulkanArchive>, trace: bool) {
    if let Some(archive) = archive {
        let start = Instant::now();
        match archive.save() {
            Ok(state) if trace => {
                let (event, bytes) = match state {
                    VulkanCheckpoint::Stored(n) => ("saved", n),
                    VulkanCheckpoint::Unchanged(n) => ("unchanged", n),
                    VulkanCheckpoint::Rebuild(n) => ("rebuild", n),
                    VulkanCheckpoint::Retained(n) => ("retained", n),
                    VulkanCheckpoint::Unavailable => ("unavailable", 0),
                };
                eprintln!(
                    "XRack Vulkan cache {event}={bytes} elapsed_ms={}",
                    start.elapsed().as_millis()
                );
            }
            Err(e) => eprintln!("XRack Vulkan cache write skipped: {e}"),
            _ => {}
        }
    }
}

// Never use a command-line path, the portable JSON profile directory or a
// content directory for wgpu driver bytes. Ask Windows for this user's profile.
fn local_data() -> io::Result<PathBuf> {
    use windows_sys::Win32::UI::Shell::{FOLDERID_LocalAppData, SHGetKnownFolderPath};
    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoTaskMemFree(memory: *mut std::ffi::c_void);
    }
    let mut path = std::ptr::null_mut();
    // SAFETY: the Shell returns an owned, NUL-terminated UTF-16 path on
    // success. Copy before freeing the allocation, including on error.
    unsafe {
        let status =
            SHGetKnownFolderPath(&FOLDERID_LocalAppData, 0, std::ptr::null_mut(), &mut path);
        let result = if status < 0 || path.is_null() {
            Err(io::Error::other("LocalAppData unavailable"))
        } else {
            let mut len = 0;
            while *path.add(len) != 0 {
                len += 1;
            }
            Ok(PathBuf::from(std::ffi::OsString::from_wide(
                std::slice::from_raw_parts(path, len),
            )))
        };
        CoTaskMemFree(path.cast());
        result
    }
}

fn private_dir(
    mut path: PathBuf,
    namespace: &str,
    info: &wgpu::AdapterInfo,
) -> io::Result<PathBuf> {
    use std::os::windows::fs::MetadataExt;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (
        namespace,
        info.vendor,
        info.device,
        &info.driver,
        &info.driver_info,
    )
        .hash(&mut h);
    for part in ["XRack", "Vulkan-v2", &format!("{:016x}", h.finish())] {
        path.push(part);
        if let Err(e) = std::fs::create_dir(&path)
            && e.kind() != io::ErrorKind::AlreadyExists
        {
            return Err(e);
        }
        let meta = std::fs::symlink_metadata(&path)?;
        if !meta.is_dir() || meta.file_attributes() & 0x400 != 0 {
            return Err(io::Error::other("non-private cache path"));
        }
    }
    Ok(path)
}

fn archive(gpu: &RenderDevice, namespace: &str, trace: bool) -> Option<VulkanArchive> {
    if gpu.adapter_info().backend != wgpu::Backend::Vulkan
        || std::env::var_os("XRACK_VULKAN_CACHE").is_some_and(|v| v == "0")
    {
        return None;
    }
    let start = Instant::now();
    let root = match local_data().and_then(|root| private_dir(root, namespace, &gpu.adapter_info()))
    {
        Ok(path) => path,
        Err(e) => {
            eprintln!("XRack Vulkan cache unavailable: {e}");
            return None;
        }
    };
    // SAFETY: only XRack's atomic writer populates this versioned directory
    // beneath the user's private LocalAppData. No imported driver caches.
    match unsafe { gpu.attach_vulkan_archive(&root) } {
        Ok(value) => {
            if trace {
                eprintln!(
                    "XRack Vulkan cache loaded={} elapsed_ms={} root={}",
                    value.as_ref().map_or(0, VulkanArchive::loaded_bytes),
                    start.elapsed().as_millis(),
                    root.display()
                );
            }
            value
        }
        Err(e) => {
            eprintln!("XRack Vulkan cache ignored: {e}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_is_consumed_once_and_cannot_outlive_owner() {
        let owner = WindowWarmup::new("test");
        assert!(Rc::ptr_eq(&owner.registered, &take_request().unwrap()));
        assert!(take_request().is_none());
        drop(WindowWarmup::new("other"));
        assert!(take_request().is_none());
    }

    #[test]
    fn cancellation_rejects_a_late_reply() {
        let mut owner = WindowWarmup::new("test");
        let (tx, rx) = mpsc::sync_channel(1);
        owner.pending = Some((1, rx));
        owner.cancel();
        assert!(tx.send(Ok(())).is_err());
        assert!(owner.pending.is_none());
    }
}
