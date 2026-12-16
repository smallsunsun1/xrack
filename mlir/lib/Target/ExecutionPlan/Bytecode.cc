#include "xrack/Target/ExecutionPlan/Bytecode.h"
#include "xrack/Dialect/XRG/IR/XRGDialect.h"

namespace xrg {
using namespace mlir;
// Bytecode shared with bindings/rust/lib.rs. Validate that SSA versions still
// describe the live physical buffer at each use and that the exit observes grid
// zero.
LogicalResult lowerRegion(ModuleOp module, Code &out) {
  Value params, light;
  unsigned level = 0, index = 0;
  bool exited = false, cached = false;
  for (Operation &op : module.getBody()->getOperations()) {
    bool join = op.hasAttr("xrg.continue");
    bool material = op.hasAttr("xrg.albedo");
    if (material && !isa<InjectOp, BounceOp, FinishOp>(op))
      return op.emitError("invalid albedo cache use");
    if (exited || (join && !isa<BounceOp, AccumulateOp, FinishOp>(op)))
      return op.emitError("illegal continuation or operation after export");
    if (auto input = dyn_cast<InitialOp>(op)) {
      if (params)
        return op.emitError("duplicate initial state");
      params = input.getGrid();
    } else if (auto copy = dyn_cast<CopyOp>(op)) {
      if (!params || light || copy.getLevel() >= 4)
        return op.emitError("invalid parameter change");
      level = copy.getLevel();
      params = copy.getGrid();
      out.push_back(level);
    } else if (!params || op.getNumOperands() == 0 ||
               op.getOperand(0) != params) {
      return op.emitError("stale or missing grid version");
    } else if (auto inject = dyn_cast<InjectOp>(op)) {
      if (light)
        return op.emitError("overlapping writes to scratch");
      light = inject.getLight();
      index = 0;
      cached = material;
      out.push_back((cached ? 64 : 0) | 4);
    } else if (isa<BounceOp, FinishOp>(op)) {
      auto bounce = dyn_cast<BounceOp>(op);
      unsigned iteration =
          bounce ? bounce.getIndex() : cast<FinishOp>(op).getIndex();
      if (op.getOperand(1) != light || iteration != index || index >= 12 ||
          material != cached)
        return op.emitError("invalid diffusion dependency");
      light = bounce ? Value(bounce.getNext()) : Value();
      out.push_back((join ? 128 : 0) | (cached ? 64 : 0) | (bounce ? 0 : 32) |
                    (6 + index++));
    } else if (auto acc = dyn_cast<AccumulateOp>(op)) {
      if (acc.getLight() != light || !index)
        return op.emitError("missing diffusion");
      out.push_back((join ? 128 : 0) | 5);
      light = {};
    } else if (isa<ExportOp>(op) && !light && level == 0) {
      exited = true;
    } else {
      return op.emitError("unknown operation or dirty exit");
    }
  }
  return success(exited);
}
} // namespace xrg
