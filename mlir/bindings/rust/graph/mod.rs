//! One Rust description and two schedulers. A node ID names a resource
//! version / completion token; imported resources have no producer this frame.
use crate::{Command, Shape};
use std::{collections::BTreeMap, time::Instant};

pub mod adaptive;
pub mod bloom;
pub mod cost;
pub mod images;
#[cfg(xrg_live)]
mod material;
pub mod naga_ir;
#[cfg(xrg_live)]
mod native;
pub mod pixels;
pub mod shader;
pub mod tiles;
pub mod view;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Backend {
    Rust,
    Mlir,
}

impl Backend {
    pub const fn available(self) -> bool {
        matches!(self, Self::Rust) || cfg!(xrg_live)
    }

    pub fn selected() -> Option<Self> {
        static LIVE: std::sync::OnceLock<Option<Backend>> = std::sync::OnceLock::new();
        *LIVE.get_or_init(|| {
            std::env::var("XRACK_XRG")
                .ok()
                .and_then(|name| Self::parse(&name))
        })
    }
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "live-rust" => Some(Self::Rust),
            "live-mlir" => Some(Self::Mlir),
            _ => None,
        }
    }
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

    pub fn compile(&self, backend: Backend, dump: bool) -> Result<(ExecutionPlan, Timing), String> {
        let start = Instant::now();
        if self.outputs.is_empty() {
            return Err("render graph has no outputs".into());
        }
        let mut timing = Timing::default();
        let plan = match backend {
            Backend::Rust => {
                let plan = self.rust_compile()?;
                timing.optimize_ns = start.elapsed().as_nanos() as u64;
                plan
            }
            #[cfg(xrg_live)]
            Backend::Mlir => native::compile(self, dump, &mut timing)?,
            #[cfg(not(xrg_live))]
            Backend::Mlir => {
                let _ = dump;
                return Err("live MLIR requires --define=xrg_live=true".into());
            }
        };
        timing.total_ns = start.elapsed().as_nanos() as u64;
        Ok((plan, timing))
    }

    fn rust_compile(&self) -> Result<ExecutionPlan, String> {
        let mut seen = vec![false; self.nodes.len()];
        let mut stack = Vec::new();
        let mut order = Vec::new();
        let mut critical = Vec::<u64>::new();
        if self.nodes.iter().any(|n| n.weight != 0) {
            for n in &self.nodes {
                let dep = n
                    .inputs
                    .iter()
                    .map(|id| critical[id.index()])
                    .max()
                    .unwrap_or(0);
                critical.push(dep.saturating_add(u64::from(n.weight)));
            }
        }
        for &output in &self.outputs {
            stack.push((output, false));
            while let Some((id, done)) = stack.pop() {
                if done {
                    order.push(id);
                    continue;
                }
                if std::mem::replace(&mut seen[id.index()], true) {
                    continue;
                }
                stack.push((id, true));
                let inputs = &self.nodes[id.index()].inputs;
                if !critical.is_empty() && inputs.len() > 1 {
                    let mut sorted = inputs.clone();
                    sorted.sort_by_key(|i| std::cmp::Reverse(critical[i.index()]));
                    stack.extend(sorted.into_iter().rev().map(|i| (i, false)));
                } else {
                    stack.extend(inputs.iter().rev().map(|&i| (i, false)));
                }
            }
        }
        order.sort_by_key(|&id| self.nodes[id.index()].op == Op::Raster);
        let mut commands = Vec::new();
        let mut slots = Vec::new();
        if let Some(shape) = self.region(&order)? {
            for id in &order {
                if let Op::Grid(level) = self.nodes[id.index()].op {
                    if level != 0 {
                        commands.push(Command::Copy(level));
                    }
                    commands.push(Command::Compute {
                        level,
                        first: 0,
                        last: shape.bounces,
                        albedo: shape.bounces > 1,
                        finish: true,
                    });
                }
            }
            if shape.mask > 1 {
                commands.push(Command::Copy(0));
            }
            slots.extend((0..shape.bounces - 1).map(|i| (i % 2) as usize));
        }
        Ok(ExecutionPlan {
            filters: self.filter_runs(&order),
            receiver_taps: self.receiver_taps(&order),
            single_shadow: self.single_shadow(&order),
            order,
            commands,
            slots,
        })
    }

    // Rust reference and independent check on the native execution boundary.
    /// Compile the actual dependency chain for a packed Hi-Z pyramid.
    /// All levels escape into visibility testing. Neither the scheduler
    /// nor the lowering may delete the interior results.
    pub fn depth_reductions(
        backend: Backend,
        levels: usize,
        dump: bool,
    ) -> Result<(Vec<usize>, Timing), String> {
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
        let (plan, timing) = graph.compile(backend, dump)?;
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

    fn filter_runs(&self, order: &[Id]) -> Vec<FilterRun> {
        if !order
            .iter()
            .any(|id| matches!(self.nodes[id.index()].op, Op::Filter | Op::DepthInterval))
        {
            return vec![];
        }
        let mut users = vec![0usize; self.nodes.len()];
        for id in order
            .iter()
            .flat_map(|id| &self.nodes[id.index()].inputs)
            .chain(&self.outputs)
        {
            users[id.index()] += 1;
        }
        let mut candidates = Vec::new();
        for (start, &head) in order.iter().enumerate() {
            let op = self.nodes[head.index()].op;
            let limit = match op {
                Op::DepthInterval => 4,
                Op::Filter => 7,
                _ => continue,
            };
            let mut depth = 1;
            for edge in order[start..].windows(2).take(limit - 1) {
                let next = &self.nodes[edge[1].index()];
                if next.op != op
                    || next.inputs != [edge[0]]
                    || (op == Op::Filter && depth > 1 && users[edge[0].index()] != 1)
                {
                    break;
                }
                depth += 1;
            }
            if depth > 1 {
                candidates.push(FilterRun {
                    start,
                    depth,
                    keep_first: users[head.index()] > 1,
                });
            }
        }
        candidates
    }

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
pub struct Cache(BTreeMap<Backend, BTreeMap<RenderGraph, ExecutionPlan>>);
impl Cache {
    pub fn find(&self, graph: &RenderGraph, backend: Backend) -> Option<&ExecutionPlan> {
        self.0.get(&backend)?.get(graph)
    }
    pub fn clear(&mut self) {
        self.0.clear();
    }
    pub fn get(
        &mut self,
        graph: RenderGraph,
        backend: Backend,
    ) -> Result<(&ExecutionPlan, bool), String> {
        use std::collections::btree_map::Entry;
        match self.0.entry(backend).or_default().entry(graph) {
            Entry::Occupied(entry) => Ok((entry.into_mut(), true)),
            Entry::Vacant(entry) => {
                let plan = entry.key().compile(backend, false)?.0;
                Ok((entry.insert(plan), false))
            }
        }
    }
}

#[cfg(test)]
mod tests;
