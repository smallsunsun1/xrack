#include "xrack/Dialect/XRG/Transforms/SpecializeLighting.h"
#include "mlir/IR/Builders.h"
#include "xrack/Dialect/XRG/IR/XRGDialect.h"

namespace xrg {
using namespace mlir;
// Translate the actual scheduled Rust nodes, including the explicit versions
// and indices. This path never calls the fixed-shape generator in xrg-opt.
bool specializeLighting(ModuleOp graph, ModuleOp body) {
  OpBuilder b(body.getContext());
  auto loc = b.getUnknownLoc();
  b.setInsertionPointToStart(body.getBody());
  Value params = InitialOp::create(b, loc, b.getI32Type()).getGrid();
  Value light;
  unsigned level = 0;
  bool grid = false, closed = false;
  for (auto task : graph.getOps<TaskOp>()) {
    unsigned arg = task.getParameter();
    switch (task.getKind()) {
    case 0:
    case 5: // Independent image filter, handled by XRS.
    case 6: // Shadow atlas producer.
    case 7: // Cluster masks.
    case 8: // Forward receiver.
    case 9: // Single directional shadow producer.
      if (light || grid)
        return false;
      if (level)
        closed = true;
      break;
    case 1:
      if (closed || light || grid || arg >= 4)
        return false;
      grid = true;
      level = arg + 1;
      if (arg)
        params = CopyOp::create(b, loc, b.getI32Type(), arg).getGrid();
      break;
    case 2:
      if (!grid || light)
        return false;
      light = InjectOp::create(b, loc, b.getI64Type(), params).getLight();
      break;
    case 3:
      if (!light || arg >= 12)
        return false;
      light = BounceOp::create(b, loc, b.getI64Type(), params, light, arg)
                  .getNext();
      break;
    case 4:
      if (!light)
        return false;
      AccumulateOp::create(b, loc, params, light);
      if (level > 1)
        params = CopyOp::create(b, loc, b.getI32Type(), 0u).getGrid();
      light = {};
      grid = false;
      break;
    default:
      return false;
    }
  }
  if (grid || light)
    return false;
  ExportOp::create(b, loc, params);
  return true;
}
} // namespace xrg
