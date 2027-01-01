//! Link independently authored declarations before liveness and placement.
//! Preserve explicit edges and subresource ranges. Only an explicit export
//! from the outer graph extends a private resource to the end of that graph.
use super::*;

/// Declarations for a prepared producer with a raster suffix inside its
/// parent's render pass. Resource handles remain on the resident owner.
#[derive(Clone)]
pub(crate) struct RecordedRegion {
    pub plan: std::sync::Arc<Plan>,
    pub prepared: usize,
}
impl PartialEq for RecordedRegion {
    fn eq(&self, rhs: &Self) -> bool {
        self.prepared == rhs.prepared && std::sync::Arc::ptr_eq(&self.plan, &rhs.plan)
    }
}
impl Eq for RecordedRegion {}

impl FrameGraph {
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn preserve_aliases(&mut self, plan: &Plan) -> Result<(), String> {
        for pass in &plan.passes {
            // Freeze all physical slot reuses before linking the logical
            // layout into the window. Every old reader must retire first.
            for previous in pass.barriers.iter().filter_map(|b| b.alias) {
                for reader in plan.passes.iter().take_while(|r| r.index != pass.index) {
                    if reader.uses.iter().any(|u| u.resource == previous) {
                        self.depends_on(pass.index, reader.index)?;
                    }
                }
            }
        }
        Ok(())
    }
    pub(crate) fn recorded(&mut self, index: usize) {
        let t = &mut self.tasks[index];
        t.recorded = true;
        t.async_eligible = false;
        t.keep = true;
    }

    /// Import already encoded work in its fixed order. Fold the tail's
    /// buffer bindings into the actual consumer instead of inventing an
    /// additional render pass for every draw.
    pub(crate) fn resident_inputs(
        &mut self,
        regions: &[RecordedRegion],
    ) -> Result<(usize, Vec<usize>, Vec<Use>), String> {
        let mut draw = Vec::new();
        let mut frontier = BTreeSet::new();

        for (index, region) in regions.iter().enumerate() {
            let n = index + 1;
            let plan = &region.plan;
            if region.prepared > plan.passes.len()
                || plan
                    .passes
                    .iter()
                    .any(|v| v.on_compute || !v.discard.is_empty() || !v.resolves.is_empty())
            {
                return Err("invalid resident producer boundary".into());
            }
            let mut ids = BTreeMap::new();
            for r in plan.resources.iter().flatten() {
                if !r.imported
                    || !matches!(
                        r.kind,
                        Kind::Buffer { .. } | Kind::Image { .. } | Kind::Attachment { .. }
                    )
                {
                    return Err("expected resident world resources".into());
                }
                ids.insert(
                    r.id,
                    self.resource(format!("world {n}/{}", r.name), r.kind, true),
                );
            }
            let mut positions = BTreeMap::new();
            for (i, p) in plan.passes.iter().enumerate() {
                let bindings = p
                    .uses
                    .iter()
                    .map(|u| {
                        let id = ids.get(&u.resource).ok_or("missing resident binding")?;
                        Ok(id.at(u.range.clone(), u.access))
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                if i < region.prepared {
                    let pass = self.pass_with_kind(
                        PassKind::Resident,
                        format!("world {n}/{}", p.name),
                        p.pipe,
                        bindings,
                        true,
                    );
                    self.recorded(pass);
                    // Preserve the compiler's actual data and control graph.
                    // Command-buffer order lives on the recording, not as
                    // an extra edge between every pair of adjacent tasks.
                    for input in &p.dependencies {
                        let prior = positions
                            .get(input)
                            .copied()
                            .ok_or("unresolved resident dependency")?;
                        self.depends_on(pass, prior)?;
                        frontier.remove(&prior);
                    }
                    positions.insert(p.index, pass);
                    frontier.insert(pass);
                } else {
                    if p.pipe != Pipe::Graphics {
                        return Err("non-raster world consumer".into());
                    }
                    for u in bindings {
                        if !draw.contains(&u) {
                            draw.push(u);
                        }
                    }
                }
            }
        }
        Ok((self.tasks.len(), frontier.into_iter().collect(), draw))
    }
}

/// A schedule-preserving link between two already compiled regions. All
/// first-region commands must complete in submission order before recording
/// the successor's consumers. The predecessor owns all shared handles.
pub struct Handoff {
    pub plan: Plan,
    borrow: Vec<Option<usize>>,
}
impl Handoff {
    pub fn build(
        before: (&FrameGraph, &Plan),
        after: (&FrameGraph, &Plan),
        bindings: &[(Resource, Resource)],
        retain_outputs: bool,
    ) -> Result<Self, String> {
        let mut joined = before.0.clone();
        let child = joined.link("next", after.0, bindings)?;
        for &id in child.outputs() {
            joined.export(id)?;
            if retain_outputs && !joined.resources[id.0].imported {
                joined.dedicate(id)?;
            }
        }
        let mut plan = joined.compile(false)?;
        if plan
            .passes
            .iter()
            .map(|p| p.index)
            .ne(before.1.passes.iter().map(|p| p.index).chain(
                after
                    .1
                    .passes
                    .iter()
                    .map(|p| before.0.tasks.len() + p.index),
            ))
        {
            return Err("link requires a new command sequence".into());
        }
        for lifetime in before.1.resources.iter().flatten() {
            if plan
                .lifetime(lifetime.id)
                .is_none_or(|v| v.slot != lifetime.slot)
            {
                return Err("link requires moving a live allocation".into());
            }
        }
        if !plan.slots.starts_with(&before.1.slots) {
            return Err("link changes an existing allocation".into());
        }
        let mut borrow = Vec::new();
        let mut used = BTreeSet::new();
        for (local, global) in child.slots(after.1, &plan)?.into_iter().enumerate() {
            if after.1.slots[local] != plan.slots[global] || !used.insert(global) {
                return Err("link changes the binding layout".into());
            }
            borrow.push((global < before.1.slots.len()).then_some(global));
        }
        plan.baseline_bytes = before
            .1
            .allocated_bytes
            .checked_add(after.1.allocated_bytes)
            .ok_or("linked resource budget overflow")?;
        Ok(Self { plan, borrow })
    }

    pub fn previous_slot(&self, slot: usize) -> Option<usize> {
        self.borrow.get(slot).copied().flatten()
    }
}

#[derive(Clone, Debug)]
pub struct LinkedRegion {
    ids: Vec<(Resource, Resource)>,
    tasks: Range<usize>,
    outputs: Vec<Resource>,
}

impl LinkedRegion {
    pub fn resource(&self, local: Resource) -> Result<Resource, String> {
        self.ids
            .get(local.0)
            .filter(|(id, _)| *id == local)
            .map(|(_, id)| *id)
            .ok_or_else(|| "resource does not belong to this region".into())
    }
    pub fn pass(&self, local: usize) -> Result<usize, String> {
        if local >= self.tasks.len() {
            return Err("unknown local pass".into());
        }
        Ok(self.tasks.start + local)
    }
    pub fn local_pass(&self, global: usize) -> Option<usize> {
        self.tasks
            .contains(&global)
            .then(|| global - self.tasks.start)
    }
    pub fn outputs(&self) -> &[Resource] {
        &self.outputs
    }

    /// Map each precompiled slot to its physical slot in a larger plan.
    /// Re-encoding is required if a local slot was split or a pass culled.
    pub fn slots(&self, local: &Plan, global: &Plan) -> Result<Vec<usize>, String> {
        let mut slots = vec![None; local.slots.len()];
        for r in local.resources.iter().flatten() {
            let Some(index) = r.slot else { continue };
            let dst = global
                .lifetime(self.resource(r.id)?)
                .and_then(|l| l.slot)
                .ok_or("local image or buffer no longer live")?;
            if slots[index].replace(dst).is_some_and(|prior| prior != dst) {
                return Err("region placement changed inside a shared slot".into());
            }
        }
        slots
            .into_iter()
            .map(|v| v.ok_or_else(|| "unmapped slot".into()))
            .collect()
    }
}

impl FrameGraph {
    /// Prevent either end of a physical alias. Use for outputs pinned by
    /// retained views or handles that can outlive the current command stream.
    pub fn dedicate(&mut self, id: Resource) -> Result<(), String> {
        let r = self
            .resources
            .get_mut(id.0)
            .filter(|r| r.id == id && !r.imported && r.kind != Kind::Token)
            .ok_or("expected a private allocation")?;
        r.dedicated = true;
        Ok(())
    }

    /// Bind child imports to versions of the same kind in this graph. Other
    /// imports stay external. Child exports become linkable results rather
    /// than roots. Call export on any results which leave the assembled graph.
    pub fn link(
        &mut self,
        scope: &str,
        child: &Self,
        bindings: &[(Resource, Resource)],
    ) -> Result<LinkedRegion, String> {
        if scope.trim().is_empty() {
            return Err("empty region scope".into());
        }
        child.boundaries()?;
        let mut imports = BTreeMap::new();
        let mut destinations = BTreeSet::new();
        for &(local, outer) in bindings {
            let src = child
                .resources
                .get(local.0)
                .filter(|r| r.id == local && r.imported)
                .ok_or("link input must be a declared import")?;
            let dst = self
                .resources
                .get(outer.0)
                .filter(|r| r.id == outer)
                .ok_or("link destination belongs to another graph")?;
            if src.kind != dst.kind
                || dst.sized_binding
                || src.residency == Residency::History && dst.residency != Residency::History
                || imports.insert(local, outer).is_some()
                || !destinations.insert(outer)
            {
                return Err(format!(
                    "incompatible or repeated link {} -> {}",
                    src.name, dst.name
                ));
            }
        }
        let first = self.tasks.len();
        let mut ids = Vec::with_capacity(child.resources.len());
        let mut outputs = Vec::new();
        for r in &child.resources {
            let outer = imports.get(&r.id).copied().unwrap_or_else(|| {
                let id = self.resource(format!("{scope}/{}", r.name), r.kind, r.imported);
                let resource = &mut self.resources[id.0];
                resource.sized_binding = r.sized_binding;
                resource.dedicated = r.dedicated;
                resource.residency = r.residency;
                id
            });
            ids.push((r.id, outer));
            if r.exported {
                outputs.push(outer);
            }
        }
        for task in &child.tasks {
            let index = self.pass_with_kind(
                match task.kind {
                    PassKind::Screen(_) => PassKind::Screen(PassId::at(self.tasks.len())),
                    other => other,
                },
                format!("{scope}/{}", task.name),
                task.pipe,
                task.uses
                    .iter()
                    .map(|u| ids[u.resource.0].1.at(u.range.clone(), u.access)),
                task.keep,
            );
            self.tasks[index].program = task.program.clone();
            self.tasks[index].recorded = task.recorded;
            self.tasks[index].async_eligible = task.async_eligible;
            self.tasks[index].resolves = task
                .resolves
                .iter()
                .map(|(a, b)| (ids[a.0].1, ids[b.0].1))
                .collect();
            self.tasks[index].discard = task.discard.iter().map(|r| ids[r.0].1).collect();
            self.tasks[index]
                .dependencies
                .extend(task.dependencies.iter().map(|&dep| first + dep));
        }
        Ok(LinkedRegion {
            ids,
            tasks: first..self.tasks.len(),
            outputs,
        })
    }
}

#[test]
fn rdg_link_liveness_boundaries_versions_and_retention() -> Result<(), String> {
    let kind = Kind::Buffer { bytes: 64 };
    let mut source = FrameGraph::default();
    let a = source.resource("a", kind, false);
    let b = source.resource("b", kind, false);
    let spare = source.resource("culled", kind, false);
    source.pass(
        "producer",
        Pipe::Compute,
        [a.all(Access::StorageWrite)],
        false,
    );
    source.pass(
        "publish",
        Pipe::Compute,
        [a.all(Access::StorageRead), b.all(Access::StorageWrite)],
        false,
    );
    source.pass(
        "unused",
        Pipe::Compute,
        [spare.all(Access::StorageWrite)],
        false,
    );
    for r in [b, spare] {
        source.export(r)?;
    }
    let mut sink = FrameGraph::default();
    let input = sink.resource("in", kind, true);
    let out = sink.resource("out", kind, false);
    sink.pass(
        "first",
        Pipe::Compute,
        [
            input.at(0..32, Access::StorageRead),
            out.at(0..32, Access::StorageWrite),
        ],
        false,
    );
    sink.pass(
        "second",
        Pipe::Compute,
        [
            input.at(32..64, Access::StorageRead),
            out.at(32..64, Access::StorageWrite),
        ],
        false,
    );
    sink.depends_on(1, 0)?;
    sink.export(out)?;
    let mut all = FrameGraph::default();
    let producer = all.link("p", &source, &[])?;
    let version = producer.resource(b)?;
    assert!(all.link("bad", &sink, &[(out, version)]).is_err());
    assert!(all.link("bad", &sink, &[(input, b)]).is_err());
    assert_eq!(all.tasks.len(), 3);
    let consumer = all.link("q", &sink, &[(input, version)])?;
    assert!(consumer.resource(spare).is_err());
    let end = consumer.resource(out)?;
    all.export(end)?;
    let plan = all.compile(false)?;
    assert_eq!(plan.passes.len(), 4);
    assert!(plan.lifetime(producer.resource(spare)?).is_none());
    assert_eq!(plan.allocated_bytes, 128);
    assert_eq!(consumer.local_pass(consumer.pass(1)?), Some(1));
    assert!(plan.passes[3].dependencies.contains(&consumer.pass(0)?));
    assert!(plan.passes[2].dependencies.contains(&producer.pass(1)?));
    assert_eq!(consumer.slots(&sink.compile(false)?, &plan)?, [0]);
    all.dedicate(end)?;
    assert_eq!(all.compile(false)?.allocated_bytes, 192);
    Ok(())
}
