//! XRG declarations and checked MLIR schedules. A node ID names a resource
//! version / completion token; imported resources have no producer this frame.
use crate::Command;
use std::collections::BTreeMap;
#[cfg(xrg_live)]
use {crate::Shape, std::time::Instant};

pub mod bloom;
pub mod cost;
#[cfg(xrg_live)]
pub mod frame;
pub mod images;
#[cfg(xrg_live)]
mod material;
pub mod naga_ir;
#[cfg(xrg_live)]
mod native;
pub mod pixels;
#[cfg(xrg_live)]
pub mod rows;
pub mod shader;
pub mod tiles;
#[cfg(any(test, xrg_live))]
mod verify;
pub mod view;

/// Dynamic optimization requires an MLIR-capable target. Offline targets
/// consume the compiler's exported artifacts without linking its libraries.
pub const fn live_available() -> bool {
    cfg!(xrg_live)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Op {
    Task,
    /// Pure filter of an imported image (no input) or one immutable version.
    Filter,
    /// A 2x2 min/max depth reduction that writes every level of the chain.
    DepthInterval,
    Raster,
    Grid(u8),
    Inject,
    Bounce(u32),
    Accumulate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Id(u32);
impl Id {
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Node {
    label: String,
    op: Op,
    inputs: Vec<Id>,
    weight: u32,
    role: view::Role,
}

// The Windows rustdoc launcher drops the .lib extension from native MLIR
// link inputs. graph_example_test runs the same source via the Rust linker.
/// Dependencies use typed task IDs on both live and precompiled targets.
/// Only live targets can compile a newly authored graph at runtime.
///
#[cfg_attr(all(xrg_live, target_os = "windows"), doc = "```no_run")]
#[cfg_attr(not(all(xrg_live, target_os = "windows")), doc = "```")]
#[doc = include_str!("depth_example.rs")]
/// # fn main() -> Result<(), String> { depth_reduction() }
/// ```
///
/// ```compile_fail,E0308
/// use xrg_plans::graph::RenderGraph;
/// let _ = RenderGraph::default().output(0usize);
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct RenderGraph {
    nodes: Vec<Node>,
    outputs: Vec<Id>,
}

/// Mutable resources retain write-after-read ordering in addition to true
/// data dependencies. Only use for buffers/views sharing physical storage.
#[derive(Default)]
pub struct Resource {
    writer: Option<Id>,
    readers: Vec<Id>,
}

#[derive(Clone, Debug, Default)]
pub struct Timing {
    pub setup_ns: u64,
    pub build_ops_ns: u64,
    pub verify_ns: u64,
    pub optimize_ns: u64,
    pub export_ns: u64,
    pub decode_ns: u64,
    pub total_ns: u64,
    pub dump: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExecutionPlan {
    pub receiver_taps: u8,
    pub single_shadow: bool,
    pub order: Vec<Id>,
    /// Overlapping candidates, indexed by their starting schedule position.
    pub filters: Vec<FilterRun>,
    pub commands: Vec<Command>,
    pub slots: Vec<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FilterRun {
    pub start: usize,
    pub depth: usize,
    pub keep_first: bool,
}

impl RenderGraph {
    pub fn add(&mut self, label: impl Into<String>, op: Op, inputs: &[Id]) -> Result<Id, String> {
        if matches!(op, Op::Filter | Op::DepthInterval) && inputs.len() > 1 {
            return Err("an image filter can only read one version".into());
        }
        let label = label.into();
        if label.is_empty() || label.contains('\0') {
            return Err("empty or invalid task name".into());
        }
        if inputs.iter().any(|d| d.index() >= self.nodes.len()) {
            return Err(format!("missing producer of {label}"));
        }
        if !matches!(op, Op::Raster)
            && inputs
                .iter()
                .any(|d| self.nodes[d.index()].op == Op::Raster)
        {
            return Err(format!("backwards raster dependency at {label}"));
        }
        let id = Id(u32::try_from(self.nodes.len()).map_err(|_| "too many tasks")?);
        self.nodes.push(Node {
            label,
            op,
            inputs: inputs.to_vec(),
            weight: 0,
            role: view::Role::Other,
        });
        Ok(id)
    }

    /// Relative work on an independent branch. Resource hazards must still
    /// be represented by edges. Unweighted graphs retain their original order.
    pub fn weighted(&mut self, label: &str, inputs: &[Id], weight: u32) -> Result<Id, String> {
        let id = self.add(label, Op::Task, inputs)?;
        self.nodes[id.index()].weight = weight;
        Ok(id)
    }

    pub fn access(
        &mut self,
        label: impl Into<String>,
        op: Op,
        reads: &mut [&mut Resource],
        writes: &mut [&mut Resource],
    ) -> Result<Id, String> {
        if matches!(op, Op::Filter | Op::DepthInterval) {
            return Err("use immutable graph versions for fusible filters".into());
        }
        let mut inputs = Vec::new();
        for r in reads.iter().chain(writes.iter()) {
            if let Some(id) = r.writer
                && !inputs.contains(&id)
            {
                inputs.push(id);
            }
        }
        for r in writes.iter() {
            for id in &r.readers {
                if !inputs.contains(id) {
                    inputs.push(*id);
                }
            }
        }
        let id = self.add(label, op, &inputs)?;
        for r in reads {
            r.readers.push(id);
        }
        for r in writes {
            r.writer = Some(id);
            r.readers.clear();
        }
        Ok(id)
    }

    pub fn output(&mut self, id: Id) -> Result<(), String> {
        if id.index() >= self.nodes.len() {
            return Err("unknown graph output".into());
        }
        self.outputs.push(id);
        Ok(())
    }
    pub fn count(&self) -> usize {
        self.nodes.len()
    }

    #[cfg(xrg_live)]
    pub fn compile(&self, dump: bool) -> Result<(ExecutionPlan, Timing), String> {
        if self.outputs.is_empty() {
            return Err("render graph has no outputs".into());
        }
        let start = Instant::now();
        let mut timing = Timing::default();
        let plan = native::compile(self, dump, &mut timing)?;
        timing.total_ns = start.elapsed().as_nanos() as u64;
        Ok((plan, timing))
    }

    #[cfg(not(xrg_live))]
    pub fn compile(&self, _dump: bool) -> Result<(ExecutionPlan, Timing), String> {
        Err("dynamic XRG plans require a live compiler".into())
    }

    /// Compile the actual dependency chain for a packed Hi-Z pyramid.
    /// All levels escape into visibility testing. Neither the scheduler
    /// nor the lowering may delete the interior results.
    pub fn depth_reductions(levels: usize, dump: bool) -> Result<(Vec<usize>, Timing), String> {
        if !(1..=32).contains(&levels) {
            return Err("invalid depth level count".into());
        }
        let mut graph = Self::default();
        let mut ids = Vec::with_capacity(levels);
        for i in 0..levels {
            let deps = ids.last().map_or(&[][..], std::slice::from_ref);
            let id = graph.add(format!("depth{i}"), Op::DepthInterval, deps)?;
            graph.output(id)?;
            ids.push(id);
        }
        let (plan, timing) = graph.compile(dump)?;
        if plan.order != ids {
            return Err("incompatible depth order".into());
        }
        let mut stages = Vec::new();
        let mut start = 0;
        while start < levels {
            let count = plan
                .filters
                .iter()
                .find(|r| r.start == start && r.keep_first)
                .map_or(1, |r| r.depth);
            if !(1..=4).contains(&count) || start + count > levels {
                return Err("bad depth reduction extent".into());
            }
            stages.push(count);
            start += count;
        }
        Ok((stages, timing))
    }

    #[cfg(xrg_live)]
    // A single contiguous lighting region can share one pair of scratch slots.
    // Reject unfamiliar shapes rather than skipping intervening graph nodes.
    fn region(&self, order: &[Id]) -> Result<Option<Shape>, String> {
        let mut mask = 0u8;
        let mut previous = None;
        let mut closed = false;
        let mut width = None;
        let mut step = None;
        for &id in order {
            let node = &self.nodes[id.index()];
            if let Some(prev) = previous
                && !node.inputs.contains(&prev)
                && !matches!(
                    node.op,
                    Op::Raster | Op::Task | Op::Filter | Op::DepthInterval
                )
            {
                return Err(format!("broken light dependency at {}", node.label));
            }
            match node.op {
                Op::Task | Op::Raster | Op::Filter | Op::DepthInterval if step.is_none() => {
                    closed = mask != 0;
                    continue;
                }
                Op::Grid(i) if !closed && step.is_none() && i < 4 && (1u8 << i) > mask => {
                    mask |= 1 << i;
                    step = Some(0u32);
                }
                Op::Inject if step == Some(0) => step = Some(1),
                Op::Bounce(i) if i < 12 && step == Some(i + 1) => step = Some(i + 2),
                Op::Accumulate if step.is_some_and(|s| s >= 2) => {
                    let n = step.take().ok_or("missing light input")? - 1;
                    if width.replace(n).is_some_and(|old| old != n) {
                        return Err("inconsistent GI iterations".into());
                    }
                }
                _ => return Err(format!("unexpected light operation at {}", node.label)),
            }
            previous = Some(id);
        }
        if step.is_some() {
            return Err("incomplete light region".into());
        }
        width
            .map(|n| Shape::new(mask, n).map_err(String::from))
            .transpose()
    }
}

/// For callers with dynamic topology. The renderer already has its own
/// cheaper per-device Work cache and invokes compile only on a miss.
#[derive(Default)]
pub struct Cache(BTreeMap<RenderGraph, ExecutionPlan>);
impl Cache {
    pub fn find(&self, graph: &RenderGraph) -> Option<&ExecutionPlan> {
        self.0.get(graph)
    }
    pub fn clear(&mut self) {
        self.0.clear();
    }
    pub fn get(&mut self, graph: RenderGraph) -> Result<(&ExecutionPlan, bool), String> {
        use std::collections::btree_map::Entry;
        match self.0.entry(graph) {
            Entry::Occupied(entry) => Ok((entry.into_mut(), true)),
            Entry::Vacant(entry) => {
                let plan = entry.key().compile(false)?.0;
                Ok((entry.insert(plan), false))
            }
        }
    }
}

#[cfg(all(test, xrg_live))]
mod tests;
