//! Reuse only the component-local prefix of the XR pass pipeline.
//!
//! All keys are taken *after* resource embedding. Record declarations are
//! shared inputs to record projection and enum dispatch. The remaining
//! passes see every component in source order, including unchanged bodies.
use super::{Module, OperationKind, OperationRef, Pipeline, ffi};
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

#[derive(Default)]
pub struct ComponentPassCache {
    previous: Option<Snapshot>,
    reused: BTreeSet<String>,
}

struct Snapshot {
    records: Vec<Vec<u8>>,
    bodies: super::CheckedBodies,
    prefix: Module,
}

impl ComponentPassCache {
    pub fn reused(&self) -> &BTreeSet<String> {
        &self.reused
    }

    pub(super) fn reset(&mut self) {
        self.reused.clear();
    }

    pub(super) fn optimize(&mut self, mut module: Module) -> Result<Module, String> {
        // Only internal lowered modules use these snapshots. Discarding the
        // cache is always safe, including at a context generation boundary.
        let Some(bodies) = module.lowered.take() else {
            self.previous = None;
            return module.run_pipeline(false, None);
        };
        if module._retained_bytecode.is_some()
            || module
                .operations()
                .filter(|op| op.kind() == OperationKind::Component)
                .take(2)
                .count()
                < 2
            || module.operations().any(|op| {
                !matches!(
                    op.kind(),
                    OperationKind::Component
                        | OperationKind::RecordDecl
                        | OperationKind::Font
                        | OperationKind::TranslationCatalog
                )
            })
        {
            self.previous = None;
            return module.run_pipeline(false, None);
        }
        module.verify()?;
        let records = module
            .operations()
            .filter(|op| op.kind() == OperationKind::RecordDecl)
            .map(OperationRef::definition_bytes)
            .collect::<Vec<_>>();
        let previous = self.previous.as_ref().filter(|old| {
            Rc::ptr_eq(&old.prefix.context, &module.context) && old.records == records
        });
        let candidates = previous
            .into_iter()
            .flat_map(|old| old.prefix.operations())
            .filter(|op| op.kind() == OperationKind::Component)
            .filter_map(|op| Some((op.attribute("sym_name")?, op)))
            .collect::<BTreeMap<_, _>>();

        let mut hits = Vec::new();
        for (index, component) in module.operations().enumerate() {
            if component.kind() != OperationKind::Component {
                continue;
            }
            let name = component.attr("sym_name")?;
            if let Some(current) = bodies.get(name)
                && previous
                    .and_then(|old| old.bodies.get(name))
                    .is_some_and(|old| old.same_analysis(current))
                && let Some(&op) = candidates.get(name)
            {
                hits.push((index, component.raw, op));
            }
        }

        // The component has no SSA results and owns all nested values. The
        // fresh module is consumed by this call and has no other live borrows.
        // Do not hold any pointer to a surviving operation across the passes.
        for (_, raw, _) in &hits {
            unsafe {
                ffi::mlirOperationRemoveFromParent(*raw);
                ffi::mlirOperationDestroy(*raw);
            }
        }
        module.run_passes(Pipeline::Components, false, None)?;
        if !hits.is_empty() {
            let (_, block) = module.builder_handles();
            let mut cursor = 0;
            // Insert clones in a single forward walk. The saved operations
            // are from a distinct, still-live module in this same context.
            unsafe {
                let mut reference = ffi::mlirBlockGetFirstOperation(block);
                for &(index, _, op) in &hits {
                    while cursor < index {
                        if reference.ptr.is_null() {
                            return Err("XR component prefix changed top-level order".into());
                        }
                        reference = ffi::mlirOperationGetNextInBlock(reference);
                        cursor += 1;
                    }
                    ffi::mlirBlockInsertOwnedOperationBefore(
                        block,
                        reference,
                        ffi::mlirOperationClone(op.raw),
                    );
                    cursor += 1;
                }
            }
        }
        let prefix = module.copy_raw();
        module.run_passes(Pipeline::Planning, false, None)?;
        let result = module.finish_pipeline()?;
        self.reused = hits
            .iter()
            .filter_map(|(_, _, op)| op.attribute("sym_name").map(str::to_owned))
            .collect();
        self.previous = Some(Snapshot {
            records,
            bodies,
            prefix,
        });
        Ok(result)
    }
}
