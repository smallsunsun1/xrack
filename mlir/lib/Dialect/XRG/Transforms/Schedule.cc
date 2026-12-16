#include "mlir/IR/Builders.h"
#include "xrack/Dialect/XRG/IR/XRGDialect.h"
#include "xrack/Dialect/XRG/Transforms/Passes.h"
#include "llvm/ADT/DenseSet.h"
#include "llvm/ADT/STLExtras.h"
namespace xrg {
using namespace mlir;
namespace {
// Eliminate tasks unreachable from the declared roots, retaining explicit
// effects (feedback, history, readback) through their Rust ordering edges.
// Equal-phase ties follow the input order, matching the production executor.
struct Schedule : PassWrapper<Schedule, OperationPass<ModuleOp>> {
  MLIR_DEFINE_EXPLICIT_INTERNAL_INLINE_TYPE_ID(Schedule)
  StringRef getArgument() const override { return "xrg-schedule"; }
  void runOnOperation() override {
    auto &block = *getOperation().getBody();
    auto outputs = dyn_cast<OutputsOp>(block.back());
    if (!outputs)
      return signalPassFailure();
    SmallVector<std::pair<TaskOp, bool>> stack;
    for (auto root : llvm::reverse(outputs.getRoots()))
      stack.emplace_back(root.getDefiningOp<TaskOp>(), false);
    llvm::DenseSet<Operation *> seen;
    SmallVector<TaskOp> ordered;
    while (!stack.empty()) {
      auto [node, exit] = stack.pop_back_val();
      if (!node)
        return signalPassFailure();
      if (exit) {
        ordered.push_back(node);
        continue;
      }
      if (!seen.insert(node.getOperation()).second)
        continue;
      stack.emplace_back(node, true);
      for (Value value : llvm::reverse(node.getInputs())) {
        auto dep = value.getDefiningOp<TaskOp>();
        if (!dep || dep.getPhase() > node.getPhase())
          return signalPassFailure();
        stack.emplace_back(dep, false);
      }
    }
    SmallVector<TaskOp> dead;
    for (auto task : getOperation().getOps<TaskOp>())
      if (!seen.contains(task.getOperation()))
        dead.push_back(task);
    for (auto task : llvm::reverse(dead))
      task.erase();
    llvm::stable_sort(ordered, [](TaskOp a, TaskOp b) {
      return a.getPhase() < b.getPhase();
    });
    for (auto task : ordered)
      task->moveBefore(outputs);
  }
};
} // namespace

std::unique_ptr<mlir::Pass> createSchedulePass() {
  return std::make_unique<Schedule>();
}
} // namespace xrg
