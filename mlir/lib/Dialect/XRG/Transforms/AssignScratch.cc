#include "mlir/IR/Builders.h"
#include "xrack/Dialect/XRG/IR/XRGDialect.h"
#include "xrack/Dialect/XRG/Transforms/Passes.h"
#include "llvm/ADT/DenseMap.h"
namespace xrg {
using namespace mlir;
namespace {
// Physical RGB slots for the fused shader lowering. The injection remains
// live to the final subtraction and history escapes the region, so neither
// can alias a temporary. A stencil's input and output overlap at its dispatch.
struct AssignScratch : PassWrapper<AssignScratch, OperationPass<ModuleOp>> {
  MLIR_DEFINE_EXPLICIT_INTERNAL_INLINE_TYPE_ID(AssignScratch)
  StringRef getArgument() const override { return "xrg-assign-scratch"; }
  void runOnOperation() override {
    llvm::DenseMap<Operation *, unsigned> ordinal;
    unsigned id = 0;
    for (auto &op : getOperation().getBody()->getOperations())
      ordinal[&op] = id++;
    SmallVector<unsigned> lastUse;
    Builder b(&getContext());
    for (auto op : getOperation().getOps<BounceOp>()) {
      unsigned start = ordinal[op], end = start;
      for (auto *user : op.getNext().getUsers())
        end = std::max(end, ordinal[user]);
      unsigned slot = 0;
      while (slot < lastUse.size() && lastUse[slot] >= start)
        ++slot;
      if (slot == lastUse.size())
        lastUse.push_back(end);
      else
        lastUse[slot] = end;
      op->setAttr("xrg.rgb_slot", b.getI32IntegerAttr(slot));
      op->setAttr("xrg.last_use", b.getI32IntegerAttr(end));
    }
  }
};
} // namespace

std::unique_ptr<mlir::Pass> createAssignScratchPass() {
  return std::make_unique<AssignScratch>();
}
} // namespace xrg
