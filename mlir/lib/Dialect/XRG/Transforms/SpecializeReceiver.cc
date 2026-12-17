#include "mlir/IR/Builders.h"
#include "xrack/Dialect/XRG/IR/XRGDialect.h"
#include "xrack/Dialect/XRG/Transforms/Passes.h"

namespace xrg {
using namespace mlir;
namespace {
// A single-word fragment iterator and fixed PCF taps are legal only if
// BOTH producers feed this receiver. Ignore unrelated or pruned branches.
struct SpecializeReceiver
    : PassWrapper<SpecializeReceiver, OperationPass<ModuleOp>> {
  MLIR_DEFINE_EXPLICIT_INTERNAL_INLINE_TYPE_ID(SpecializeReceiver)
  StringRef getArgument() const override { return "xrg-specialize-receiver"; }
  void runOnOperation() override {
    TaskOp receiver;
    for (auto task : getOperation().getOps<TaskOp>()) {
      task->removeAttr("xrg.receiver_taps");
      task->removeAttr("xrg.single_shadow");
      if (task.getKind() != 8)
        continue;
      if (receiver || task.getPhase() != 1)
        return;
      receiver = task;
    }
    if (!receiver)
      return;
    TaskOp atlas, clusters;
    for (auto v : receiver.getInputs()) {
      auto producer = v.getDefiningOp<TaskOp>();
      if (!producer || producer.getPhase())
        return;
      switch (producer.getKind()) {
      case 6:
      case 9: // One directional projector, pending physical allocation.
        if (atlas)
          return;
        atlas = producer;
        break;
      case 7:
        if (clusters)
          return;
        clusters = producer;
        break;
      case 0:
        break;
      default:
        return;
      }
    }
    if (!atlas || !clusters || clusters.getParameter() <= 16 ||
        clusters.getParameter() > 128 ||
        (clusters.getParameter() > 32 && atlas.getKind() != 9))
      return;
    unsigned taps = atlas.getParameter();
    if (taps != 4 && taps != 8 && taps != 16)
      return;
    Builder builder(&getContext());
    receiver->setAttr("xrg.receiver_taps", builder.getI32IntegerAttr(taps));
    // The receiver can use a comparison sampler directly and omit cube,
    // cascade and packed-tile branches. Only a single live consumer has
    // this contract. The runtime must also certify the realized tile.
    if (atlas.getKind() == 9 && atlas.getToken().hasOneUse() &&
        clusters.getToken().hasOneUse())
      receiver->setAttr("xrg.single_shadow", builder.getUnitAttr());
  }
};
} // namespace
std::unique_ptr<mlir::Pass> createSpecializeReceiverPass() {
  return std::make_unique<SpecializeReceiver>();
}
} // namespace xrg
