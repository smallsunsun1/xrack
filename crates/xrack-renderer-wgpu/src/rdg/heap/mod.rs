//! Queue-retired transient heaps for managed and single-use image graphs.
//! A fresh wrapper starts with undefined contents. Private placed handles
//! never escape a submission. Retained, imported and dedicated images keep
//! their ordinary ownership and cannot share a heap here.
use super::*;
mod buffers;
#[cfg(all(target_arch = "x86_64", target_os = "windows"))]
mod dx12;
pub(super) mod formats;
mod images;
pub use buffers::PlacedBuffer;
pub(super) use buffers::allocate as allocate_buffers;
#[cfg(not(target_family = "wasm"))]
pub(super) mod scene;
mod stream;
pub(super) use stream::{Commands, Encoder, Ownership, prime};
mod layout;
mod pool;
pub(super) use pool::Pool;
pub use pool::Stats as HeapCacheStats;
mod offsets;
pub use images::ImageCommand;
#[cfg(all(test, not(target_family = "wasm")))]
mod tests;
#[cfg(all(
    target_arch = "x86_64",
    any(target_os = "windows", target_os = "linux")
))]
mod vulkan;
use layout::Image;
#[cfg(all(
    target_arch = "x86_64",
    any(target_os = "windows", target_os = "linux")
))]
use layout::{Placement, Requirement};
#[cfg(all(
    target_arch = "x86_64",
    any(target_os = "windows", target_os = "linux")
))]
pub(super) use vulkan::shared_texture;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacedSlot {
    pub slot: usize,
    pub heap: usize,
    pub offset: u64,
    pub alignment: u64,
    pub first: usize,
    pub last: usize,
    pub format: wgpu::TextureFormat,
    pub samples: u32,
    pub mips: u32,
    pub layers: u32,
    /// Additional clears required before the first declared access.
    pub initialize: Vec<Range<u64>>,
    pub bytes: u64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeapSwitch {
    pub previous: usize,
    pub next: usize,
    pub last_use: usize,
    /// The release can follow other draws in the same physical pass.
    pub release: usize,
    pub acquire: usize,
    pub last_access: Access,
    first_successor: bool,
}
impl HeapSwitch {
    pub fn split(&self) -> bool {
        self.first_successor && self.release + 1 < self.acquire
    }
}

#[derive(Default, Clone, Debug)]
pub struct HeapReport {
    /// Device allocation requirements before and after physical aliasing,
    /// restricted to the slots that actually participate in aliasing.
    pub unaliased_bytes: u64,
    pub heap_bytes: u64,
    /// Bytes taken from fully retired native blocks for this recording.
    pub recycled_bytes: u64,
    /// Heap sizes plus payload bytes for ordinary wgpu slots.
    pub total_bytes: u64,
    pub slots: Vec<PlacedSlot>,
    pub switches: Vec<HeapSwitch>,
    pub buffers: Vec<PlacedBuffer>,
    pub buffer_payload_bytes: u64,
    pub buffer_heap_bytes: u64,
}

enum Markers {
    Plain,
    #[cfg(all(
        target_arch = "x86_64",
        any(target_os = "windows", target_os = "linux")
    ))]
    Vulkan(vulkan::Markers),
    #[cfg(all(target_arch = "x86_64", target_os = "windows"))]
    Dx12(dx12::Markers),
}
struct PlacementResult {
    report: HeapReport,
    textures: BTreeMap<usize, wgpu::Texture>,
    markers: Markers,
}
impl PlacementResult {
    fn ordinary(plan: &Plan, budget: Option<u64>) -> Result<Self, String> {
        if budget.is_some_and(|v| plan.allocated_bytes > v) {
            return Err(format!(
                "transient payload requires {} bytes",
                plan.allocated_bytes
            ));
        }
        Ok(Self {
            textures: BTreeMap::new(),
            report: HeapReport {
                total_bytes: plan.allocated_bytes,
                ..Default::default()
            },
            markers: Markers::Plain,
        })
    }
}

/// One externally owned binding of a typed image graph. Frame bindings
/// retain the renderer's read lease until the GPU finishes the submission.
#[derive(Clone, Copy)]
pub enum ImageInput<'a> {
    Buffer(Resource, &'a wgpu::Buffer),
    Texture(Resource, &'a wgpu::Texture),
    Frame(Resource, &'a crate::OffscreenFrame),
}

impl crate::Renderer {
    /// Submit a linked image graph. Import validation, allocation, draw
    /// grouping and command recording all precede the first queue submit.
    /// Commands are indexed by the original declaration, including dead tasks.
    pub fn submit_image_graph(
        &self,
        graph: &FrameGraph,
        inputs: &[ImageInput<'_>],
        commands: &[ImageCommand<'_>],
        budget: Option<u64>,
    ) -> Result<(wgpu::SubmissionIndex, HeapReport), String> {
        if commands.len() != graph.tasks.len() {
            return Err("incomplete image command packet".into());
        }
        let optimize = crate::RenderOptimizer::configured() != crate::RenderOptimizer::Native;
        let mut heap =
            HeapArena::allocate(&self.device, graph, budget, optimize, &self.compute.heaps)?;
        let mut bound = BTreeSet::new();
        let mut leases = Vec::new();
        for &input in inputs {
            let id = match input {
                ImageInput::Buffer(id, _)
                | ImageInput::Texture(id, _)
                | ImageInput::Frame(id, _) => id,
            };
            if !bound.insert(id) {
                return Err("duplicate image graph input".into());
            }
            match input {
                ImageInput::Buffer(_, b) => heap.import_buffer(id, b)?,
                ImageInput::Texture(_, t) => heap.import_texture(id, t)?,
                ImageInput::Frame(_, frame) => {
                    heap.plan().check_frame_input(id)?;
                    heap.import_texture(id, frame.texture())?;
                    leases.extend(frame._reader.iter().cloned());
                }
            }
        }
        for r in heap.plan().resources.iter().flatten() {
            if r.imported && r.kind != Kind::Token && !bound.contains(&r.id) {
                return Err(format!("missing image graph import {}", r.name));
            }
        }
        let report = heap.report().clone();
        let submission = heap.submit_images(&self.queue, commands)?;
        if !leases.is_empty() {
            self.queue.on_submitted_work_done(move || drop(leases));
        }
        Ok((submission, report))
    }
}

/// A single-queue submission consumes the arena because no prior layout
/// survives a change of physical owner.
pub struct HeapArena {
    arena: Arena,
    report: HeapReport,
    markers: Markers,
    device: wgpu::Device,
    cuts: BTreeSet<usize>,
}

impl HeapArena {
    pub fn new(
        device: &wgpu::Device,
        graph: &FrameGraph,
        budget: Option<u64>,
    ) -> Result<Self, String> {
        Self::allocate(device, graph, budget, true, &Pool::new(device))
    }
    fn allocate(
        device: &wgpu::Device,
        graph: &FrameGraph,
        budget: Option<u64>,
        optimize: bool,
        pool: &Pool,
    ) -> Result<Self, String> {
        let plan = if optimize {
            graph.compile_packed(false, None)?
        } else {
            graph.compile(false)?
        };
        let result = place(device, graph, &plan, budget, optimize, pool)?;
        let arena = Arena::allocate_images(device, graph, plan, &[], result.textures, &[])?;
        Ok(Self {
            arena,
            report: result.report,
            device: device.clone(),
            markers: result.markers,
            cuts: if optimize {
                BTreeSet::new()
            } else {
                (0..graph.tasks.len()).collect()
            },
        })
    }
    pub fn plan(&self) -> &Plan {
        self.arena.plan()
    }
    pub fn report(&self) -> &HeapReport {
        &self.report
    }
    pub fn import_buffer(&mut self, id: Resource, b: &wgpu::Buffer) -> Result<(), String> {
        self.arena.import_buffer(id, b)
    }
    pub fn import_texture(&mut self, id: Resource, t: &wgpu::Texture) -> Result<(), String> {
        self.arena.import_texture(id, t)
    }

    /// Preserve a raster boundary before this live declaration, for example
    /// when a GPU timestamp needs to measure it separately.
    pub fn cut_before(&mut self, pass: usize) -> Result<(), String> {
        if !self.plan().passes.iter().any(|p| p.index == pass) {
            return Err("expected a live heap pass".into());
        }
        self.cuts.insert(pass);
        Ok(())
    }

    fn epochs(&self) -> BTreeSet<usize> {
        let mut cuts = BTreeSet::from([0, self.plan().passes.len()]);
        for s in &self.report.switches {
            cuts.insert(s.acquire);
            if s.split() {
                cuts.insert(s.release + 1);
            }
        }
        cuts
    }

    /// Encode the complete graph before any work is submitted. A callback
    /// error therefore leaves the queue untouched. Return the final submission.
    ///
    /// # Safety
    /// Use the device queue. Only access resources declared for the current
    /// task, exactly as declared. On activation, honor every declared
    /// attachment clear. The encoder initializes other planes before use.
    /// Do not retain any handle, view, binding, encoder or closure that can
    /// access a transient after this callback. Do not submit or write from it.
    pub unsafe fn submit(
        self,
        queue: &wgpu::Queue,
        mut record: impl FnMut(
            &Scheduled,
            Bindings<'_>,
            &mut wgpu::CommandEncoder,
        ) -> Result<(), String>,
    ) -> Result<wgpu::SubmissionIndex, String> {
        let plan = self.arena.plan();
        if plan.passes.is_empty() {
            return Err("no live commands".into());
        }
        let boundary = inspect::frame::begin_submission();
        let timeline = Ownership::new(&self.device, plan, &self.report, self.markers)?;
        let mut stream = Encoder::new(&self.device, timeline.as_ref());
        stream.record(&self.arena, 0..plan.passes.len(), &mut record)?;
        let last = stream.finish().submit(queue)?;
        self.report.emit(&self.device, plan);
        observe("native heap", plan);
        if let Some(boundary) = boundary {
            boundary.finish(&self.arena, plan);
        }
        Ok(last)
    }
}

impl HeapReport {
    pub(super) fn emit(&self, device: &wgpu::Device, plan: &Plan) {
        event(|| {
            serde_json::json!({
                "type":"heap","plan_key":plan.trace_key(),"backend":format!("{:?}",device.adapter_info().backend),
                "before":self.unaliased_bytes,"after":self.heap_bytes,"total":self.total_bytes,"recycled_bytes":self.recycled_bytes,
                "buffer_before":self.buffer_payload_bytes,"buffer_after":self.buffer_heap_bytes,
                "buffers":self.buffers.iter().map(|b|serde_json::json!({"slot":b.slot,"backing":b.backing,"offset":b.offset,"bytes":b.bytes,"alignment":b.alignment,"first":b.first,"last":b.last})).collect::<Vec<_>>(),
                "slots":self.slots.iter().map(|s|serde_json::json!({
                    "slot":s.slot,"heap":s.heap,"samples":s.samples,"mips":s.mips,"layers":s.layers,"initialize":s.initialize.iter().map(|r|[r.start,r.end]).collect::<Vec<_>>(),"offset":s.offset,"alignment":s.alignment,"first":s.first,"last":s.last,"format":format!("{:?}",s.format),"bytes":s.bytes
                })).collect::<Vec<_>>(),
                "switches":self.switches.iter().map(|v|serde_json::json!({"from":v.previous,"to":v.next,"last_use":v.last_use,"release":v.release,"acquire":v.acquire,"split":v.split()})).collect::<Vec<_>>()
            })
        });
    }
}

fn place(
    device: &wgpu::Device,
    graph: &FrameGraph,
    plan: &Plan,
    budget: Option<u64>,
    optimize: bool,
    _pool: &Pool,
) -> Result<PlacementResult, String> {
    let candidates = if optimize {
        Image::gather(graph, plan, device)
    } else {
        Vec::new()
    };
    activate(device, plan, &candidates, budget, _pool)
}

fn activate(
    device: &wgpu::Device,
    plan: &Plan,
    candidates: &[Image],
    budget: Option<u64>,
    _pool: &Pool,
) -> Result<PlacementResult, String> {
    let result = if candidates.len() < 2 {
        PlacementResult::ordinary(plan, budget)?
    } else {
        match device.adapter_info().backend {
            #[cfg(all(
                target_arch = "x86_64",
                any(target_os = "windows", target_os = "linux")
            ))]
            wgpu::Backend::Vulkan => vulkan::allocate(device, plan, candidates, budget, _pool)?,
            #[cfg(all(target_arch = "x86_64", target_os = "windows"))]
            wgpu::Backend::Dx12 => dx12::allocate(device, plan, candidates, budget, _pool)?,
            _ => PlacementResult::ordinary(plan, budget)?,
        }
    };
    Ok(result)
}

pub(super) fn managed(
    lane: &ComputeLane,
    graph: &FrameGraph,
    plan: Plan,
    copies: &[Resource],
    budget: Option<u64>,
) -> Result<(Arena, Option<std::sync::Arc<Ownership>>, HeapReport), String> {
    if plan
        .passes
        .iter()
        .any(|p| graph.tasks[p.index].program.is_none())
    {
        return Err("unregistered pass in a sealed graph".into());
    }
    let device = &lane.device;
    let optimize = crate::RenderOptimizer::configured() != crate::RenderOptimizer::Native;
    let buffers = if optimize {
        buffers::Buffers::solve(graph, &plan, &device.limits())?
    } else {
        Default::default()
    };
    let saved = buffers
        .before
        .checked_sub(buffers.after)
        .ok_or("invalid packed buffer total")?;
    let mut result = place(
        device,
        graph,
        &plan,
        budget.map(|n| n.saturating_add(saved)),
        optimize,
        &lane.heaps,
    )?;
    let report = &mut result.report;
    report.total_bytes = report
        .total_bytes
        .checked_sub(saved)
        .ok_or("incorrect buffer allocation")?;
    report.buffers = buffers.slots;
    report.buffer_payload_bytes = buffers.before;
    report.buffer_heap_bytes = buffers.after;
    if budget.is_some_and(|cap| report.total_bytes > cap) {
        return Err("transient budget exceeded".into());
    }
    let timeline = Ownership::new(device, &plan, &result.report, result.markers)?;
    let arena = Arena::allocate_images(
        device,
        graph,
        plan,
        copies,
        result.textures,
        &result.report.buffers,
    )?;
    Ok((arena, timeline, result.report))
}
/// Recreate only the placed image wrappers. All other allocations, outputs,
/// imported handles and shader pipelines stay bound across submissions.
pub(super) struct Replay(Vec<Image>);
impl Replay {
    pub fn new(graph: &FrameGraph, arena: &Arena) -> Self {
        Self(Image::gather(graph, arena.plan(), &arena.device))
    }
    pub fn activate(
        &self,
        lane: &ComputeLane,
        arena: &mut Arena,
        prior: &mut HeapReport,
    ) -> Result<(std::sync::Arc<Ownership>, Vec<Resource>), String> {
        let result = activate(&lane.device, arena.plan(), &self.0, None, &lane.heaps)?;
        if result.report.slots != prior.slots
            || result.report.switches != prior.switches
            || result.report.heap_bytes != prior.heap_bytes
        {
            return Err("native heap layout changed during replay".into());
        }
        let ownership = Ownership::new(&lane.device, arena.plan(), prior, result.markers)?
            .ok_or("missing native heap ownership")?;
        let changed = arena.bind_placed(&result.textures)?;
        prior.recycled_bytes = result.report.recycled_bytes;
        Ok((ownership, changed))
    }
}
