#include "xrack/Dialect/XRS/IR/XRSDialect.h"
#include "xrack/Dialect/XRS/Transforms/Passes.h"
#include "llvm/ADT/STLExtras.h"

namespace xrs {
using namespace mlir;
namespace {
// Closed set of pure same-coordinate operations. Adding a new texture load
// or storage effect to XRS must never silently make it fusible.
bool pointwise(Operation &op) {
  return isa<DisplayOp, DisplayBloomOp, LutOp, GradeOp, EncodeOp, ColorOp,
             AlphaOp, PackOp, AddOp, MulOp, ScaleOp, ApplyEffectOp,
             HalfColorOp>(op);
}

struct SpecializePixels
    : PassWrapper<SpecializePixels, OperationPass<ModuleOp>> {
  MLIR_DEFINE_EXPLICIT_INTERNAL_INLINE_TYPE_ID(SpecializePixels)
  StringRef getArgument() const override { return "xrs-specialize-pixels"; }

  void runOnOperation() override {
    auto &body = *getOperation().getBody();
    if (body.empty() || !isa<PresentOp>(body.back()))
      return signalPassFailure();
    for (Operation &op : llvm::make_early_inc_range(body)) {
      if (auto choice = dyn_cast<ChooseOp>(op)) {
        choice.getValue().replaceAllUsesWith(
            choice.getEnabled() ? choice.getOn() : choice.getOff());
        choice.erase();
      } else if (auto read = dyn_cast<OffsetOp>(op)) {
        if (!read.getImage().getDefiningOp<MaterializeOp>())
          return signalPassFailure();
        if (!read.getDx() && !read.getDy()) {
          read.getValue().replaceAllUsesWith(read.getImage());
          read.erase();
        }
      } else if (!pointwise(op) &&
                 !isa<SceneOp, BloomOp, FlareOp, BlackOp, MaterializeOp>(op) &&
                 &op != &body.back()) {
        return signalPassFailure();
      }
    }
    // The block is SSA-ordered and every non-terminal op is now known pure.
    // Prune disabled material features before counting users or allocating
    // slots.
    for (Operation &op : llvm::make_early_inc_range(llvm::reverse(body)))
      if (!isa<PresentOp>(op) && op.use_empty())
        op.erase();
  }
};

struct FusePixels : PassWrapper<FusePixels, OperationPass<ModuleOp>> {
  MLIR_DEFINE_EXPLICIT_INTERNAL_INLINE_TYPE_ID(FusePixels)
  StringRef getArgument() const override { return "xrs-fuse-pixels"; }

  void runOnOperation() override {
    for (auto image :
         llvm::make_early_inc_range(getOperation().getOps<MaterializeOp>())) {
      auto pixels = image.getValue();
      if (image.getRequired() || !pixels.hasOneUse())
        continue;
      auto *consumer = *pixels.getUsers().begin();
      if (!pointwise(*consumer) && !isa<PresentOp, MaterializeOp>(consumer))
        continue;
      // A nonzero offset, fanout or explicit boundary must retain its texture.
      // All other users see the exact same full-precision texel via SSA.
      pixels.replaceAllUsesWith(image.getArg());
      image.erase();
    }
  }
};
} // namespace

std::unique_ptr<mlir::Pass> createSpecializePixelsPass() {
  return std::make_unique<SpecializePixels>();
}
std::unique_ptr<mlir::Pass> createFusePixelsPass() {
  return std::make_unique<FusePixels>();
}
} // namespace xrs
