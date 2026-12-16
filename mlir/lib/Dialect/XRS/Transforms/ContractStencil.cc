#include "mlir/IR/Builders.h"
#include "xrack/Dialect/XRS/IR/XRSDialect.h"
#include "xrack/Dialect/XRS/Transforms/Passes.h"
#include "llvm/ADT/STLExtras.h"
namespace xrs {
using namespace mlir;
namespace {
// Specialize only the closed GI expression. This is not a general-purpose
// fast-math rule: the reference material factor is evaluated before the
// neighbor sum is multiplied and added to the injected irradiance.
struct ContractStencil : PassWrapper<ContractStencil, OperationPass<ModuleOp>> {
  MLIR_DEFINE_EXPLICIT_INTERNAL_INLINE_TYPE_ID(ContractStencil)
  StringRef getArgument() const override { return "xrs-contract-stencil"; }
  void runOnOperation() override {
    OpBuilder builder(&getContext());
    for (auto add :
         llvm::make_early_inc_range(getOperation().getOps<AddOp>())) {
      auto reflect = add.getRhs().getDefiningOp<ReflectOp>();
      if (!reflect || !reflect.getValue().hasOneUse())
        continue;
      auto product = reflect.getArg().getDefiningOp<MulOp>();
      if (!product || !product.getValue().hasOneUse() ||
          !product.getLhs().getDefiningOp<ScaleOp>() ||
          !product.getRhs().getDefiningOp<GatherOp>() ||
          !add.getLhs().getDefiningOp<ColorOp>())
        continue;
      builder.setInsertionPoint(add);
      auto type = add.getValue().getType();
      auto coefficient =
          ReflectOp::create(builder, add.getLoc(), type, product.getLhs());
      auto sum = FmaOp::create(builder, add.getLoc(), type, product.getRhs(),
                               coefficient.getValue(), add.getLhs());
      add.getValue().replaceAllUsesWith(sum.getValue());
      add.erase();
      reflect.erase();
      product.erase();
    }
  }
};
} // namespace

std::unique_ptr<mlir::Pass> createContractStencilPass() {
  return std::make_unique<ContractStencil>();
}
} // namespace xrs
