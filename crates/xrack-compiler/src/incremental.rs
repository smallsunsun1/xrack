//! Share the lowering and optimization policy across preview and AOT.
//! The live compiler moves from the UI thread to its worker. Raw MLIR handles
//! must stay on their originating thread. Only verified bytecode travels.
use super::{CompilerError, frontend_error, ir, mlir};
use std::{
    cell::RefCell,
    collections::{BTreeSet, VecDeque},
    sync::{Arc, Weak},
};

#[derive(Default)]
struct Native {
    lowering: mlir::LoweringCache,
    passes: mlir::ComponentPassCache,
}

thread_local! {
    // Bounded even if a compiler moves away and never returns.
    static LOCAL: RefCell<VecDeque<(Weak<()>,Native)>> = const { RefCell::new(VecDeque::new()) };
}
#[derive(Default)]
pub(super) struct Stages {
    token: Option<Arc<()>>,
    pub(super) lowered: BTreeSet<String>,
    pub(super) passes: BTreeSet<String>,
}

impl Drop for Stages {
    fn drop(&mut self) {
        if self.token.take().is_some() {
            let _ = LOCAL.try_with(|entries| {
                entries
                    .borrow_mut()
                    .retain(|(key, _)| key.strong_count() != 0);
            });
        }
    }
}

impl Stages {
    fn with_native<T>(&self, f: impl FnOnce(&mut Native) -> T) -> T {
        let Some(id) = &self.token else {
            return f(&mut Native::default());
        };
        let key = Arc::downgrade(id);
        // Release the registry borrow before MLIR invokes diagnostics. A
        // nested compiler may use its own session on this thread.
        let mut native = LOCAL.with_borrow_mut(|entries| {
            entries.retain(|(owner, _)| owner.strong_count() != 0);
            entries
                .iter()
                .position(|(owner, _)| owner.ptr_eq(&key))
                .and_then(|i| entries.remove(i))
                .map_or_else(Native::default, |(_, state)| state)
        });
        let result = f(&mut native);
        LOCAL.with_borrow_mut(|entries| {
            entries.push_front((key, native));
            entries.truncate(4);
        });
        result
    }

    pub(super) fn begin(&mut self, optimized: Option<&mut mlir::OptimizationCache>) {
        self.lowered.clear();
        self.passes.clear();
        if let Some(cache) = optimized {
            cache.reset_hit();
            self.token.get_or_insert_with(Arc::default);
        }
    }

    pub(super) fn lower(
        &mut self,
        checked: &ir::CheckedDocument<'_>,
        filename: &str,
    ) -> Result<mlir::Module, CompilerError> {
        if self.token.is_none() {
            return mlir::lower_checked(checked, filename).map_err(|e| frontend_error(filename, e));
        }
        let (raw, reused) = self.with_native(|native| {
            let raw = native.lowering.lower(checked, filename);
            (raw, native.lowering.reused().clone())
        });
        self.lowered = reused;
        raw.map_err(|e| frontend_error(filename, e))
    }

    pub(super) fn optimize(
        &mut self,
        cache: &mut mlir::OptimizationCache,
        module: mlir::Module,
    ) -> Result<mlir::Module, String> {
        let (optimized, reused) = self.with_native(|native| {
            let result = cache.optimize_components(module, &mut native.passes);
            (result, native.passes.reused().clone())
        });
        self.passes = reused;
        optimized
    }
}
