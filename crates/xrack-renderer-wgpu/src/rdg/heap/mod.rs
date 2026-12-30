//! One-shot native image placement for sequential graph executions.
//! A fresh wrapper starts with undefined contents. Private placed handles
//! never escape a submission. Retained, imported and dedicated images keep
//! their ordinary ownership and cannot share a heap here.
use super::*;
#[cfg(all(target_arch = "x86_64", target_os = "windows"))]
mod dx12;
mod images;
mod layout;
mod offsets;
pub use images::ImageCommand;
#[cfg(all(test, not(target_family = "wasm")))]
mod tests;
#[cfg(all(
    target_arch = "x86_64",
    any(target_os = "windows", target_os = "linux")
))]
mod vulkan;
use layout::{Image, Placement, Requirement};

#[derive(Clone, Debug)]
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
    pub bytes: u64,
}
#[derive(Clone, Debug)]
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
    /// Heap sizes plus payload bytes for ordinary wgpu slots.
    pub total_bytes: u64,
    pub slots: Vec<PlacedSlot>,
    pub switches: Vec<HeapSwitch>,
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
        let mut heap = HeapArena::allocate(&self.device, graph, budget, optimize)?;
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
    device: wgpu::Device,
    report: HeapReport,
    markers: Markers,
    cuts: BTreeSet<usize>,
}

impl HeapArena {
    pub fn new(
        device: &wgpu::Device,
        graph: &FrameGraph,
        budget: Option<u64>,
    ) -> Result<Self, String> {
        Self::allocate(device, graph, budget, true)
    }
    fn allocate(
        device: &wgpu::Device,
        graph: &FrameGraph,
        budget: Option<u64>,
        optimize: bool,
    ) -> Result<Self, String> {
        let (plan, candidates) = if optimize {
            let plan = graph.compile_packed(false, None)?;
            let images = Image::gather(graph, &plan, device);
            (plan, images)
        } else {
            (graph.compile(false)?, Vec::new())
        };
        let result = if candidates.len() < 2 {
            PlacementResult::ordinary(&plan, budget)?
        } else {
            match device.adapter_info().backend {
                #[cfg(all(
                    target_arch = "x86_64",
                    any(target_os = "windows", target_os = "linux")
                ))]
                wgpu::Backend::Vulkan => vulkan::allocate(device, &plan, &candidates, budget)?,
                #[cfg(all(target_arch = "x86_64", target_os = "windows"))]
                wgpu::Backend::Dx12 => dx12::allocate(device, &plan, &candidates, budget)?,
                _ => PlacementResult::ordinary(&plan, budget)?,
            }
        };
        let arena = Arena::allocate_images(device, graph, plan, &[], result.textures)?;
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
    /// task, exactly as declared. On activation, fully clear every mip and
    /// layer of the placed attachment before recording any other access.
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
        let cuts = self.epochs();
        let mut pieces = Vec::new();
        let mut start = 0;
        for end in cuts.into_iter().skip(1) {
            let mut encoder = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("XRack heap epoch"),
                });
            self.arena
                .record(&plan.passes[start..end], &mut encoder, &mut record)?;
            #[cfg(all(target_arch = "x86_64", target_os = "windows"))]
            if matches!(self.markers, Markers::Dx12(_)) {
                // Establish an exclusive, non-decaying state for the
                // outgoing resource before the native split transition.
                for switch in self
                    .report
                    .switches
                    .iter()
                    .filter(|s| s.split() && s.release + 1 == end)
                {
                    let id = plan
                        .resources
                        .iter()
                        .flatten()
                        .find(|r| r.slot == Some(switch.previous) && r.last == switch.last_use)
                        .ok_or("missing released slot")?
                        .id;
                    let texture = self.arena.texture(id)?;
                    let state = if texture.format().is_depth_stencil_format() {
                        wgpu::TextureUses::DEPTH_STENCIL_WRITE
                    } else {
                        wgpu::TextureUses::COLOR_TARGET
                    };
                    encoder.transition_resources(
                        std::iter::empty(),
                        std::iter::once(wgpu::TextureTransition {
                            texture,
                            selector: None,
                            state,
                        }),
                    );
                }
            }
            pieces.push((start, encoder.finish()));
            start = end;
        }
        let last = match &self.markers {
            Markers::Plain => queue.submit(pieces.into_iter().map(|p| p.1)),
            #[cfg(all(
                target_arch = "x86_64",
                any(target_os = "windows", target_os = "linux")
            ))]
            Markers::Vulkan(v) => v.submit(&self.device, queue, pieces)?,
            #[cfg(all(target_arch = "x86_64", target_os = "windows"))]
            Markers::Dx12(d) => d.submit(queue, pieces)?,
        };
        event(|| {
            serde_json::json!({
                "type":"heap","backend":format!("{:?}",self.device.adapter_info().backend),
                "before":self.report.unaliased_bytes,"after":self.report.heap_bytes,
                "slots":self.report.slots.iter().map(|s|serde_json::json!({
                    "slot":s.slot,"heap":s.heap,"samples":s.samples,"mips":s.mips,"layers":s.layers,"offset":s.offset,"alignment":s.alignment,"first":s.first,"last":s.last,"format":format!("{:?}",s.format),"bytes":s.bytes
                })).collect::<Vec<_>>(),
                "switches":self.report.switches.iter().map(|v|serde_json::json!({"from":v.previous,"to":v.next,"last_use":v.last_use,"release":v.release,"acquire":v.acquire,"split":v.split()})).collect::<Vec<_>>()
            })
        });
        observe("native heap", plan);
        if let Some(boundary) = boundary {
            boundary.finish(&self.arena, plan);
        }
        let markers = self.markers;
        queue.on_submitted_work_done(move || drop(markers));
        Ok(last)
    }
}
