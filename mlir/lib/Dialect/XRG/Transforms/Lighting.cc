#include "mlir/IR/Builders.h"
#include "xrack/Dialect/XRG/IR/XRGDialect.h"
#include "xrack/Dialect/XRG/Transforms/Passes.h"
#include "llvm/ADT/STLExtras.h"
namespace xrg {
using namespace mlir;
namespace {
// Only this closed region owns the grid uniform. A copy creates a complete
// version; unlike a transfer to an externally visible buffer it can die.
struct RemoveOverwrites
    : PassWrapper<RemoveOverwrites, OperationPass<ModuleOp>> {
  MLIR_DEFINE_EXPLICIT_INTERNAL_INLINE_TYPE_ID(RemoveOverwrites)
  StringRef getArgument() const override { return "xrg-remove-overwrites"; }
  void runOnOperation() override {
    for (auto op : llvm::make_early_inc_range(getOperation().getOps<CopyOp>()))
      if (op.getGrid().use_empty())
        op.erase();
  }
};

// Encode dispatches together only for the known ping-pong chain. No shader
// fusion: inject, every propagation and history accumulation are still issued.
struct MergeCompute : PassWrapper<MergeCompute, OperationPass<ModuleOp>> {
  MLIR_DEFINE_EXPLICIT_INTERNAL_INLINE_TYPE_ID(MergeCompute)
  StringRef getArgument() const override { return "xrg-merge-compute"; }
  void runOnOperation() override {
    for (Operation &op : getOperation().getBody()->getOperations()) {
      if (!isa<BounceOp, AccumulateOp, FinishOp>(op))
        continue;
      auto *producer = op.getOperand(1).getDefiningOp();
      if (producer && producer == op.getPrevNode() &&
          isa<InjectOp, BounceOp>(producer) &&
          producer->getOperand(0) == op.getOperand(0))
        op.setAttr("xrg.continue", UnitAttr::get(&getContext()));
    }
  }
};

// Only the last six-neighbor step can be fused: accumulation reads exactly
// its own cell. An intermediate bounce needs workgroup-external neighbors.
struct FuseHistory : PassWrapper<FuseHistory, OperationPass<ModuleOp>> {
  MLIR_DEFINE_EXPLICIT_INTERNAL_INLINE_TYPE_ID(FuseHistory)
  StringRef getArgument() const override { return "xrg-fuse-history"; }
  void runOnOperation() override {
    OpBuilder builder(&getContext());
    for (auto store :
         llvm::make_early_inc_range(getOperation().getOps<AccumulateOp>())) {
      auto producer = store.getLight().getDefiningOp<BounceOp>();
      if (!producer || !producer.getNext().hasOneUse() ||
          producer.getGrid() != store.getGrid() ||
          producer->getNextNode() != store)
        continue;
      builder.setInsertionPoint(store);
      auto finish =
          FinishOp::create(builder, store.getLoc(), store.getGrid(),
                           producer.getLight(), producer.getIndexAttr());
      for (StringRef attr : {"xrg.continue", "xrg.albedo"})
        if (auto value = producer->getAttr(attr))
          finish->setAttr(attr, value);
      store.erase();
      producer.erase();
    }
  }
};

// The material term depends only on this grid's origin, spacing and the
// immutable blocker list. Materialize once per injection (never across grids).
struct HoistAlbedo : PassWrapper<HoistAlbedo, OperationPass<ModuleOp>> {
  MLIR_DEFINE_EXPLICIT_INTERNAL_INLINE_TYPE_ID(HoistAlbedo)
  StringRef getArgument() const override { return "xrg-hoist-albedo"; }
  void runOnOperation() override {
    for (auto inject : getOperation().getOps<InjectOp>()) {
      SmallVector<Operation *> chain{inject.getOperation()};
      Operation *prev = inject.getOperation();
      for (auto *p = prev->getNextNode(); p; p = p->getNextNode()) {
        if (!isa<BounceOp, FinishOp>(p) ||
            p->getOperand(0) != inject.getGrid() ||
            p->getOperand(1).getDefiningOp() != prev)
          break;
        chain.push_back(p);
        prev = p;
        if (isa<FinishOp>(p))
          break;
      }
      if (chain.size() < 3)
        continue;
      for (auto *p : chain)
        p->setAttr("xrg.albedo", UnitAttr::get(&getContext()));
    }
  }
};
} // namespace

std::unique_ptr<mlir::Pass> createRemoveOverwritesPass() {
  return std::make_unique<RemoveOverwrites>();
}

std::unique_ptr<mlir::Pass> createMergeComputePass() {
  return std::make_unique<MergeCompute>();
}

std::unique_ptr<mlir::Pass> createFuseHistoryPass() {
  return std::make_unique<FuseHistory>();
}

std::unique_ptr<mlir::Pass> createHoistAlbedoPass() {
  return std::make_unique<HoistAlbedo>();
}
} // namespace xrg
