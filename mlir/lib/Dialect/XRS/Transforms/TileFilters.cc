#include "mlir/IR/Builders.h"
#include "xrack/Dialect/XRS/IR/Indexing.h"
#include "xrack/Dialect/XRS/IR/XRSDialect.h"
#include "xrack/Dialect/XRS/Transforms/Passes.h"
#include "llvm/ADT/DenseSet.h"
#include <algorithm>

namespace xrs {
using namespace mlir;
namespace {
struct Filter {
  int stride = 0;
  int taps = 0;
  int lo[2] = {0, 0}, hi[2] = {0, 0};
};

// Each consumer window expands its predecessor in the producer's coordinates.
// Include the entire owned interior for writeback and clamped edge groups.
struct TileFilters : PassWrapper<TileFilters, OperationPass<ModuleOp>> {
  MLIR_DEFINE_EXPLICIT_INTERNAL_INLINE_TYPE_ID(TileFilters)
  StringRef getArgument() const override { return "xrs-tile-filters"; }

  void runOnOperation() override {
    auto root = getOperation();
    auto &body = *root.getBody();
    if (body.empty() || !isa<ImageInOp>(body.front()) ||
        !isa<FilterOp>(body.back()) || !cast<FilterOp>(body.back()).getKeep())
      return signalPassFailure();
    auto input = cast<ImageInOp>(body.front());
    Value image = input.getImage();
    SmallVector<Filter> filters;
    SmallVector<int32_t> taps;
    SmallVector<TapOp> reads;
    llvm::DenseSet<Value> values;
    for (Operation &op : llvm::drop_begin(body)) {
      if (auto tap = dyn_cast<TapOp>(op)) {
        if (tap.getImage() != image)
          return signalPassFailure();
        reads.push_back(tap);
      } else {
        if (!isa<AddOp, MulOp, HighlightOp, GainOp, FilterOp>(op) ||
            !llvm::all_of(op.getOperands(),
                          [&](Value v) { return values.contains(v); }))
          return signalPassFailure();
        if (auto gain = dyn_cast<GainOp>(op);
            gain && gain.getNumerator() > 65536)
          return signalPassFailure();
        if (auto end = dyn_cast<FilterOp>(op)) {
          unsigned stride = end.getStride();
          if (filters.size() >= 7 || reads.empty() ||
              (stride != 1 && stride != 2) ||
              (!filters.empty() && end.getKeep() && &op != &body.back()))
            return signalPassFailure();
          Filter f;
          f.stride = stride;
          f.taps = reads.size();
          for (unsigned axis = 0; axis < 2; axis++) {
            f.hi[axis] = stride - 1;
            for (auto tap : reads) {
              int32_t d = axis ? tap.getDy4() : tap.getDx4();
              if (d < -64 || d > 64)
                return signalPassFailure();
              Axis footprintAxis = footprint(stride, d);
              f.lo[axis] = std::min(f.lo[axis], footprintAxis.low);
              f.hi[axis] = std::max(f.hi[axis], footprintAxis.high());
            }
          }
          filters.push_back(f);
          taps.push_back(f.taps);
          image = end.getImage();
          values.clear();
          reads.clear();
          continue;
        }
      }
      values.insert(op.getResult(0));
    }
    if (filters.size() < 2)
      return signalPassFailure();
    // A tail consisting only of same-coordinate reads can execute in the
    // producer's invocation. Preserve the storage conversion, skip LDS and
    // the barrier. This decision must precede the storage-budget check.
    size_t last = filters.size() - 1;
    while (last > 0) {
      const auto &f = filters[last];
      if (f.stride != 1 || f.lo[0] || f.lo[1] || f.hi[0] || f.hi[1])
        break;
      --last;
    }
    for (auto [x, y] : {std::pair{16, 12}, {16, 8}, {8, 8}, {8, 4}, {4, 4}}) {
      if (unsigned(x * y) > input.getLanes())
        continue;
      SmallVector<int32_t> windows(2 * (filters.size() - 1)),
          pads(windows.size());
      int64_t bytes = 0, dim[2] = {x, y}, pad[2] = {0, 0};
      for (size_t j = filters.size() - 1; j > 0; --j) {
        const auto &f = filters[j];
        for (unsigned a = 0; a < 2; a++) {
          dim[a] = (dim[a] - 1) * f.stride + f.hi[a] - f.lo[a] + 1;
          pad[a] = pad[a] * f.stride - f.lo[a];
          windows[2 * (j - 1) + a] = dim[a];
          pads[2 * (j - 1) + a] = pad[a];
        }
        if (j <= last)
          bytes += 16 * dim[0] * dim[1];
      }
      if (bytes > input.getBytes() || bytes > INT32_MAX)
        continue;
      Builder builder(&getContext());
      root->setAttr("xrs.shared_stages", builder.getI32IntegerAttr(last));
      root->setAttr("xrs.taps", builder.getDenseI32ArrayAttr(taps));
      root->setAttr("xrs.workgroup", builder.getDenseI32ArrayAttr({x, y}));
      root->setAttr("xrs.window", builder.getDenseI32ArrayAttr(windows));
      root->setAttr("xrs.padding", builder.getDenseI32ArrayAttr(pads));
      root->setAttr("xrs.shared_bytes", builder.getI32IntegerAttr(bytes));
      return;
    }
    signalPassFailure();
  }
};
} // namespace
std::unique_ptr<mlir::Pass> createTileFiltersPass() {
  return std::make_unique<TileFilters>();
}
} // namespace xrs
