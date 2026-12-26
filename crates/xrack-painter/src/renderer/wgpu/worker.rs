//! One renderer per canvas on a shared, bounded render thread. Only immutable
//! painter data and owned GPU handles cross the synchronization boundary.
//! Pipeline caches, stencils, render passes and encoders stay on their owner.
use super::{Image, ImageStore, PendingCopy, WGPURenderOutput, WGPURenderer};
use crate::renderer::{Command, Vertex, programs::PipelineActivity, timing};
use std::{
    collections::HashMap,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    thread,
};

// A synchronous caller already needs a reply. Return both cleared arenas
// with it, avoiding locks and cross-thread frees on every capture.
pub(super) struct Reply {
    pub(super) buffer: Option<wgpu::CommandBuffer>,
    pub(super) slices: Vec<u32>,
    pub(super) vertices: Vec<Vertex>,
    pub(super) commands: Vec<Command>,
}
enum Job {
    Immediate(Box<CanvasPacket>),
    Window(Box<dyn FnOnce(&mut RenderBackend) + Send>),
}

#[derive(Debug)]
struct Queue {
    jobs: Option<mpsc::SyncSender<Job>>,
    handle: Option<thread::JoinHandle<()>>,
    next: std::cell::Cell<u64>,
    replies: mpsc::Receiver<(Reply, PipelineActivity)>,
}

impl Drop for Queue {
    fn drop(&mut self) {
        self.jobs.take();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[derive(Default, Debug)]
pub(super) struct Stats {
    vertices: std::sync::Mutex<Vec<Vertex>>,
    subtrees: std::sync::Mutex<super::SubtreeStats>,
    passes: AtomicU64,
    quads: AtomicU64,
    hits: AtomicU64,
    saved: AtomicU64,
    mapped: AtomicU64,
    copied: AtomicU64,
    compact: AtomicU64,
    color_quads: AtomicU64,
    scroll_page: AtomicU64,
    scroll_glyphs: AtomicU64,
}

#[derive(Debug)]
pub(super) struct Worker {
    queue: Rc<Queue>,
    pub(super) slot: u64,
    pub(super) stats: Arc<Stats>,
}

/// A complete render unit. It may contain any number of nested image,
/// stencil, filter and screen passes. IDs refer to this snapshot alone.
#[derive(Debug)]
pub struct CanvasPacket {
    pub(super) slot: u64,
    pub(super) stats: Arc<Stats>,
    pub(super) output: WGPURenderOutput,
    pub(super) images: Arc<ImageStore<Image>>,
    pub(super) commands: Vec<Command>,
    pub(super) vertices: Vec<Vertex>,
    pub(super) uploads: Vec<PendingCopy>,
    pub(super) expired: Vec<(crate::ImageId, Image)>,
    pub(super) slicing: Option<super::SubmissionSlicing>,
    pub(super) timing: timing::Snapshot,
}

/// Work performed by this encoder thread since the preceding presentation.
#[derive(Debug, Default, Clone, Copy)]
pub struct CanvasWork {
    /// Number of painter snapshots processed, including auxiliary targets.
    pub packets: u64,
    /// Actual wgpu passes opened on those canvases.
    pub passes: u64,
    /// Compact atlas quads expanded into GPU vertices.
    pub quads: u64,
    /// Image copies staged during encoding.
    pub uploads: u64,
}

/// Worker-local graphics state. Resource IDs from two canvases must never
/// address one another's texture bindings or persistent stencil attachments.
#[derive(Debug)]
pub struct RenderBackend {
    device: wgpu::Device,
    queue: wgpu::Queue,
    canvases: HashMap<u64, WGPURenderer>,
    work: CanvasWork,
}

impl RenderBackend {
    pub(super) fn new(device: wgpu::Device, queue: wgpu::Queue) -> Self {
        Self {
            device,
            queue,
            canvases: HashMap::new(),
            work: Default::default(),
        }
    }
    fn attach(&mut self, slot: u64, resources: super::CanvasResources) {
        self.canvases.insert(
            slot,
            WGPURenderer::from_resources(self.device.clone(), self.queue.clone(), resources),
        );
    }
    fn render(&mut self, mut frame: CanvasPacket) -> Reply {
        use crate::renderer::Renderer;
        let _scope = frame.timing.enter();
        let backend = self
            .canvases
            .entry(frame.slot)
            .or_insert_with(|| WGPURenderer::new(self.device.clone(), self.queue.clone()));
        for (id, image) in frame.expired {
            backend.delete_image(image, id);
        }
        backend.slicing = frame.slicing;
        self.work.packets += 1;
        self.work.uploads += frame.uploads.len() as u64;
        backend.pending_copies = frame.uploads;
        let expanded = crate::QuadBatch::expand(&mut frame.commands, &mut frame.vertices);
        self.work.quads += expanded as u64;
        frame
            .stats
            .quads
            .fetch_add(expanded as u64, Ordering::Relaxed);
        let result = backend.encode_canvas(
            frame.output,
            &frame.images,
            &frame.vertices,
            &mut frame.commands,
        );
        if backend.subtrees.stats.streamed_draws != 0
            || backend.subtrees.stats.mesh_draws != 0
            || backend.subtrees.stats.replayed_roots != 0
            || backend.subtrees.stats.replayed_runs != 0
        {
            *frame
                .stats
                .subtrees
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = backend.subtrees.stats;
        }
        frame.vertices.clear();
        if frame.vertices.capacity() > 512 * 1024 {
            frame.vertices = Vec::new();
        }
        let slices = std::mem::take(&mut backend.last_frame_slices);
        let passes = slices.iter().map(|&v| u64::from(v)).sum::<u64>();
        self.work.passes += passes;
        frame.stats.passes.fetch_add(passes, Ordering::Relaxed);
        let (hits, saved) = backend.retained_vertices.stats();
        frame.stats.hits.store(hits, Ordering::Relaxed);
        frame.stats.saved.store(saved, Ordering::Relaxed);
        frame
            .stats
            .mapped
            .store(backend.uploads.mapped_vertex_bytes, Ordering::Relaxed);
        frame
            .stats
            .copied
            .store(backend.uploads.copied_vertex_bytes, Ordering::Relaxed);
        frame
            .stats
            .compact
            .store(backend.uploads.compact_glyphs, Ordering::Relaxed);
        frame
            .stats
            .color_quads
            .store(backend.uploads.compact_color_quads, Ordering::Relaxed);
        frame
            .stats
            .scroll_page
            .store(backend.uploads.scroll_page_bytes, Ordering::Relaxed);
        frame
            .stats
            .scroll_glyphs
            .store(backend.uploads.scroll_glyphs, Ordering::Relaxed);
        Reply {
            buffer: result,
            slices,
            vertices: frame.vertices,
            commands: frame.commands,
        }
    }

    /// End the current window sample. Counts include all producer canvases.
    pub fn take_work(&mut self) -> CanvasWork {
        std::mem::take(&mut self.work)
    }

    /// Encode a captured canvas and all its intermediate passes in one job.
    pub fn encode(&mut self, packet: CanvasPacket) -> Option<wgpu::CommandBuffer> {
        let stats = packet.stats.clone();
        let reply = self.render(packet);
        *stats.vertices.lock().unwrap_or_else(|p| p.into_inner()) = reply.vertices;
        reply.buffer
    }
}

impl Worker {
    pub fn new(
        device: wgpu::Device,
        queue: wgpu::Queue,
        resources: super::CanvasResources,
    ) -> std::io::Result<Self> {
        let (jobs, rx) = mpsc::sync_channel::<Job>(2);
        let (reply, replies) = mpsc::sync_channel(1);
        let handle = thread::Builder::new()
            .name("xrack-render".into())
            .spawn(move || {
                let mut backend = RenderBackend::new(device, queue);
                // The GUI can initialize layout and accessibility in parallel.
                backend.attach(0, resources);
                while let Ok(job) = rx.recv() {
                    match job {
                        Job::Window(run) => run(&mut backend),
                        Job::Immediate(packet) => {
                            let before = PipelineActivity::current();
                            let encoded = backend.render(*packet);
                            let activity = PipelineActivity::current().since(before);
                            if reply.send((encoded, activity)).is_err() {
                                break;
                            }
                        }
                    }
                }
            })?;
        Ok(Self {
            queue: Rc::new(Queue {
                jobs: Some(jobs),
                replies,
                handle: Some(handle),
                next: std::cell::Cell::new(1),
            }),
            slot: 0,
            stats: Arc::default(),
        })
    }
    pub fn fork(&self, resources: super::CanvasResources) -> Self {
        let slot = self.queue.next.get();
        self.queue.next.set(slot + 1);
        self.enqueue(move |backend| backend.attach(slot, resources));
        Self {
            queue: self.queue.clone(),
            slot,
            stats: Arc::default(),
        }
    }
    pub fn shares_queue(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.queue, &other.queue)
    }
    fn send(&self, job: Job) {
        if !self
            .queue
            .jobs
            .as_ref()
            .is_some_and(|tx| tx.send(job).is_ok())
        {
            panic!("XRack render thread disconnected");
        }
    }
    pub fn enqueue(&self, run: impl FnOnce(&mut RenderBackend) + Send + 'static) {
        self.send(Job::Window(Box::new(run)));
    }
    pub fn prepare_overlay(
        &self,
        format: wgpu::TextureFormat,
    ) -> Box<dyn FnOnce() + Send + 'static> {
        let (send, recv) = mpsc::sync_channel(1);
        let slot = self.slot;
        self.enqueue(move |backend| {
            let job = backend
                .canvases
                .get_mut(&slot)
                .and_then(|canvas| canvas.prepare_overlay_pipelines(format));
            let _ = send.send(job);
        });
        Box::new(move || {
            if let Ok(Some(job)) = recv.recv() {
                job();
            }
        })
    }

    pub fn render(&self, packet: CanvasPacket) -> Reply {
        // Synchronous captures run serially on the GUI owner. Reuse the
        // reply channel and wait only when a caller needs a command buffer.
        self.send(Job::Immediate(Box::new(packet)));
        match self.queue.replies.recv() {
            Ok((reply, activity)) => {
                activity.account_flush();
                reply
            }
            Err(_) => panic!("XRack frame encoding failed"),
        }
    }
    pub fn exchange_vertices(&self, live: &mut Vec<Vertex>) -> Vec<Vertex> {
        let mut idle = self
            .stats
            .vertices
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        std::mem::replace(live, std::mem::take(&mut *idle))
    }
    pub fn stats(&self) -> (u64, u64) {
        (
            self.stats.hits.load(Ordering::Relaxed),
            self.stats.saved.load(Ordering::Relaxed),
        )
    }
    pub fn subtrees(&self) -> super::SubtreeStats {
        *self
            .stats
            .subtrees
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }
    pub fn uploads(&self) -> super::StreamUploads {
        super::StreamUploads {
            mapped_vertex_bytes: self.stats.mapped.load(Ordering::Relaxed),
            copied_vertex_bytes: self.stats.copied.load(Ordering::Relaxed),
            compact_glyphs: self.stats.compact.load(Ordering::Relaxed),
            compact_color_quads: self.stats.color_quads.load(Ordering::Relaxed),
            scroll_page_bytes: self.stats.scroll_page.load(Ordering::Relaxed),
            scroll_glyphs: self.stats.scroll_glyphs.load(Ordering::Relaxed),
        }
    }
    pub fn quads(&self) -> u64 {
        self.stats.quads.load(Ordering::Relaxed)
    }
    pub fn passes(&self) -> u64 {
        self.stats.passes.load(Ordering::Relaxed)
    }
    pub fn trim(&self) {
        let slot = self.slot;
        self.stats.hits.store(0, Ordering::Relaxed);
        self.stats.saved.store(0, Ordering::Relaxed);
        *self
            .stats
            .subtrees
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Default::default();
        self.enqueue(move |backend| {
            if let Some(canvas) = backend.canvases.get_mut(&slot) {
                canvas.trim_text_vertices();
            }
        });
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        if Rc::strong_count(&self.queue) > 1
            && let Some(tx) = &self.queue.jobs
        {
            let slot = self.slot;
            let _ = tx.send(Job::Window(Box::new(move |backend| {
                backend.canvases.remove(&slot);
            })));
        }
    }
}
