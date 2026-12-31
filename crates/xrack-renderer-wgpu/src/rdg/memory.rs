//! Keep frame allocations, host bindings and retained history distinct.
//! Sizes of imports describe logical resources. Several views can refer
//! to the same external allocation, so these sizes never inflate a budget.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Residency {
    Transient,
    External,
    FrameInput,
    History,
}

impl FrameGraph {
    /// A cross-frame texture or buffer. Binding a child history to temporary
    /// storage is rejected at link time even if its descriptor is identical.
    pub fn history(&mut self, name: impl Into<String>, kind: Kind) -> Resource {
        let id = self.resource(name, kind, true);
        self.resources[id.0].residency = Residency::History;
        id
    }
    /// Input storage allocated by this frame's producer rather than the
    /// graph arena. Its payload participates in the scene scratch target.
    pub fn frame_input(&mut self, name: impl Into<String>, kind: Kind) -> Resource {
        let id = self.resource(name, kind, true);
        self.resources[id.0].residency = Residency::FrameInput;
        id
    }
}

/// Per-submission ledger. Native heaps use driver requirements. Ordinary
/// resources use declared payload. Transfer bytes measure traffic only.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SceneMemory {
    pub logical_bytes: u64,
    pub image_bytes: u64,
    pub buffer_bytes: u64,
    pub frame_input_bytes: u64,
    pub history_bytes: u64,
    pub external_bytes: u64,
    pub native_payload: u64,
    pub native_separate: u64,
    pub native_bytes: u64,
    pub shared_between_views: u64,
    pub recycled_bytes: u64,
    pub switches: usize,
    pub compute_bytes: u64,
    pub transfer_bytes: u64,
    pub limited: usize,
    pub over_target: u64,
}
impl SceneMemory {
    /// Total charge for mandatory resources, with physical placements
    /// replacing exactly the corresponding ordinary payloads.
    pub fn primary(self) -> u64 {
        self.image_bytes
            .saturating_sub(self.native_payload)
            .saturating_add(self.buffer_bytes)
            .saturating_add(self.frame_input_bytes)
            .saturating_add(self.native_bytes)
    }
    pub fn total(self) -> u64 {
        self.primary().saturating_add(self.compute_bytes)
    }
    pub(super) fn json(self) -> serde_json::Value {
        serde_json::json!({
            "logical_bytes":self.logical_bytes,"image_bytes":self.image_bytes,
            "buffer_bytes":self.buffer_bytes,"frame_input_bytes":self.frame_input_bytes,
            "history_bytes":self.history_bytes,"external_bytes":self.external_bytes,
            "native_payload":self.native_payload,"native_separate":self.native_separate,
            "native_bytes":self.native_bytes,"recycled_bytes":self.recycled_bytes,"shared_between_views":self.shared_between_views,
            "switches":self.switches,"primary_bytes":self.primary(),"compute_bytes":self.compute_bytes,
            "transfer_bytes":self.transfer_bytes,"total_bytes":self.total(),
            "limited":self.limited,"over_target":self.over_target,
        })
    }
    pub(super) fn available(&mut self, budget: GraphBudget) -> (u64, u64) {
        let cap = budget.total.unwrap_or(u64::MAX);
        self.over_target = self
            .primary()
            .saturating_sub(budget.transient.unwrap_or(u64::MAX))
            .max(self.total().saturating_sub(cap));
        let room = if self.over_target == 0 {
            budget
                .compute
                .saturating_sub(self.compute_bytes)
                .min(cap.saturating_sub(self.total()))
        } else {
            0
        };
        (
            room,
            budget
                .transfer
                .unwrap_or(u64::MAX)
                .saturating_sub(self.transfer_bytes),
        )
    }
    pub(super) fn admit(&mut self, budget: GraphBudget, compute: u64, transfer: u64) -> bool {
        let (room, traffic) = self.available(budget);
        if compute > room || transfer > traffic {
            self.limited += 1;
            return false;
        }
        self.compute_bytes += compute;
        self.transfer_bytes += transfer;
        true
    }
}
impl Plan {
    pub fn memory(&self) -> SceneMemory {
        let mut usage = SceneMemory {
            logical_bytes: self.logical_bytes,
            ..Default::default()
        };
        for &kind in &self.slots {
            let count = match kind {
                Kind::Buffer { .. } => &mut usage.buffer_bytes,
                _ => &mut usage.image_bytes,
            };
            *count = count.saturating_add(kind.bytes());
        }
        for r in self.resources.iter().flatten() {
            let count = match r.residency {
                Residency::Transient => continue,
                Residency::External => &mut usage.external_bytes,
                Residency::FrameInput => &mut usage.frame_input_bytes,
                Residency::History => &mut usage.history_bytes,
            };
            *count = count.saturating_add(r.bytes);
        }
        usage
    }
}

#[test]
fn rdg_frame_memory_preserves_history_and_charges_slot_payload_once() -> Result<(), String> {
    let mut g = FrameGraph::default();
    let kind = Kind::Buffer { bytes: 512 };
    let previous = g.history("last frame", kind);
    let params = g.frame_input("view", Kind::Buffer { bytes: 64 });
    let a = g.resource("filter", kind, false);
    let b = g.resource("post", kind, false);
    let ext = g.resource("output", kind, true);
    g.pass(
        "seed",
        Pipe::Compute,
        [
            params.all(Access::Uniform),
            previous.all(Access::StorageRead),
            a.all(Access::StorageWrite),
        ],
        false,
    );
    g.pass(
        "publish",
        Pipe::Copy,
        [a.all(Access::CopySrc), ext.all(Access::CopyDst)],
        true,
    );
    g.pass("post", Pipe::Compute, [b.all(Access::StorageWrite)], false);
    g.pass(
        "retain",
        Pipe::Copy,
        [b.all(Access::CopySrc), previous.all(Access::CopyDst)],
        true,
    );
    let mut root = FrameGraph::default();
    let private = root.resource("private", kind, false);
    assert!(root.link("bad", &g, &[(previous, private)]).is_err());
    let old = root.history("outer history", kind);
    let region = root.link("scene", &g, &[(previous, old)])?;
    let plan = root.compile(false)?;
    assert_eq!(
        plan.lifetime(region.resource(previous)?).unwrap().residency,
        Residency::History
    );
    let mut m = plan.memory();
    assert_eq!(
        (
            m.buffer_bytes,
            m.frame_input_bytes,
            m.history_bytes,
            m.external_bytes
        ),
        (512, 64, 512, 512)
    );
    assert_eq!(m.total(), 576);
    let budget = GraphBudget {
        total: Some(768),
        transfer: Some(192),
        ..Default::default()
    };
    assert!(m.admit(budget, 128, 64));
    assert!(!m.admit(budget, 65, 32));
    assert!(!m.admit(budget, 64, 129));
    assert!(m.admit(budget, 64, 128));
    assert_eq!(m.total(), 768);
    assert_eq!(m.available(budget), (0, 0));
    assert_eq!(m.limited, 2);
    Ok(())
}
