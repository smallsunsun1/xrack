//! Graph-owned outputs. Consume the producing executor when exporting a
//! private resource so that a later encode cannot silently overwrite it.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GraphBudget {
    /// Limit on ordinary slots plus actual native heap requirements.
    /// None uses the compiler's preferred placement.
    pub transient: Option<u64>,
    /// Maximum private compute bytes. Zero keeps work on the primary queue.
    pub compute: u64,
    /// Combined live upload and download bytes, including row alignment.
    pub transfer: Option<u64>,
    /// Combined active resources, compute scratch, uploads and downloads.
    /// Imports and unclaimed blocks in the device pool are excluded.
    pub total: Option<u64>,
}

impl Default for GraphBudget {
    fn default() -> Self {
        Self {
            transient: None,
            compute: u64::MAX,
            transfer: None,
            total: None,
        }
    }
}
impl GraphBudget {
    pub fn with_compute(bytes: u64) -> Self {
        Self {
            compute: bytes,
            ..Self::default()
        }
    }
    pub(super) fn remaining(
        &self,
        upload: u64,
        download: u64,
        compute: u64,
    ) -> Result<Option<u64>, String> {
        let transfer = upload
            .checked_add(download)
            .ok_or("transfer size overflow")?;
        if self.transfer.is_some_and(|cap| transfer > cap) {
            return Err("graph transfer budget exceeded".into());
        }
        if compute > self.compute {
            return Err("graph compute budget exceeded".into());
        }
        let Some(cap) = self.total else {
            return Ok(self.transient);
        };
        let available = cap
            .checked_sub(transfer)
            .and_then(|v| v.checked_sub(compute))
            .ok_or("graph total budget exhausted by transfers and compute")?;
        Ok(Some(self.transient.unwrap_or(u64::MAX).min(available)))
    }
}

/// Active payload for one submission. Native allocations include alignment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GraphAllocation {
    pub transient: u64,
    pub compute: u64,
    pub upload: u64,
    pub download: u64,
}
impl GraphAllocation {
    pub fn total(self) -> u64 {
        self.transient
            .saturating_add(self.compute)
            .saturating_add(self.upload)
            .saturating_add(self.download)
    }
}

#[derive(Default)]
pub struct Extracted {
    buffers: BTreeMap<Resource, wgpu::Buffer>,
    textures: BTreeMap<Resource, wgpu::Texture>,
    pub(super) kinds: BTreeMap<Resource, Kind>,
    pub(super) device: Option<wgpu::Device>,
}
impl Extracted {
    pub fn buffer(&self, id: Resource) -> Option<&wgpu::Buffer> {
        self.buffers.get(&id)
    }
    pub fn texture(&self, id: Resource) -> Option<&wgpu::Texture> {
        self.textures.get(&id)
    }
    pub(super) fn collect(arena: &Arena) -> Self {
        let mut out = Self::default();
        for r in arena
            .plan()
            .resources
            .iter()
            .flatten()
            .filter(|r| r.exported)
        {
            if !r.imported && r.kind != Kind::Token {
                out.kinds.insert(r.id, r.kind);
                out.device.get_or_insert_with(|| arena.device.clone());
            }
            if let Some(buffer) = arena.output_buffer(r.id) {
                out.buffers.insert(r.id, buffer.clone());
            }
            if let Some(texture) = arena.output_texture(r.id) {
                out.textures.insert(r.id, texture.clone());
            }
        }
        out
    }
}

pub struct GraphSubmission {
    pub feedback: crate::specialization::Feedback,
    pub schedule: Option<ScheduleFeedback>,
    pub allocation: GraphAllocation,
    /// Last retired timing for this graph, never a prediction for in-flight work.
    pub previous_sample: Option<QueueSample>,
    /// Timestamp receipt from this exact submission, if it was measured.
    pub timing: Option<QueueTiming>,
    pub index: wgpu::SubmissionIndex,
    pub outputs: Extracted,
    pub readback: Option<Readback>,
    pub transfer_bytes: (u64, u64),
    pub private_bytes: u64,
    pub independent: bool,
    pub heap: HeapReport,
    pub shader_batches: BatchStats,
    pub recording_ranges: usize,
}
impl OverlapArena {
    pub fn allocation(&self) -> GraphAllocation {
        let (upload, download) = self.transfer_storage();
        GraphAllocation {
            transient: self.heap_report().total_bytes,
            compute: self.private_bytes(),
            upload,
            download,
        }
    }
    pub fn submit_managed(&mut self, policy: QueuePolicy) -> Result<wgpu::SubmissionIndex, String> {
        let width = match std::env::var("XRACK_RDG_PARALLEL").as_deref() {
            Ok("0") => None,
            Ok("1") => Some(2),
            _ => adaptive().then_some(0),
        };
        self.submit_registered(policy, width)
    }
    /// Zero learns from CPU recording costs. The cap applies to physical
    /// groups and compute intervals, never raw user callbacks.
    #[cfg(not(target_family = "wasm"))]
    pub fn submit_parallel(
        &mut self,
        policy: QueuePolicy,
        workers: usize,
    ) -> Result<wgpu::SubmissionIndex, String> {
        self.submit_registered(policy, Some(workers))
    }
    pub fn submit_and_extract(mut self, policy: QueuePolicy) -> Result<GraphSubmission, String> {
        let (index, feedback, previous_sample) = self.submit_cached(policy)?;
        Ok(GraphSubmission {
            index,
            feedback,
            schedule: self.schedule_feedback(),
            allocation: self.allocation(),
            previous_sample,
            timing: self.submitted_timing().cloned(),
            outputs: Extracted::collect(self.arena()),
            readback: self.take_readback(),
            transfer_bytes: self.transfer_storage(),
            private_bytes: self.private_bytes(),
            independent: self.used_independent(),
            heap: self.heap_report().clone(),
            shader_batches: self.shader_batches(),
            recording_ranges: self.recording_ranges(),
        })
    }
    pub(super) fn bind_all(&mut self, inputs: &[ImageInput<'_>]) -> Result<(), String> {
        let mut seen = BTreeSet::new();
        for &input in inputs {
            let id = match input {
                ImageInput::Buffer(id, b) => {
                    self.import_buffer(id, b)?;
                    id
                }
                ImageInput::Texture(id, t) => {
                    self.import_texture(id, t)?;
                    id
                }
                ImageInput::Frame(id, frame) => {
                    self.import_frame(id, frame)?;
                    id
                }
            };
            if !seen.insert(id) {
                return Err("duplicate graph input".into());
            }
        }
        for r in self.arena().plan().resources.iter().flatten() {
            if r.imported && r.kind != Kind::Token && !seen.contains(&r.id) {
                return Err(format!("missing graph input {}", r.name));
            }
        }
        Ok(())
    }
}

impl crate::Renderer {
    /// Execute a complete linked graph. All operations, imports and budgets
    /// are checked before a caller-visible upload can reach the queue.
    pub fn submit_graph(
        &self,
        graph: &FrameGraph,
        inputs: &[ImageInput<'_>],
        budget: GraphBudget,
        policy: QueuePolicy,
    ) -> Result<GraphSubmission, String> {
        let mut exec = OverlapArena::compile(&self.compute, graph, budget, Some(policy))?;
        exec.bind_all(inputs)?;
        exec.submit_and_extract(policy)
    }
}
