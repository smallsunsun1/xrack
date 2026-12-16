#include "mlir/Dialect/Arith/IR/Arith.h"
#include "mlir/Dialect/Func/IR/FuncOps.h"
#include "mlir/Dialect/GPU/IR/GPUDialect.h"
#include "mlir/Dialect/MemRef/IR/MemRef.h"
#include "mlir/Dialect/SCF/IR/SCF.h"
#include "mlir/Dialect/Vector/IR/VectorOps.h"
#include "mlir/Pass/PassManager.h"
#include "mlir/Transforms/Passes.h"
#include "xrack/Dialect/XRS/IR/Indexing.h"
#include "xrack/Dialect/XRS/IR/XRSDialect.h"
#include "xrack/Target/Naga/Schedule.h"
#include "llvm/ADT/DenseMap.h"
#include "llvm/ADT/SmallVector.h"

namespace xrs {
using namespace mlir;
namespace {
using Point = std::array<Value, 2>;
struct Stage {
  SmallVector<Operation *> expr;
  FilterOp filter;
  int stride = 1;
  int scale = 1;
  int w = 0, h = 0, px = 0, py = 0;
  Value cache;
};

struct Kernel {
  OpBuilder b;
  Location loc;
  Type rgb;
  SmallVector<Stage, 3> stages;

  explicit Kernel(ModuleOp m)
      : b(m.getContext()), loc(m.getLoc()),
        rgb(VectorType::get({3}, b.getF32Type())) {}
  Value index(int v) { return arith::ConstantIndexOp::create(b, loc, v); }
  Value number(float v) {
    return arith::ConstantOp::create(b, loc, b.getF32FloatAttr(v));
  }
  Value add(Value x, Value y) { return arith::AddIOp::create(b, loc, x, y); }
  Value sub(Value x, Value y) { return arith::SubIOp::create(b, loc, x, y); }
  Value mul(Value x, int n) {
    return n == 1 ? x : arith::MulIOp::create(b, loc, x, index(n)).getResult();
  }
  Value less(Value x, Value y) {
    return arith::CmpIOp::create(b, loc, arith::CmpIPredicate::slt, x, y);
  }
  Value both(Value x, Value y) { return arith::AndIOp::create(b, loc, x, y); }
  Value call(StringRef name, Type type, ValueRange args) {
    return func::CallOp::create(b, loc, name, TypeRange{type}, args)
        .getResult(0);
  }
  void store(StringRef name, Point p, Value color) {
    func::CallOp::create(b, loc, name, TypeRange{},
                         ValueRange{p[0], p[1], color});
  }
  Value mix(Value x, Value y, int f) {
    return call("xrs_mix", rgb, {x, y, number(f * 0.25f)});
  }
  Value clamp(Value v, Value extent) {
    auto low = arith::MaxSIOp::create(b, loc, v, index(0));
    return arith::MinSIOp::create(b, loc, low, sub(extent, index(1)));
  }
  // Point is local to this output window, before applying the input stride.
  // Deduplicate shared reads only within an immutable post-barrier phase.
  Value evaluate(unsigned j, Point point, Value direct = {}) {
    if (j == 0)
      return call("xrs_a", rgb, point);
    auto &input = stages[j - 1];
    auto &stage = stages[j];
    Value base = add(mul(mul(point[1], stage.stride), input.w),
                     mul(point[0], stage.stride));
    DenseMap<Value, Value> values;
    DenseMap<int, Value> reads;
    for (auto *op : stage.expr) {
      Value v;
      if (auto tap = dyn_cast<TapOp>(op)) {
        if (direct) {
          if (stage.stride != 1 || tap.getDx4() != 0 || tap.getDy4() != 0)
            return {};
          values[op->getResult(0)] = direct;
          continue;
        }
        auto x = footprint(stage.stride, tap.getDx4());
        auto y = footprint(stage.stride, tap.getDy4());
        auto load = [&](int u, int t) {
          int offset = (t + input.py) * input.w + u + input.px;
          auto &cached = reads[offset];
          if (!cached)
            cached = memref::LoadOp::create(
                b, loc, input.cache, ValueRange{add(base, index(offset))});
          return cached;
        };
        auto row = [&](int t) {
          Value a = load(x.low, t);
          return x.fraction ? mix(a, load(x.high(), t), x.fraction) : a;
        };
        v = row(y.low);
        if (y.fraction)
          v = mix(v, row(y.high()), y.fraction);
        if (x.fraction || y.fraction)
          v = call("xrs_read_half", rgb, v);
      } else {
        auto arg = [&](unsigned k) { return values.lookup(op->getOperand(k)); };
        if (auto gain = dyn_cast<GainOp>(op)) {
          Value scale = vector::BroadcastOp::create(
              b, loc, rgb, number(gain.getNumerator() / 256.0f));
          v = arith::MulFOp::create(b, loc, arg(0), scale);
        } else if (isa<HighlightOp>(op))
          v = call("highlight", rgb, arg(0));
        else if (isa<AddOp>(op))
          v = arith::AddFOp::create(b, loc, arg(0), arg(1));
        else if (isa<MulOp>(op))
          v = arith::MulFOp::create(b, loc, arg(0), arg(1));
        else
          return {};
      }
      values[op->getResult(0)] = v;
    }
    return values.lookup(stage.filter.getColor());
  }

  LogicalResult run(ModuleOp m) {
    auto attr = [&](StringRef key) {
      return m->getAttrOfType<DenseI32ArrayAttr>(key).asArrayRef();
    };
    auto group = attr("xrs.workgroup"), sizes = attr("xrs.window"),
         pads = attr("xrs.padding");
    Stage temp;
    for (auto &op : *m.getBody()) {
      if (isa<ImageInOp>(op))
        continue;
      if (auto f = dyn_cast<FilterOp>(op)) {
        temp.filter = f;
        temp.stride = f.getStride();
        stages.push_back(std::move(temp));
        temp = Stage{};
      } else
        temp.expr.push_back(&op);
    }
    if (stages.size() < 2 || sizes.size() != 2 * (stages.size() - 1) ||
        pads.size() != sizes.size())
      return failure();
    auto space = gpu::AddressSpaceAttr::get(m.getContext(),
                                            gpu::AddressSpace::Workgroup);
    b.setInsertionPointToEnd(m.getBody());
    Type i = b.getIndexType();
    auto decl = [&](StringRef name, TypeRange args, TypeRange results) {
      auto f =
          func::FuncOp::create(b, loc, name, b.getFunctionType(args, results));
      f.setPrivate();
    };
    decl("xrs_a", {i, i}, {rgb});
    decl("xrs_width", {}, {i});
    decl("xrs_height", {}, {i});
    decl("xrs_store_half", {rgb}, {rgb});
    decl("xrs_read_half", {rgb}, {rgb});
    decl("xrs_mix", {rgb, rgb, b.getF32Type()}, {rgb});
    decl("highlight", {rgb}, {rgb});
    decl("xrs_save_mid", {i, i, rgb}, {});
    decl("xrs_save_end", {i, i, rgb}, {});
    auto f =
        func::FuncOp::create(b, loc, "xrs_fused", b.getFunctionType({}, {}));
    b.setInsertionPointToStart(f.addEntryBlock());
    size_t last = m->getAttrOfType<IntegerAttr>("xrs.shared_stages").getInt();
    if (last >= stages.size())
      return failure();
    for (size_t j = stages.size() - 1; j > 0; --j) {
      auto &s = stages[j - 1];
      s.scale = stages[j].stride * stages[j].scale;
      s.w = sizes[2 * (j - 1)];
      s.h = sizes[2 * (j - 1) + 1];
      s.px = pads[2 * (j - 1)];
      s.py = pads[2 * (j - 1) + 1];
      if (j > last)
        continue;
      auto mem = MemRefType::get({int64_t(s.w) * s.h}, rgb,
                                 MemRefLayoutAttrInterface{}, space);
      s.cache = memref::AllocaOp::create(b, loc, mem);
    }
    // Check each coordinate separately. A linearized address inside the
    // allocation could still silently wrap to a different row. Clamping a
    // partial group can only shrink these intervals toward the interior.
    stages.back().w = group[0];
    stages.back().h = group[1];
    for (unsigned j = 1; j < stages.size(); ++j) {
      const auto &src = stages[j - 1], &dst = stages[j];
      for (auto *op : dst.expr) {
        auto tap = dyn_cast<TapOp>(op);
        if (!tap)
          continue;
        for (int axis = 0; axis < 2; ++axis) {
          int begin = -(axis ? dst.py : dst.px);
          int end = begin + (axis ? dst.h : dst.w) - 1;
          int pad = axis ? src.py : src.px;
          auto bounds =
              footprint(dst.stride, axis ? tap.getDy4() : tap.getDx4());
          if (begin * dst.stride + pad + bounds.low < 0 ||
              end * dst.stride + pad + bounds.high() >= (axis ? src.h : src.w))
            return op->emitOpError("shared tap leaves the producer tile");
        }
      }
    }
    Point local, block, gid;
    for (unsigned a = 0; a < 2; ++a) {
      auto axis = a ? gpu::Dimension::y : gpu::Dimension::x;
      local[a] = gpu::ThreadIdOp::create(b, loc, axis);
      block[a] = gpu::BlockIdOp::create(b, loc, axis);
      gid[a] = gpu::GlobalIdOp::create(b, loc, axis);
    }
    Value lane = add(mul(local[1], group[0]), local[0]);
    Point out{call("xrs_width", i, {}), call("xrs_height", i, {})};
    for (unsigned j = 0; j < last; ++j) {
      auto &s = stages[j];
      Point origin, extent;
      for (unsigned a = 0; a < 2; ++a) {
        origin[a] = mul(block[a], group[a] * s.scale);
        extent[a] = mul(out[a], s.scale);
      }
      auto loop = scf::ForOp::create(b, loc, lane, index(s.w * s.h),
                                     index(group[0] * group[1]));
      b.setInsertionPointToStart(loop.getBody());
      Value n = loop.getInductionVar(), pitch = index(s.w);
      Point delta{sub(arith::RemUIOp::create(b, loc, n, pitch), index(s.px)),
                  sub(arith::DivUIOp::create(b, loc, n, pitch), index(s.py))};
      Point at, point;
      for (unsigned a = 0; a < 2; ++a) {
        at[a] = add(origin[a], delta[a]);
        point[a] = clamp(at[a], extent[a]);
        if (j)
          point[a] = sub(point[a], origin[a]);
      }
      Value v = evaluate(j, point);
      if (!v)
        return failure();
      memref::StoreOp::create(b, loc, call("xrs_store_half", rgb, v), s.cache,
                              ValueRange{n});
      if (s.filter.getKeep()) {
        auto owner = [&](unsigned a) {
          Value nonnegative = arith::CmpIOp::create(
              b, loc, arith::CmpIPredicate::sge, delta[a], index(0));
          return both(nonnegative,
                      both(less(delta[a], index(group[a] * s.scale)),
                           less(at[a], extent[a])));
        };
        auto guard = scf::IfOp::create(b, loc, both(owner(0), owner(1)), false);
        b.setInsertionPointToStart(&guard.getThenRegion().front());
        store("xrs_save_mid", at, v);
      }
      b.setInsertionPointAfter(loop);
      gpu::BarrierOp::create(b, loc, gpu::AddressSpace::Workgroup);
    }
    auto guard = scf::IfOp::create(
        b, loc, both(less(gid[0], out[0]), less(gid[1], out[1])), false);
    b.setInsertionPointToStart(&guard.getThenRegion().front());
    Value value = evaluate(last, last == 0 ? gid : local);
    for (size_t j = last + 1; j < stages.size(); ++j) {
      if (!value)
        return failure();
      if (stages[j - 1].filter.getKeep())
        store("xrs_save_mid", gid, value);
      value = evaluate(j, local, call("xrs_store_half", rgb, value));
    }
    if (!value)
      return failure();
    store("xrs_save_end", gid, value);
    b.setInsertionPointAfter(guard);
    func::ReturnOp::create(b, loc);
    return success();
  }
};

struct Workgroup : PassWrapper<Workgroup, OperationPass<ModuleOp>> {
  MLIR_DEFINE_EXPLICIT_INTERNAL_INLINE_TYPE_ID(Workgroup)
  StringRef getArgument() const override { return "xrs-lower-workgroup"; }
  void getDependentDialects(DialectRegistry &registry) const override {
    registry.insert<arith::ArithDialect, func::FuncDialect, scf::SCFDialect,
                    gpu::GPUDialect, memref::MemRefDialect,
                    vector::VectorDialect>();
  }
  void runOnOperation() override {
    if (failed(Kernel(getOperation()).run(getOperation())))
      signalPassFailure();
  }
};
} // namespace
bool lowerWorkgroup(ModuleOp module) {
  PassManager manager(module.getContext());
  manager.enableVerifier(true);
  manager.addPass(std::make_unique<Workgroup>());
  manager.addPass(createCSEPass());
  return succeeded(manager.run(module));
}
} // namespace xrs
