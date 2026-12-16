#include "RewriteUtils.h"
#include "mlir/IR/PatternMatch.h"
#include "xrack/Dialect/XR/IR/XrackDialect.h"
#include "xrack/Dialect/XR/Transforms/Passes.h"
#include "llvm/ADT/STLExtras.h"

namespace xrack::dialect {
#define GEN_PASS_DEF_XRSIMPLIFYVISUALS
#define GEN_PASS_DEF_XRSPECIALIZEHIDDENVISUALS
#include "xrack/Dialect/XR/Transforms/Passes.h.inc"

using namespace ::mlir;

namespace {
struct SimplifyVisuals : impl::XrSimplifyVisualsBase<SimplifyVisuals> {
  void runOnOperation() override {
    bool changed = false;
    getOperation()->walk([&](AnimateOp animation) {
      auto enabled = animation.getEnabled();
      if (enabled && isBoolLiteral(enabled, false)) {
        animation.erase();
        changed = true;
        return;
      }
      if (enabled && isBoolLiteral(enabled, true)) {
        animation.getEnabledMutable().clear();
        changed = true;
      }
      if (!animation.getEnabled() && isIntLiteral(animation.getInput(), 0) &&
          (!animation.getDelayAttr() ||
           animation.getDelayAttr().getInt() == 0)) {
        animation.erase();
        changed = true;
      }
    });
    getOperation()->walk([&](ShowIfOp guard) {
      // Keep the element and its event path. A false guard also preserves its
      // hidden slot, so only erase a sole guard known to be true.
      if (isBoolLiteral(guard.getInput(), true) &&
          llvm::hasSingleElement(guard->getBlock()->getOps<ShowIfOp>())) {
        guard.erase();
        changed = true;
      }
    });
    if (!changed)
      markAllAnalysesPreserved();
  }
};

struct SpecializeHiddenVisuals
    : impl::XrSpecializeHiddenVisualsBase<SpecializeHiddenVisuals> {
  void runOnOperation() override {
    auto name = StringAttr::get(&getContext(), "xr.static_hidden");
    auto marker = StringAttr::get(&getContext(), "true");
    bool changed = false;
    getOperation()->walk([&](ShowIfOp guard) {
      auto previous = guard->getDiscardableAttr(name);
      auto *block = guard->getBlock();
      bool hidden = isBoolLiteral(guard.getInput(), false) &&
                    llvm::hasSingleElement(block->getOps<ShowIfOp>()) &&
                    block->getOps<RepeatOp>().empty();
      if (hidden && previous != marker) {
        guard->setDiscardableAttr(name, marker);
        changed = true;
      } else if (!hidden && previous) {
        guard->removeDiscardableAttr(name);
        changed = true;
      }
    });
    if (!changed)
      markAllAnalysesPreserved();
  }
};
} // namespace
} // namespace xrack::dialect
