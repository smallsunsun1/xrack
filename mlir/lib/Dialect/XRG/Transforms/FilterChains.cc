#include "mlir/IR/Builders.h"
#include "xrack/Dialect/XRG/IR/XRGDialect.h"
#include "xrack/Dialect/XRG/Transforms/Passes.h"

namespace xrg {
using namespace mlir;
namespace {
// Kind 5 promises a side-effect-free filter of one immutable image. An
// imported image has no producer. Run after scheduling and dead task removal.
// A candidate is a maximum prefix, not a commitment to fuse it: XRS and the
// device still decide the legal tile size and shared-memory budget.
struct FilterChains : PassWrapper<FilterChains, OperationPass<ModuleOp>> {
  MLIR_DEFINE_EXPLICIT_INTERNAL_INLINE_TYPE_ID(FilterChains)
  StringRef getArgument() const override { return "xrg-filter-chains"; }
  void runOnOperation() override {
    Builder b(&getContext());
    for (auto head : getOperation().getOps<TaskOp>()) {
      if (head.getKind() != 5)
        continue;
      if (head.getPhase() || head.getInputs().size() > 1)
        return signalPassFailure();
      auto current = head;
      unsigned length = 1;
      // Only the first image can be exported alongside the final result.
      // Every other intermediate must be private, including graph exits.
      while (length < 7 && (length == 1 || current.getToken().hasOneUse())) {
        auto next = dyn_cast_or_null<TaskOp>(current->getNextNode());
        if (!next || next.getKind() != 5 || next.getInputs().size() != 1 ||
            next.getInputs()[0] != current.getToken())
          break;
        current = next;
        ++length;
      }
      if (length > 1) {
        head->setAttr("xrg.filter_depth", b.getI32IntegerAttr(length));
        head->setAttr("xrg.keep_first",
                      b.getBoolAttr(!head.getToken().hasOneUse()));
      }
    }
  }
};
} // namespace

std::unique_ptr<mlir::Pass> createFilterChainsPass() {
  return std::make_unique<FilterChains>();
}
} // namespace xrg
