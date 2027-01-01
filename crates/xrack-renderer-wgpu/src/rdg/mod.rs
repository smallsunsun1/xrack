//! Typed dependencies for frame submission, feature scratch and image graphs.
//! All ranges are half open. Buffer coordinates are bytes, image coordinates
//! are layer * mip_count + mip. One write creates one immutable version.
use crate::render_graph::{Stage, SubmissionOrder, submission_order};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

pub(crate) fn adaptive() -> bool {
    static ENABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLE.get_or_init(|| {
        crate::RenderOptimizer::configured() != crate::RenderOptimizer::Native
            && std::env::var("XRACK_RDG_ADAPTIVE").as_deref() != Ok("0")
    })
}
mod common;
mod fusion;
mod shader_cost;
pub use fusion::{FragmentGraph, FusedFragment};
pub use shader_cost::FusionCost;
mod link;
mod pass;
pub(crate) use pass::{PassId, PassKind};
mod memory;
pub use memory::{Residency, SceneMemory};
mod reflection;
mod region;
pub(crate) use link::RecordedRegion;
pub use link::{Handoff, LinkedRegion};
pub use reflection::{BindingKind, ShaderBinding, ShaderEntry, ShaderInterface};
pub(crate) use region::Region;
mod inspect;
#[cfg(all(test, not(target_family = "wasm")))]
mod measurements;
mod probe;
pub(crate) mod shader_values;
#[cfg(xrg_live)]
pub(crate) use common::Frozen;
pub use common::{CommonGraph, CommonPlan, ValueId};
pub use probe::{DebugOptions, InstrumentedGraph, Probe};

// Build-time host tool. Only precompiled data is needed on portable targets.
#[cfg(xrg_live)]
#[doc(hidden)]
pub fn export_builtin_expressions() -> Result<String, String> {
    use std::fmt::Write;
    let mut rows = crate::scene3d::builtin_expressions()?;
    rows.sort();
    rows.dedup();
    if rows.windows(2).any(|r| r[0].0 == r[1].0) {
        return Err("ambiguous baked expression".into());
    }
    let mut out = String::from(
        "pub(crate) type Expression = (&'static [u16], &'static [u16], &'static [u16]);\n#[rustfmt::skip]\npub(crate) const EXPRESSIONS: &[Expression] = &[\n",
    );
    for (key, owners, order) in rows {
        writeln!(out, "    (&{key:?},&{owners:?},&{order:?}),").map_err(|e| e.to_string())?;
    }
    out.push_str("];\n");
    writeln!(
        out,
        "#[cfg(not(xrg_live))]\npub(crate) const FORWARD_ROWS: u64 = {:#018x};",
        pixels::portable_row_plan()?
    )
    .map_err(|e| e.to_string())?;
    Ok(out)
}
pub(crate) use inspect::active as capturing;
pub(crate) use inspect::frame::{
    Recorded, array_view, compute as record_compute, compute_buffers, compute_ranges, event,
    image_group, raster as record_raster, sample_images, sampled_group, uniform_group,
};
pub(crate) use inspect::observe;
pub(crate) use inspect::record_images;
pub(crate) use inspect::requested;
pub use inspect::{CaptureRequest, FrameHistory, GpuSpan, Insights, capture};
#[derive(Default, Debug, Clone, Copy)]
pub struct PipelineCoverage {
    pub draws: u64,
    pub cached: u64,
    pub requested: u64,
    pub prewarmed: u64,
    pub cold: u64,
    pub late: u64,
}
mod batch;
mod builtin;
pub(crate) use builtin::ComputeModule;
mod kernels;
pub(crate) use batch::dispatches;
pub use batch::{BatchPlan, BatchStats, ColorTarget, Command, DepthTarget, Dispatch, Draw};
pub(crate) use kernels::{
    Argument, ComputeChain, Kernel, KernelGroup, KernelGroups, Launch, Parameters,
};
mod heap;
#[cfg(not(target_family = "wasm"))]
pub(crate) use heap::scene::{Activation, ViewAllocator, ViewImages};
pub use heap::{
    HeapArena, HeapCacheStats, HeapReport, HeapSwitch, ImageCommand, ImageInput, PlacedBuffer,
    PlacedSlot,
};
mod execute;
mod feedback;
#[cfg(xrg_live)]
mod filter_fusion;
pub use feedback::TimedArena;
mod overlap;
pub use overlap::{
    GraphReplay, OverlapArena, ProducerSpec, QueueCommand, QueueMeasurement, QueuePolicy,
    QueueSample, QueueTiming, ScheduleFeedback,
};
#[cfg(xrg_live)]
mod compiler;
mod packing;
mod pixels;
mod recording;
// Desktop builds compile the MLIR policy as part of the build. Other targets
// use its byte-for-byte export, checked by //mlir/xrg:runtime-schedules.
#[cfg(xrg_bindings)]
use xrg_plans::policy;
#[cfg(not(xrg_bindings))]
#[allow(dead_code)]
mod policy;
pub use pixels::ImagePlane;
pub(crate) use policy::{prefer_specialization, reject_regression};
#[cfg(all(test, not(target_family = "wasm")))]
mod frame_tests;
#[cfg(test)]
mod tests;
use execute::Physical;
pub use execute::{Arena, Bindings};
mod external;
mod history;
mod inline;
pub use history::HistoryResources;
pub(crate) use inline::FeaturePasses;
mod managed;
pub use managed::{
    ColorOutput, DepthOutput, DrawWork, Grid, IndexStream, Raster, ShaderArgument, ShaderInput,
    VertexStream,
};
mod submit;
mod transfer;
mod window;
pub use external::{Extracted, GraphAllocation, GraphBudget, GraphSubmission};
pub use transfer::{Downloads, Readback};
#[cfg(not(target_family = "wasm"))]
pub(crate) use window::{FrozenScene, WindowShape};
pub(crate) mod tables;
pub(crate) use submit::{Atlas, Attachments, PreparedSubmission, Submissions};
#[cfg(not(target_family = "wasm"))]
mod parallel;
#[cfg(not(target_family = "wasm"))]
mod scene;
#[cfg(not(target_family = "wasm"))]
pub(crate) mod scene_queue;
#[cfg(not(target_family = "wasm"))]
pub use scene_queue::SceneQueueStats;
#[cfg(not(target_family = "wasm"))]
mod setup;
#[cfg(not(target_family = "wasm"))]
mod workers;
#[cfg(not(target_family = "wasm"))]
pub(crate) use inspect::frame::{WindowReceipt, window_receipt};
#[cfg(not(target_family = "wasm"))]
pub(crate) use parallel::start_coverage;
#[cfg(not(target_family = "wasm"))]
pub use setup::GraphSetup;
#[cfg(not(target_family = "wasm"))]
pub(crate) use workers::Timeline as RecordingTimeline;
#[cfg(not(target_family = "wasm"))]
pub use workers::prepare_parallel;
mod compute;
#[cfg(all(target_arch = "x86_64", target_os = "windows"))]
mod directx;
mod native_cache;
#[cfg(all(
    target_arch = "x86_64",
    any(target_os = "windows", target_os = "linux")
))]
mod sharing;
#[cfg(all(
    target_arch = "x86_64",
    any(target_os = "windows", target_os = "linux")
))]
mod vulkan;
pub use compute::{ComputeLane, Producer};
pub(crate) use compute::{DeviceQueues, request};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Single-view color, MSAA or depth attachment. Imported or transient.
    Attachment {
        size: [u32; 2],
        format: wgpu::TextureFormat,
        samples: u32,
    },
    Buffer {
        bytes: u64,
    },
    Image {
        size: [u32; 2],
        mips: u32,
        layers: u32,
        format: wgpu::TextureFormat,
    },
    Token,
}
impl Kind {
    pub(crate) fn attachment(t: &wgpu::Texture) -> Self {
        Self::Attachment {
            size: [t.width(), t.height()],
            format: t.format(),
            samples: t.sample_count(),
        }
    }
    fn units(self) -> u64 {
        match self {
            Self::Attachment { .. } => 1,
            Self::Buffer { bytes } => bytes,
            Self::Image { mips, layers, .. } => u64::from(mips) * u64::from(layers),
            Self::Token => 1,
        }
    }
    fn bytes(self) -> u64 {
        match self {
            Self::Attachment {
                size,
                format,
                samples,
            } => Self::Image {
                size,
                format,
                mips: 1,
                layers: 1,
            }
            .bytes()
            .saturating_mul(u64::from(samples)),
            Self::Buffer { bytes } => bytes,
            Self::Token => 0,
            Self::Image {
                size: [w, h],
                mips,
                layers,
                format,
            } => {
                let (x, y) = format.block_dimensions();
                let b = u64::from(format.block_copy_size(None).unwrap_or(4));
                (0..mips).fold(0u64, |n, i| {
                    n.saturating_add(
                        u64::from((w >> i).max(1).div_ceil(x))
                            .saturating_mul(u64::from((h >> i).max(1).div_ceil(y)))
                            .saturating_mul(b)
                            .saturating_mul(u64::from(layers)),
                    )
                })
            }
        }
    }
}
impl Kind {
    /// The declared payload of a view. Texture ranges may cross layer
    /// boundaries. Sum whole layers arithmetically even for large arrays.
    fn view_bytes(self, range: Range<u64>) -> u64 {
        match self {
            Kind::Buffer { .. } => range.end - range.start,
            Kind::Image {
                size: [w, h],
                mips,
                format,
                ..
            } => {
                let m = u64::from(mips);
                let mut total = 0u64;
                for level in 0..mips {
                    let at = |n: u64| n / m + u64::from(n % m > u64::from(level));
                    let layers = at(range.end) - at(range.start);
                    let bytes = Kind::Image {
                        size: [(w >> level).max(1), (h >> level).max(1)],
                        mips: 1,
                        layers: 1,
                        format,
                    }
                    .bytes();
                    total = total.saturating_add(layers.saturating_mul(bytes));
                }
                total
            }
            _ => self.bytes(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Resource(usize, usize);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Uniform,
    Vertex,
    Index,
    Indirect,
    DepthRead,
    DepthWrite,
    DepthLoad,
    StorageReadWrite,
    ColorLoad,
    Read,
    Sample,
    StorageRead,
    StorageWrite,
    Color,
    CopySrc,
    CopyDst,
    Write,
}
impl Access {
    fn reads(self) -> bool {
        !self.writes()
            || matches!(
                self,
                Self::StorageReadWrite | Self::ColorLoad | Self::DepthLoad
            )
    }
    fn writes(self) -> bool {
        matches!(
            self,
            Self::StorageWrite
                | Self::StorageReadWrite
                | Self::DepthWrite
                | Self::DepthLoad
                | Self::ColorLoad
                | Self::Color
                | Self::CopyDst
                | Self::Write
        )
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Use {
    resource: Resource,
    range: Range<u64>,
    access: Access,
}
impl Resource {
    pub fn at(self, range: Range<u64>, access: Access) -> Use {
        Use {
            resource: self,
            range,
            access,
        }
    }
    pub fn all(self, access: Access) -> Use {
        self.at(0..u64::MAX, access)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pipe {
    Graphics,
    Compute,
    Copy,
}
#[derive(Debug, Clone)]
struct Declaration {
    dedicated: bool,
    sized_binding: bool,
    id: Resource,
    name: String,
    kind: Kind,
    imported: bool,
    residency: Residency,
    exported: bool,
}
#[derive(Debug, Clone, Hash)]
enum Program {
    Compute {
        wgsl: std::sync::Arc<str>,
        groups: [u32; 3],
        #[cfg(xrg_live)]
        filter: Option<std::sync::Arc<filter_fusion::Source>>,
    },
    Transfer(transfer::Transfer),
    Shader(std::sync::Arc<managed::Shader>),
    StorageDraw(std::sync::Arc<str>),
    ReadImage(pixels::Layout),
    WriteImage(pixels::Layout),
}

#[derive(Debug, Clone)]
struct Task {
    kind: PassKind,
    name: String,
    program: Option<Program>,
    async_eligible: bool,
    recorded: bool,
    pipe: Pipe,
    uses: Vec<Use>,
    keep: bool,
    discard: Vec<Resource>,
    resolves: Vec<(Resource, Resource)>,
    dependencies: Vec<usize>,
}
impl Task {
    fn kernel(&self) -> Option<(&str, Grid)> {
        match self.program.as_ref()? {
            Program::Compute { wgsl, groups, .. } => Some((wgsl.as_ref(), Grid::Direct(*groups))),
            #[cfg(all(
                target_arch = "x86_64",
                any(target_os = "windows", target_os = "linux")
            ))]
            Program::Shader(shader) if self.async_eligible => shader.kernel(&self.uses),
            _ => None,
        }
    }
}
#[derive(Clone, Default)]
pub struct FrameGraph {
    resources: Vec<Declaration>,
    tasks: Vec<Task>,
}
#[derive(Clone, Copy)]
enum QueueAssignment<'a> {
    Primary,
    Eligible,
    Selected(&'a [bool]),
}
impl QueueAssignment<'_> {
    fn declared(async_compute: bool) -> Self {
        if async_compute {
            Self::Eligible
        } else {
            Self::Primary
        }
    }
}

/// Coordinate-compressed uses and the reaching definitions before physical
/// barriers are introduced. The same proof feeds XRG and placement.
struct Versions {
    keys: Vec<Vec<u64>>,
    uses: Vec<BTreeMap<(usize, usize), Access>>,
    edges: Vec<BTreeSet<usize>>,
    declared: Vec<usize>,
    #[cfg(xrg_live)]
    exports: Vec<Vec<Option<usize>>>,
    #[cfg(xrg_live)]
    effects: Vec<usize>,
}

#[derive(Default, Clone)]
struct Cell {
    writer: Option<usize>,
    readers: BTreeSet<usize>,
    prior_layout: BTreeSet<usize>,
    state: Option<Access>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transition {
    pub resource: Resource,
    pub range: Range<u64>,
    pub from: Option<Access>,
    pub to: Access,
    pub alias: Option<Resource>,
}
/// The recording constraint supplied to the planner. Queue eligibility
/// and the final selected GPU lane are independent of this constraint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PassOrder {
    Dependencies,
    Effect,
    Recorded,
    Stage,
    Attachment,
    PacketGroup,
    EncoderBoundary,
    Movable,
    Declared,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scheduled {
    pub uses: Vec<Use>,
    pub discard: Vec<Resource>,
    pub resolves: Vec<(Resource, Resource)>,
    pub index: usize,
    pub name: String,
    pub pipe: Pipe,
    /// Already encoded in this position of a primary command buffer.
    pub recorded: bool,
    /// True only for work assigned to the independent compute queue.
    pub on_compute: bool,
    pub order: PassOrder,
    pub dependencies: Vec<usize>,
    pub waits: Vec<usize>,
    pub barriers: Vec<Transition>,
    pub wave: usize,
}
#[derive(Debug, Clone)]
pub struct Lifetime {
    pub kind: Kind,
    pub imported: bool,
    /// Ownership of the allocation, independent of its first and last use.
    pub residency: Residency,
    pub exported: bool,
    id: Resource,
    pub name: String,
    pub first: usize,
    pub last: usize,
    pub slot: Option<usize>,
    pub bytes: u64,
}
impl Lifetime {
    /// The declaration ID is stable across scheduling and command batching.
    pub fn resource(&self) -> Resource {
        self.id
    }
}
#[derive(Debug, Clone)]
pub struct Plan {
    /// Set only on captured copies of a submitted queue plan. Cached plans
    /// have no frame-specific identity.
    pub timing_id: Option<usize>,
    pub culled: Vec<(usize, String)>,
    /// A necessary minimum under the current descriptor and access contract.
    /// None when no packing search was requested.
    pub lower_bound_bytes: Option<u64>,
    /// Allocation of the original legal schedule, before searching alternatives.
    pub baseline_bytes: u64,
    /// Number of legal schedules evaluated including the declaration order.
    pub schedules_tested: usize,
    pub passes: Vec<Scheduled>,
    pub resources: Vec<Option<Lifetime>>,
    pub slots: Vec<Kind>,
    pub logical_bytes: u64,
    pub allocated_bytes: u64,
}
impl Plan {
    /// True only if the concrete assignment reaches the proven lower bound.
    pub fn minimum_storage_proven(&self) -> bool {
        self.lower_bound_bytes == Some(self.allocated_bytes)
    }
    pub fn lifetime(&self, resource: Resource) -> Option<&Lifetime> {
        self.resources
            .get(resource.0)?
            .as_ref()
            .filter(|r| r.id == resource)
    }
}
impl FrameGraph {
    pub fn resource(&mut self, name: impl Into<String>, kind: Kind, imported: bool) -> Resource {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);
        let id = Resource(
            self.resources.len(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        );
        self.resources.push(Declaration {
            id,
            name: name.into(),
            kind,
            imported,
            residency: if imported {
                Residency::External
            } else {
                Residency::Transient
            },
            exported: false,
            sized_binding: false,
            dedicated: false,
        });
        id
    }
    /// Private storage accessed only by a sized binding. Allows a larger
    /// physical buffer to be reused without exposing its unused tail.
    pub fn storage_slice(
        &mut self,
        name: impl Into<String>,
        bytes: u64,
    ) -> Result<Resource, String> {
        if bytes == 0 || !bytes.is_multiple_of(4) {
            return Err("invalid storage binding length".into());
        }
        let id = self.resource(name, Kind::Buffer { bytes }, false);
        self.resources[id.0].sized_binding = true;
        Ok(id)
    }
    pub fn export(&mut self, id: Resource) -> Result<(), String> {
        self.resources
            .get_mut(id.0)
            .filter(|r| r.id == id && !r.sized_binding)
            .ok_or("unknown export or private storage slice")?
            .exported = true;
        Ok(())
    }
    pub fn pass(
        &mut self,
        name: impl Into<String>,
        pipe: Pipe,
        uses: impl IntoIterator<Item = Use>,
        keep: bool,
    ) -> usize {
        self.pass_with_kind(PassKind::Custom, name, pipe, uses, keep)
    }

    pub(crate) fn builtin(
        &mut self,
        kind: PassKind,
        pipe: Pipe,
        uses: impl IntoIterator<Item = Use>,
        keep: bool,
    ) -> usize {
        self.pass_with_kind(kind, kind.label(), pipe, uses, keep)
    }

    fn pass_with_kind(
        &mut self,
        kind: PassKind,
        name: impl Into<String>,
        pipe: Pipe,
        uses: impl IntoIterator<Item = Use>,
        keep: bool,
    ) -> usize {
        let id = self.tasks.len();
        self.tasks.push(Task {
            kind,
            name: name.into(),
            program: None,
            async_eligible: pipe == Pipe::Compute,
            recorded: false,
            pipe,
            uses: uses.into_iter().collect(),
            keep,
            dependencies: Vec::new(),
            discard: Vec::new(),
            resolves: Vec::new(),
        });
        id
    }
    pub fn depends_on(&mut self, pass: usize, producer: usize) -> Result<(), String> {
        if producer >= pass || pass >= self.tasks.len() {
            return Err("dependency must reference an earlier pass".into());
        }
        self.tasks[pass].dependencies.push(producer);
        Ok(())
    }

    /// Invalidate the attachment ranges written in this pass. Other
    /// layers and mip levels retain their previous initialized contents.
    pub fn discard_after(&mut self, pass: usize, resource: Resource) -> Result<(), String> {
        let t = self.tasks.get_mut(pass).ok_or("unknown discard pass")?;
        if !self
            .resources
            .get(resource.0)
            .is_some_and(|d| d.id == resource)
            || !t.uses.iter().any(|u| {
                u.resource == resource
                    && matches!(
                        u.access,
                        Access::Color | Access::ColorLoad | Access::DepthWrite | Access::DepthLoad
                    )
            })
            || t.discard.contains(&resource)
        {
            return Err(format!("invalid discard in {}", t.name));
        }
        t.discard.push(resource);
        Ok(())
    }

    /// Resolve writes occur inside the render pass and need no extra task.
    pub fn resolve_color(
        &mut self,
        pass: usize,
        source: Resource,
        dest: Resource,
    ) -> Result<(), String> {
        let desc = |id: Resource| {
            self.resources
                .get(id.0)
                .filter(|d| d.id == id)
                .map(|d| d.kind)
        };
        let (
            Some(Kind::Attachment {
                size,
                format,
                samples,
            }),
            Some(
                Kind::Attachment {
                    size: other,
                    format: dst,
                    samples: 1,
                }
                | Kind::Image {
                    size: other,
                    format: dst,
                    mips: 1,
                    layers: 1,
                },
            ),
        ) = (desc(source), desc(dest))
        else {
            return Err("expected MSAA and resolve attachments".into());
        };
        let task = self.tasks.get_mut(pass).ok_or("unknown resolve pass")?;
        if samples <= 1
            || size != other
            || format != dst
            || task.resolves.iter().any(|&(s, _)| s == source)
            || task.uses.iter().any(|u| u.resource == dest)
            || task.pipe != Pipe::Graphics
            || !task.uses.iter().any(|u| {
                u.resource == source && matches!(u.access, Access::Color | Access::ColorLoad)
            })
        {
            return Err("invalid color resolve pair".into());
        }
        task.resolves.push((source, dest));
        task.uses.push(dest.all(Access::Color));
        Ok(())
    }
    // Coordinate compression preserves independent mips and byte ranges
    // without allocating a state entry per byte or per texel.
    fn boundaries(&self) -> Result<Vec<Vec<u64>>, String> {
        let mut keys = Vec::with_capacity(self.resources.len());
        for r in &self.resources {
            if r.name.trim().is_empty()
                || r.kind.units() == 0
                || matches!(r.kind,Kind::Attachment{size,samples,..} if size.contains(&0)||!matches!(samples,1|2|4|8|16))
                || matches!(r.kind,Kind::Image{size,mips,..}
                if size.contains(&0) || mips > 32-size[0].max(size[1]).leading_zeros())
            {
                return Err(format!("invalid resource {}", r.name));
            }
            keys.push(vec![0, r.kind.units()]);
        }
        let mut terminal = BTreeSet::new();
        for pass in &self.tasks {
            if pass.name.trim().is_empty() {
                return Err("empty pass name".into());
            }
            for u in &pass.uses {
                if terminal.contains(&u.resource) {
                    return Err(format!(
                        "{} uses a resource after its final access",
                        pass.name
                    ));
                }
                let r = self
                    .resources
                    .get(u.resource.0)
                    .filter(|r| r.id == u.resource)
                    .ok_or("unknown resource")?;
                let end = if u.range.end == u64::MAX {
                    r.kind.units()
                } else {
                    u.range.end
                };
                if (r.sized_binding
                    && !matches!(
                        u.access,
                        Access::StorageRead | Access::StorageWrite | Access::StorageReadWrite
                    ))
                    || u.range.start >= end
                    || end > r.kind.units()
                    || matches!(u.access, Access::Color | Access::ColorLoad | Access::Sample)
                        && !matches!(r.kind, Kind::Image { .. } | Kind::Attachment { .. })
                    || matches!(
                        u.access,
                        Access::Uniform | Access::Vertex | Access::Index | Access::Indirect
                    ) && !matches!(r.kind, Kind::Buffer { .. })
                    || matches!(u.access, Access::Vertex | Access::Index)
                        && pass.pipe != Pipe::Graphics
                    || matches!(
                        u.access,
                        Access::DepthRead | Access::DepthWrite | Access::DepthLoad
                    ) && (pass.pipe != Pipe::Graphics
                        || !matches!(r.kind,Kind::Attachment{format,..}|Kind::Image{format,..} if format.is_depth_stencil_format()))
                    || matches!(r.kind, Kind::Attachment { .. })
                        && !matches!(u.access, Access::CopySrc | Access::CopyDst)
                        && !matches!(
                            u.access,
                            Access::Sample
                                | Access::Color
                                | Access::ColorLoad
                                | Access::DepthRead
                                | Access::DepthWrite
                                | Access::DepthLoad
                        )
                    || matches!(u.access, Access::Color | Access::ColorLoad)
                        && (pass.pipe != Pipe::Graphics
                            || matches!(r.kind,Kind::Attachment{format,..}|Kind::Image{format,..} if format.is_depth_stencil_format()))
                    || matches!(r.kind,Kind::Attachment{samples,..} if samples>1)
                        && matches!(u.access, Access::CopyDst | Access::CopySrc)
                    || pass.pipe == Pipe::Copy
                        && !matches!(
                            u.access,
                            Access::CopySrc | Access::CopyDst | Access::Read | Access::Write
                        )
                {
                    return Err(format!(
                        "{}: invalid {:?} of {}",
                        pass.name, u.access, r.name
                    ));
                }
                if r.exported && matches!(&pass.program,Some(Program::Transfer(t)) if t.is_final())
                {
                    terminal.insert(r.id);
                }
                // Both outer boundaries are already present. Whole-resource
                // users need no extra allocation or sorting.
                if u.range.start != 0 {
                    keys[u.resource.0].push(u.range.start);
                }
                if end != r.kind.units() {
                    keys[u.resource.0].push(end);
                }
            }
        }
        for k in keys.iter_mut().filter(|k| k.len() > 2) {
            k.sort_unstable();
            k.dedup();
        }
        Ok(keys)
    }

    /// A dedicated compute lane is a capability of the executor. On one
    /// queue all work stays ordered. Multi-queue lifetime reuse requires
    /// proof of ordering across both lanes.
    pub fn compile(&self, async_compute: bool) -> Result<Plan, String> {
        self.compile_inner(async_compute, false, None)
    }

    /// Compile at a scene layout cache miss. The renderer exposes only
    /// still-unrecorded pure commands with a complete binding contract.
    pub(crate) fn compile_recording(&self, scope: &str, movable: &[usize]) -> Result<Plan, String> {
        self.compile_bound(scope, movable, &[])
    }

    fn compile_bound(
        &self,
        scope: &str,
        movable: &[usize],
        jobs: &[window::WindowJob],
    ) -> Result<Plan, String> {
        if self.tasks.len() > 1
            && crate::RenderOptimizer::configured() != crate::RenderOptimizer::Native
        {
            return self.recording_order(scope, movable, jobs);
        }
        self.compile(false)
    }

    /// Search independent pass orders at graph construction time. The original
    /// order wins ties. A hard limit is checked before allocating GPU memory.
    pub fn compile_packed(&self, async_compute: bool, limit: Option<u64>) -> Result<Plan, String> {
        let plan = self.compile_inner(async_compute, true, None)?;
        if let Some(cap) = limit
            && plan.allocated_bytes > cap
        {
            if let Some(floor) = plan.lower_bound_bytes
                && floor > cap
            {
                return Err(format!(
                    "graph requires at least {floor} bytes, budget is {cap}"
                ));
            }
            return Err(format!(
                "best verified graph uses {} bytes, budget is {cap}",
                plan.allocated_bytes
            ));
        }
        Ok(plan)
    }

    fn versions(&self) -> Result<Versions, String> {
        let keys = self.boundaries()?;
        let mut writes: Vec<Vec<Option<usize>>> =
            keys.iter().map(|k| vec![None; k.len() - 1]).collect();
        let mut edges = Vec::with_capacity(self.tasks.len());
        let mut uses = Vec::with_capacity(self.tasks.len());
        let mut roots = vec![];
        let mut discarded = BTreeSet::new();
        for (i, p) in self.tasks.iter().enumerate() {
            let mut access = BTreeMap::new();
            let mut deps: BTreeSet<_> = p.dependencies.iter().copied().collect();
            if p.keep {
                roots.push(i);
            }
            for u in &p.uses {
                let ri = u.resource.0;
                let r = &self.resources[ri];
                let k = &keys[ri];
                let start = k.partition_point(|&v| v < u.range.start);
                let end = k.partition_point(|&v| v < u.range.end).min(k.len() - 1);
                for (j, cell) in writes[ri].iter_mut().enumerate().take(end).skip(start) {
                    if let Some(prev) = access.insert((ri, j), u.access) {
                        if prev != u.access || u.access.writes() {
                            return Err(format!("{}: overlapping uses of {}", p.name, r.name));
                        }
                        continue;
                    }
                    let loads = u.access.writes() && u.access.reads();
                    if discarded.contains(&(ri, j)) && (loads || !u.access.writes()) {
                        return Err(format!("{}: read after discard of {}", p.name, r.name));
                    }
                    if loads {
                        if let Some(prior) = *cell {
                            deps.insert(prior);
                        } else if !r.imported {
                            return Err(format!("{}: load of uninitialized {}", p.name, r.name));
                        }
                    }
                    if u.access.writes() {
                        *cell = Some(i);
                        let drop = p.discard.contains(&r.id)
                            && matches!(
                                u.access,
                                Access::Color
                                    | Access::ColorLoad
                                    | Access::DepthWrite
                                    | Access::DepthLoad
                            );
                        if drop {
                            discarded.insert((ri, j));
                        } else {
                            discarded.remove(&(ri, j));
                            if r.imported {
                                roots.push(i);
                            }
                        }
                    } else if let Some(writer) = *cell {
                        deps.insert(writer);
                    } else if !r.imported {
                        return Err(format!("{}: uninitialized read of {}", p.name, r.name));
                    }
                }
            }
            edges.push(deps);
            uses.push(access);
        }
        #[cfg(xrg_live)]
        let effect_count = roots.len();
        for (r, w) in self.resources.iter().zip(&writes) {
            if r.exported {
                if discarded
                    .range((r.id.0, 0)..=(r.id.0, usize::MAX))
                    .next()
                    .is_some()
                {
                    return Err(format!("discarded output {}", r.name));
                }
                for writer in w {
                    if let Some(id) = writer {
                        roots.push(*id);
                    } else if !r.imported {
                        return Err(format!("unwritten export {}", r.name));
                    }
                }
            }
        }
        #[cfg(xrg_live)]
        let effects = if effect_count == 0 {
            Vec::new()
        } else {
            roots[..effect_count].to_vec()
        };
        let mut live = vec![false; self.tasks.len()];
        while let Some(i) = roots.pop() {
            if !std::mem::replace(&mut live[i], true) {
                roots.extend(edges[i].iter().copied());
            }
        }
        let declared: Vec<_> = live
            .iter()
            .enumerate()
            .filter_map(|(i, &v)| v.then_some(i))
            .collect();
        Ok(Versions {
            keys,
            uses,
            edges,
            declared,
            #[cfg(xrg_live)]
            exports: writes,
            #[cfg(xrg_live)]
            effects,
        })
    }

    fn compile_inner(
        &self,
        async_compute: bool,
        search: bool,
        profile: Option<(&[u64], u64)>,
    ) -> Result<Plan, String> {
        let mut versions = self.versions()?;
        #[cfg(xrg_live)]
        let lowering = search || profile.is_some();
        #[cfg(not(xrg_live))]
        let lowering = false;
        let mut edges = if lowering {
            versions.edges.clone()
        } else {
            std::mem::take(&mut versions.edges)
        };
        let declared = &versions.declared;
        let queues = QueueAssignment::declared(async_compute);
        let mut best = self.place(queues, &versions, &mut edges, declared, None)?;
        if !search && profile.is_none() {
            return Ok(best);
        }
        let times = profile.map(|(t, _)| t);
        if let Some(times) = times
            && (times.len() != self.tasks.len()
                || declared
                    .iter()
                    .any(|&i| !(1..=1_000_000_000).contains(&times[i])))
        {
            return Err("incomplete or invalid GPU profile".into());
        }
        let cap = profile.map_or(u64::MAX, |(_, cap)| cap);
        let floor = self.storage_floor(&best, async_compute);
        best.lower_bound_bytes = Some(floor);
        // A proof of minimal storage does not imply a minimum pass count.
        // Only a single queue can coalesce these command groups.
        let continuation = if async_compute {
            None
        } else {
            self.continuation_order(declared, &edges)
        };
        let packed = times.is_none() && best.minimum_storage_proven();
        if packed && continuation.is_none() {
            return Ok(best);
        }
        let group_cost = continuation.is_some();
        let cost = |plan: &Plan| {
            let (time, bytes, area) = times.map_or((0, plan.allocated_bytes, 0), |ns| {
                feedback::cost(plan, ns, async_compute)
            });
            let groups = if group_cost {
                batch::groups(plan) as u64
            } else {
                0
            };
            (time, bytes, groups, area)
        };
        let baseline = best.allocated_bytes;
        let mut tested = 1;
        let mut score = cost(&best);
        // Rank every verified candidate. Missing the theoretical lower
        // bound does not imply that the candidate misses the caller's cap.
        let mut consider = |candidate: Plan| {
            tested += 1;
            let proposed = cost(&candidate);
            if !policy::prefer_order(
                score.0, score.1, score.2, score.3, proposed.0, proposed.1, proposed.2, proposed.3,
                cap,
            ) {
                return false;
            }
            best = candidate;
            score = proposed;
            !group_cost && times.is_none() && best.allocated_bytes == floor
        };
        // The precompiled XRG release ranking is enough when its order
        // proves the exact bound. Never use this shortcut for a latency
        // profile, pass merging or an independent queue assignment.
        #[cfg(xrg_live)]
        if !async_compute
            && !group_cost
            && times.is_none()
            && policy::order_search(declared.len() as u64, self.resources.len() as u64, false).1
            && let Some(order) = self.pressure_order(declared, &edges)
        {
            let plan = self.place(queues, &versions, &mut edges.clone(), &order, None)?;
            if consider(plan) {
                event(|| {
                    serde_json::json!({
                        "type":"xrg_storage_bound","order":order,
                        "baseline_bytes":baseline,"allocated_bytes":floor
                    })
                });
                return Ok(Plan {
                    baseline_bytes: baseline,
                    lower_bound_bytes: Some(floor),
                    schedules_tested: tested,
                    ..best
                });
            }
        }
        let mut preferred = Vec::new();
        #[cfg(xrg_live)]
        let mut proposals = Vec::new();
        #[cfg(xrg_live)]
        if !packed && declared.len() > 1 {
            let mut propose = |profile| -> Result<(), String> {
                let proposed =
                    self.lower_frame(&versions, &edges, async_compute, profile, false, None)?;
                let order: Vec<_> = proposed.order.iter().map(|q| q.task).collect();
                if &order != declared {
                    preferred.retain(|prior| *prior != order);
                    proposals.push((order.clone(), proposed.predecessor));
                    preferred.insert(0, order);
                }
                Ok(())
            };
            // A profile may favor latency over the only order fitting the cap.
            // Keep the pressure candidate for graphs outside beam-search limits.
            if times.is_some()
                && policy::order_search(declared.len() as u64, self.resources.len() as u64, true).1
            {
                propose(None)?;
            }
            propose(times)?;
        }
        if let Some(order) = continuation {
            preferred.retain(|other| *other != order);
            preferred.insert(0, order);
        }
        // A verified compiler proposal can meet the storage lower bound.
        // Expand the bounded frontier only if the scoring loop still needs
        // another candidate. Timed and render-pass comparisons keep all
        // alternatives and the original priority on ties.
        let alternatives = std::iter::once_with(|| {
            if packed {
                Vec::new()
            } else {
                self.orders(declared, &edges, times)
            }
        })
        .flatten()
        .filter(|order| !preferred.contains(order));
        for order in preferred.iter().cloned().chain(alternatives) {
            #[cfg(xrg_live)]
            let aliases = proposals
                .iter()
                .rev()
                .find(|(ids, _)| *ids == order)
                .map(|(_, a)| a.as_slice());
            #[cfg(not(xrg_live))]
            let aliases = None;
            let candidate = self.place(queues, &versions, &mut edges.clone(), &order, aliases)?;
            if consider(candidate) {
                break;
            }
        }
        if best.allocated_bytes > cap {
            return Err("no verified GPU schedule within budget".into());
        }
        best.baseline_bytes = baseline;
        best.lower_bound_bytes = Some(floor);
        best.schedules_tested = tested;
        Ok(best)
    }

    fn place(
        &self,
        queues: QueueAssignment<'_>,
        versions: &Versions,
        edges: &mut [BTreeSet<usize>],
        order: &[usize],
        aliases: Option<&[Option<usize>]>,
    ) -> Result<Plan, String> {
        let Versions { keys, uses, .. } = versions;
        let mut cells: Vec<Vec<Cell>> = keys
            .iter()
            .map(|k| vec![Cell::default(); k.len() - 1])
            .collect();
        let mut passes = Vec::with_capacity(order.len());
        let mut waves = vec![0; self.tasks.len()];
        let mut resources = vec![None::<Lifetime>; self.resources.len()];
        let lane = |i: usize| match queues {
            QueueAssignment::Primary => false,
            QueueAssignment::Eligible => self.tasks[i].async_eligible,
            QueueAssignment::Selected(mask) => mask[i],
        };
        for &i in order {
            let p = &self.tasks[i];
            let mut barriers = vec![];
            let deps = &mut edges[i];
            for (&(ri, j), &to) in &uses[i] {
                let c = &mut cells[ri][j];
                if to.writes() {
                    deps.extend(c.writer);
                    deps.append(&mut c.readers);
                    c.prior_layout.clear();
                    c.writer = Some(i);
                } else {
                    // Two read layouts may still require a transition. Do
                    // not move a change of layout across an active reader.
                    if c.state.is_some_and(|state| state != to) {
                        c.prior_layout.clone_from(&c.readers);
                    }
                    deps.extend(c.prior_layout.iter().copied());
                    c.readers.insert(i);
                }
                let r = &self.resources[ri];
                let life = resources[ri].get_or_insert_with(|| Lifetime {
                    id: r.id,
                    imported: r.imported,
                    residency: r.residency,
                    exported: r.exported,
                    kind: r.kind,
                    name: r.name.clone(),
                    first: passes.len(),
                    last: passes.len(),
                    slot: None,
                    bytes: r.kind.bytes(),
                });
                life.last = passes.len();
                if r.kind != Kind::Token && (c.state != Some(to) || to.writes()) {
                    barriers.push(Transition {
                        resource: r.id,
                        range: keys[ri][j]..keys[ri][j + 1],
                        from: c.state,
                        to,
                        alias: None,
                    });
                }
                c.state = Some(to);
            }
            if deps.iter().any(|&j| waves[j] == 0) {
                return Err(format!("invalid schedule before {}", p.name));
            }
            let wave = deps.iter().map(|&j| waves[j]).max().unwrap_or(0);
            waves[i] = wave + 1;
            // Adjacent subresources with the same state change need a single
            // transition. Never merge across resources or access classes.
            barriers.dedup_by(|next, prior| {
                if prior.resource == next.resource
                    && prior.from == next.from
                    && prior.to == next.to
                    && prior.range.end == next.range.start
                {
                    prior.range.end = next.range.end;
                    true
                } else {
                    false
                }
            });
            passes.push(Scheduled {
                uses: p.uses.clone(),
                discard: p.discard.clone(),
                resolves: p.resolves.clone(),
                index: i,
                name: p.name.clone(),
                pipe: p.pipe,
                on_compute: lane(i),
                recorded: p.recorded,
                order: if p.recorded {
                    PassOrder::Recorded
                } else if p.keep && p.program.is_none() {
                    PassOrder::Effect
                } else {
                    PassOrder::Dependencies
                },
                dependencies: deps.iter().copied().collect(),
                waits: deps
                    .iter()
                    .copied()
                    .filter(|&j| lane(j) != lane(i))
                    .collect(),
                barriers,
                wave,
            });
        }
        let clocks =
            (!matches!(queues, QueueAssignment::Primary)).then(|| self.retirement_clocks(&passes));
        let mut slots = Vec::<Kind>::new();
        let mut owners = Vec::<(usize, usize)>::new();
        let mut logical_bytes = 0u64;
        let mut allocated_bytes = 0u64;
        let mut order: Vec<_> = resources
            .iter()
            .enumerate()
            .filter_map(|(i, v)| Some((v.as_ref()?.first, i)))
            .collect();
        order.sort_unstable();
        // Tiny graphs are cheaper to scan. Index wide layouts to avoid
        // rescanning every live owner for every new allocation.
        let mut free = (order.len() > 64).then(packing::SlotIndex::default);
        let mut bindings = aliases.map(|_| vec![None::<usize>; self.resources.len()]);
        for (first, i) in order {
            let desc = &self.resources[i];
            let life = resources[i].as_mut().ok_or("missing resource interval")?;
            if desc.exported {
                life.last = passes.len();
            }
            if desc.imported || desc.kind == Kind::Token {
                continue;
            }
            logical_bytes = logical_bytes
                .checked_add(life.bytes)
                .ok_or("resource budget overflow")?;
            // Declaration order alone says nothing about concurrent lanes.
            // Require all previous uses to happen before all new uses.
            let ready = |slot: usize| {
                clocks
                    .as_ref()
                    .is_none_or(|clock| clock[owners[slot].1].precedes(&clock[i]))
            };
            let exact = aliases.is_some() && !desc.sized_binding;
            let slot = if desc.dedicated {
                None
            } else if exact {
                // Materialize the compiler's descriptor reuse chain only after
                // rechecking the actual queue waits and the current slot owner.
                if let Some(old) = aliases.and_then(|a| a[i]) {
                    let slot = bindings
                        .as_ref()
                        .and_then(|b| b[old])
                        .ok_or("unbound XRG alias")?;
                    if owners[slot].1 != old
                        || owners[slot].0 >= first
                        || self.resources[old].dedicated
                        || self.resources[old].sized_binding
                        || slots[slot] != desc.kind
                        || !ready(slot)
                    {
                        return Err("XRG alias failed the retirement proof".into());
                    }
                    Some(slot)
                } else {
                    None
                }
            } else if let Some(free) = &mut free {
                free.take(first, &slots, desc.kind, desc.sized_binding, ready)
            } else {
                owners
                    .iter()
                    .enumerate()
                    .filter(|(j, (last, old))| {
                        *last < first
                            && !self.resources[*old].dedicated
                            && self.resources[*old].sized_binding == desc.sized_binding
                            && (desc.sized_binding || slots[*j] == desc.kind)
                            && ready(*j)
                    })
                    .min_by_key(|(j, _)| {
                        let bytes = slots[*j].bytes();
                        (life.bytes.saturating_sub(bytes), bytes)
                    })
                    .map(|(j, _)| j)
            };
            let index = if let Some(index) = slot {
                if life.bytes > slots[index].bytes() {
                    allocated_bytes = allocated_bytes
                        .checked_add(life.bytes - slots[index].bytes())
                        .ok_or("slot growth overflow")?;
                    slots[index] = desc.kind;
                }
                let (last, old) = owners[index];
                let after = passes[last].index;
                let first_pass = &mut passes[first];
                for b in first_pass.barriers.iter_mut().filter(|b| b.resource.0 == i) {
                    b.alias = Some(self.resources[old].id);
                }
                // A cross-lane reuse is already fenced transitively. Avoid
                // manufacturing another queue wait just for the physical slot.
                if lane(after) == lane(first_pass.index)
                    && !first_pass.dependencies.contains(&after)
                {
                    first_pass.dependencies.push(after);
                }
                owners[index] = (life.last, i);
                index
            } else {
                allocated_bytes = allocated_bytes
                    .checked_add(life.bytes)
                    .ok_or("allocation overflow")?;
                slots.push(desc.kind);
                owners.push((life.last, i));
                slots.len() - 1
            };
            if let Some(bindings) = &mut bindings {
                bindings[i] = Some(index);
            }
            if !exact
                && !desc.dedicated
                && !desc.exported
                && let Some(pool) = &mut free
            {
                pool.track(life.last, index, desc.sized_binding);
            }
            life.slot = Some(index);
        }
        // Aliasing imposes ordering even when the two logical resources have
        // no data edge. Recompute waves before scheduling parallel recording.
        waves.fill(0);
        for p in &mut passes {
            p.wave = p
                .dependencies
                .iter()
                .map(|&j| waves[j] + 1)
                .max()
                .unwrap_or(0);
            waves[p.index] = p.wave;
        }
        let culled = if passes.len() == self.tasks.len() {
            Vec::new()
        } else {
            let mut live = vec![false; self.tasks.len()];
            for pass in &passes {
                live[pass.index] = true;
            }
            self.tasks
                .iter()
                .enumerate()
                .filter(|(i, _)| !live[*i])
                .map(|(i, t)| (i, t.name.clone()))
                .collect()
        };
        Ok(Plan {
            timing_id: None,
            culled,
            lower_bound_bytes: None,
            baseline_bytes: allocated_bytes,
            schedules_tested: 1,
            passes,
            resources,
            slots,
            logical_bytes,
            allocated_bytes,
        })
    }
}
