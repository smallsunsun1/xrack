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
      if (head.getPhase() || head.getInputs().size() > 1 ||
          head.getParameter() > 1)
        return signalPassFailure();
      // Parameter 1 is a dyadic min/max interval reduction. Its 8x8
      // workgroup writes every intermediate mip before the local merge.
      // Exported levels and fan-out are therefore legal up to 8 -> 4 -> 2 -> 1.
      bool intervals = head.getParameter() == 1;
      auto current = head;
      unsigned length = 1;
      // Other filters can export only the first and last images.
      while (length < (intervals ? 4u : 7u) &&
             (intervals || length == 1 || current.getToken().hasOneUse())) {
        auto next = dyn_cast_or_null<TaskOp>(current->getNextNode());
        if (!next || next.getKind() != 5 ||
            next.getParameter() != head.getParameter() ||
            next.getInputs().size() != 1 ||
            next.getInputs()[0] != current.getToken())
          break;
        current = next;
        ++length;
      }
      if (length > 1) {
        head->setAttr("xrg.filter_depth", b.getI32IntegerAttr(length));
        if (intervals)
          head->setAttr("xrg.retain_mips", b.getUnitAttr());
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
