#include "mlir/IR/Builders.h"
#include "xrack/Dialect/XRG/IR/XRGDialect.h"
#include "xrack/Dialect/XRG/Transforms/Passes.h"
#include "llvm/ADT/DenseMap.h"
#include "llvm/ADT/DenseSet.h"
#include "llvm/ADT/STLExtras.h"
#include <algorithm>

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
    // Task weights are relative costs on dependency tokens. Issue
    // the longest producer chain first so an independent raster pass can
    // cover a dependent compute dispatch. Never mutate operand order.
    llvm::DenseMap<Operation *, uint64_t> critical;
    auto tasks = getOperation().getOps<TaskOp>();
    if (llvm::any_of(tasks, [](TaskOp t) { return t.getWeight() != 0; })) {
      for (auto task : tasks) {
        uint64_t longest = 0;
        for (Value v : task.getInputs()) {
          auto dep = v.getDefiningOp<TaskOp>();
          if (!dep || !critical.contains(dep.getOperation()))
            return signalPassFailure();
          longest = std::max(longest, critical.lookup(dep.getOperation()));
        }
        critical[task.getOperation()] = longest + task.getWeight();
      }
    }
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
      size_t first = stack.size();
      for (Value value : llvm::reverse(node.getInputs())) {
        auto dep = value.getDefiningOp<TaskOp>();
        if (!dep || dep.getPhase() > node.getPhase())
          return signalPassFailure();
        stack.emplace_back(dep, false);
      }
      if (!critical.empty() && stack.size() > first + 1) {
        std::stable_sort(stack.begin() + first, stack.end(),
                         [&](auto a, auto b) {
                           return critical.lookup(a.first.getOperation()) <
                                  critical.lookup(b.first.getOperation());
                         });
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
