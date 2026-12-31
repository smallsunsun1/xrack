//! Device-independent pass dependencies and the shared wgpu submission boundary.
//! A graph contains logical dependencies only. Plans never own device handles.
use ::wgpu::{CommandBuffer, Queue};
use std::{collections::BTreeMap, fmt::Debug, sync::OnceLock};

/// A reusable logical dependency graph keyed by pass identity.
#[derive(Debug)]
pub struct PassGraph<K> {
    inputs: BTreeMap<K, Vec<K>>,
}
impl<K> Default for PassGraph<K> {
    fn default() -> Self {
        Self {
            inputs: BTreeMap::new(),
        }
    }
}
impl<K: Copy + Ord + Debug> PassGraph<K> {
    /// The order of inputs breaks ties between independent passes.
    pub fn add(&mut self, node: K, deps: &[K]) {
        self.inputs.insert(node, deps.to_vec());
    }
    /// Compile only the producers of requested outputs. Reuse a completed
    /// producer across branches and reject a backwards pass boundary.
    pub fn order(&self, outputs: &[K], phase: impl Fn(K) -> u8) -> Result<Vec<K>, String> {
        let mut result = Vec::new();
        let mut marks = BTreeMap::new();
        let mut stack = Vec::new();
        for &root in outputs {
            stack.push((root, false));
            while let Some((node, finish)) = stack.pop() {
                if finish {
                    marks.insert(node, true);
                    result.push(node);
                    continue;
                }
                match marks.get(&node) {
                    Some(true) => continue,
                    Some(false) => return Err(format!("render graph cycle at {node:?}")),
                    None => {}
                }
                let deps = self
                    .inputs
                    .get(&node)
                    .ok_or_else(|| format!("missing render pass {node:?}"))?;
                marks.insert(node, false);
                stack.push((node, true));
                for &dep in deps.iter().rev() {
                    if phase(dep) > phase(node) {
                        return Err(format!("stage order violation {dep:?} -> {node:?}"));
                    }
                    stack.push((dep, false));
                }
            }
        }
        result.sort_by_key(|&k| phase(k));
        Ok(result)
    }
}

/// Logical producers and consumers of a submission. Vacant stages have
/// no command buffer. They still impose ordering on their dependencies.
#[repr(usize)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    /// Image uploads.
    Upload,
    /// Rounded mask atlas.
    Rounded,
    /// Source image for a retained opacity layer.
    OpacitySource,
    /// Composited opacity atlas.
    Opacity,
    /// Native 3D, custom and compute work.
    Scene,
    /// Image coverage mask.
    Coverage,
    /// Painter, text and 2D compositing.
    Canvas,
    /// Surface transfer or copy.
    Transfer,
    /// Offscreen result readback.
    Readback,
}
const COUNT: usize = Stage::Readback as usize + 1;
const STAGES: [Stage; COUNT] = {
    use Stage::*;
    [
        Upload,
        Rounded,
        OpacitySource,
        Opacity,
        Scene,
        Coverage,
        Canvas,
        Transfer,
        Readback,
    ]
};
thread_local! {
    static SUBMISSIONS: std::cell::Cell<[u64;COUNT]> = const { std::cell::Cell::new([0;COUNT]) };
}
impl Stage {
    /// Work estimate shared by the live compiler and the offline table exporter.
    pub const fn weight(self, mask: u16) -> u32 {
        if mask & (1 << self as usize) == 0 {
            return 0;
        }
        match self {
            Self::Coverage => 12,
            Self::Scene => 6,
            Self::Canvas => 4,
            _ => 1,
        }
    }
    /// Logical dependencies, including stages that can be empty on this frame.
    pub const fn inputs(self) -> &'static [Self] {
        use Stage::*;
        match self {
            Upload => &[],
            Rounded | Coverage => &[Upload],
            OpacitySource => &[Rounded],
            Opacity => &[OpacitySource],
            Scene => &[Upload, Opacity],
            Canvas => &[Scene, Coverage],
            Transfer => &[Canvas],
            Readback => &[Transfer],
        }
    }
    /// Number of submitted command buffers for this stage on the calling thread.
    pub fn submissions(self) -> u64 {
        SUBMISSIONS.with(|c| c.get()[self as usize])
    }
}
fn schedule() -> &'static [Stage] {
    use Stage::*;
    static ORDER: OnceLock<Vec<Stage>> = OnceLock::new();
    ORDER.get_or_init(|| {
        let mut graph = PassGraph::default();
        for stage in STAGES {
            graph.add(stage, stage.inputs());
        }
        match graph.order(&[Readback], |_| 0) {
            Ok(plan) => plan,
            Err(e) => unreachable!("invalid static submission graph: {e}"),
        }
    })
}
/// A checked order for an entire submission. Even stages without a
/// command buffer carry transitive hazards across the graph.
#[derive(Debug, Clone)]
pub struct SubmissionOrder(Vec<Stage>);
impl SubmissionOrder {
    /// Reject duplicates, dropped stages and all dependency inversions.
    pub fn checked(stages: Vec<Stage>) -> Result<Self, String> {
        if stages.len() != COUNT {
            return Err("incomplete submission schedule".into());
        }
        let mut seen = [false; COUNT];
        for stage in &stages {
            if seen[*stage as usize] || stage.inputs().iter().any(|v| !seen[*v as usize]) {
                return Err(format!("invalid ordering of {stage:?}"));
            }
            seen[*stage as usize] = true;
        }
        Ok(Self(stages))
    }
    /// Return the verified dependency order, including empty stages.
    pub fn stages(&self) -> &[Stage] {
        &self.0
    }
}
/// Fixed storage avoids a heap allocation on every UI frame. Stages may
/// flush separately at read-after-write boundaries, preserving queue order.
#[derive(Debug, Default)]
pub struct Submission {
    stages: [Option<CommandBuffer>; COUNT],
    // Allocate extra storage only for stages split by native commands or
    // parallel recording. The stage itself always holds the final buffer.
    prefix: Option<Box<[Vec<CommandBuffer>; COUNT]>>,
}
impl Submission {
    /// Attach at most one command buffer to this logical stage.
    pub fn set(mut self, stage: Stage, buffer: Option<CommandBuffer>) -> Self {
        let slot = &mut self.stages[stage as usize];
        assert!(slot.is_none(), "duplicate command buffer for {stage:?}");
        *slot = buffer;
        self
    }
    /// Keep an interrupted pass and its native command buffer immediately
    /// before the rest of the stage, including under a reordered schedule.
    pub fn with_prefix(mut self, stage: Stage, prefix: Option<Box<[CommandBuffer; 2]>>) -> Self {
        if let Some(commands) = prefix {
            let i = stage as usize;
            let chunks = self.prefix.get_or_insert_with(Default::default);
            assert!(chunks[i].is_empty() && self.stages[i].is_some());
            let slice: Box<[CommandBuffer]> = commands;
            chunks[i] = slice.into_vec();
        }
        self
    }

    /// Append an ordered series to one stage. No worker submits directly.
    /// Native prefix commands stay ahead of every following range.
    pub fn append(mut self, stage: Stage, mut commands: Vec<CommandBuffer>) -> Self {
        let Some(last) = commands.pop() else {
            return self;
        };
        let i = stage as usize;
        let prior = self.stages[i].replace(last);
        if prior.is_some() || !commands.is_empty() {
            let entries = self.prefix.get_or_insert_with(Default::default);
            entries[i].extend(prior);
            entries[i].append(&mut commands);
        }
        self
    }

    /// Submit the populated stages to one queue in dependency order.
    pub fn submit(self, queue: &Queue) {
        self.submit_indexed(queue);
    }
    /// Return the fence for these commands without an extra queue submission.
    pub fn submit_indexed(self, queue: &Queue) -> ::wgpu::SubmissionIndex {
        self.submit_planned(queue, None)
    }
    /// Occupied stages in this batch, excluding previous submissions.
    pub fn mask(&self) -> u16 {
        self.stages
            .iter()
            .enumerate()
            .fold(0, |bits, (i, b)| bits | (u16::from(b.is_some()) << i))
    }
    /// Execute an independently verified schedule, preserving queue fences.
    pub fn submit_planned(
        self,
        queue: &Queue,
        plan: Option<&SubmissionOrder>,
    ) -> ::wgpu::SubmissionIndex {
        queue.submit(self.ordered(plan))
    }

    /// Submit a native presentation encoder after all writes to the
    /// drawable, including optional transfer and profiling buffers.
    #[doc(hidden)]
    pub fn submit_with_tail(self, queue: &Queue, tail: [Option<CommandBuffer>; 2]) {
        self.submit_planned_with_tail(queue, None, tail);
    }
    #[doc(hidden)]
    pub fn submit_planned_with_tail(
        self,
        queue: &Queue,
        plan: Option<&SubmissionOrder>,
        tail: [Option<CommandBuffer>; 2],
    ) {
        queue.submit(self.ordered(plan).chain(tail.into_iter().flatten()));
    }

    fn ordered(self, plan: Option<&SubmissionOrder>) -> impl Iterator<Item = CommandBuffer> {
        self.command_stream(plan).map(|(_, buffer)| buffer)
    }

    /// Retain stage identities when the renderer inserts a queue fork
    /// between two command buffers of one stage. Native prefixes precede
    /// the stage's own commands in both submission paths.
    #[doc(hidden)]
    pub fn command_stream(
        mut self,
        plan: Option<&SubmissionOrder>,
    ) -> impl Iterator<Item = (Stage, CommandBuffer)> {
        let order = plan.map_or_else(|| schedule(), SubmissionOrder::stages);
        order
            .iter()
            .filter_map(move |&stage| {
                let buffer = self.stages[stage as usize].take()?;
                let prefix = self
                    .prefix
                    .as_mut()
                    .map(|v| std::mem::take(&mut v[stage as usize]));
                SUBMISSIONS.with(|c| {
                    let mut counts = c.get();
                    counts[stage as usize] = counts[stage as usize].saturating_add(1);
                    c.set(counts);
                });
                Some(
                    prefix
                        .into_iter()
                        .flatten()
                        .chain(std::iter::once(buffer))
                        .map(move |b| (stage, b)),
                )
            })
            .flatten()
    }
    /// Flush a single producer that must complete before later commands.
    pub fn one(queue: &Queue, stage: Stage, buffer: Option<CommandBuffer>) {
        Self::default().set(stage, buffer).submit(queue);
    }
}
/// Inspect the device-independent command order, including optional stages.
pub fn submission_order() -> &'static [Stage] {
    schedule()
}

/// Postorder traversal for dense resource indices. Back edges are retained
/// for SCC detection by capture graphs with previous-frame feedback.
/// All indices yielded by the callback must be smaller than len.
pub fn postorder(len: usize, dependency: impl Fn(usize, usize) -> Option<usize>) -> Vec<usize> {
    let mut order = Vec::with_capacity(len);
    let mut visited = vec![false; len];
    let mut stack = Vec::new();
    for root in 0..len {
        if visited[root] {
            continue;
        }
        visited[root] = true;
        stack.push((root, 0));
        while let Some((stage, next)) = stack.last_mut() {
            if let Some(dependency) = dependency(*stage, *next) {
                *next += 1;
                if !visited[dependency] {
                    visited[dependency] = true;
                    stack.push((dependency, 0));
                }
            } else {
                order.push(*stage);
                stack.pop();
            }
        }
    }
    order
}
