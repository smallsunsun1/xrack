#include "xrack/Target/Naga/Schedule.h"
#include "mlir/Dialect/Arith/IR/Arith.h"
#include "mlir/Dialect/Func/IR/FuncOps.h"
#include "mlir/Dialect/GPU/IR/GPUDialect.h"
#include "mlir/Dialect/Math/IR/Math.h"
#include "mlir/Dialect/MemRef/IR/MemRef.h"
#include "mlir/Dialect/SCF/IR/SCF.h"
#include "mlir/Dialect/Vector/IR/VectorOps.h"
#include "mlir/IR/Matchers.h"
#include "xrack/Dialect/XRS/IR/XRSDialect.h"
#include "llvm/ADT/DenseMap.h"
#include "llvm/ADT/StringSwitch.h"

namespace xrs {
using namespace mlir;
namespace {
#include "xrack/Target/Naga/Schedule.h.inc"

// Each allocation has a single cooperative writer and becomes immutable
// after its workgroup barrier. Reject writes through aliases, conditional
// fills, non-uniform barriers and premature reads at the target boundary.
struct Encoder {
  explicit Encoder(llvm::SmallVectorImpl<XrsStep> &steps) : out(steps) {}
  llvm::SmallVectorImpl<XrsStep> &out;
  llvm::DenseMap<Value, uint32_t> ids;
  llvm::DenseMap<Value, int64_t> allocations;
  llvm::DenseSet<Value> ready;
  Value written;
  int64_t bytes = 0;
  int64_t lanes;
  int stores = 0;

  void emit(Step tag, uint32_t a = 0, uint32_t b = 0, uint32_t c = 0) {
    out.push_back({uint32_t(tag), {a, b, c}});
  }
  bool constant(Value v, int64_t expected) {
    APInt x;
    return matchPattern(v, m_ConstantInt(&x)) && x.getSExtValue() == expected;
  }
  bool block(Block &body, unsigned depth = 0) {
    if (depth > 2)
      return false;
    for (auto &op : body) {
      if (isa<scf::YieldOp, func::ReturnOp>(op)) {
        if (op.getNumOperands())
          return false;
        continue;
      }
      uint32_t args[3] = {};
      if (op.getNumOperands() > 3 || op.getNumResults() > 1)
        return false;
      for (auto [i, v] : llvm::enumerate(op.getOperands())) {
        auto it = ids.find(v);
        if (it == ids.end())
          return false;
        args[i] = it->second;
      }
      const auto [a, b, c] = args;
      uint32_t id = out.size();
      if (auto loop = dyn_cast<scf::ForOp>(op)) {
        if (depth || written || !constant(loop.getStep(), lanes) ||
            loop.getNumRegionIterArgs())
          return false;
        ids[loop.getInductionVar()] = id;
        emit(Step::For, a, b, c);
        if (!block(*loop.getBody(), depth + 1) || !written ||
            !constant(loop.getUpperBound(), allocations.lookup(written)))
          return false;
        emit(Step::End);
      } else if (auto cond = dyn_cast<scf::IfOp>(op)) {
        if (op.getNumResults() || !cond.getElseRegion().empty())
          return false;
        emit(Step::If, a);
        if (!block(cond.getThenRegion().front(), depth + 1))
          return false;
        emit(Step::End);
      } else if (auto barrier = dyn_cast<gpu::BarrierOp>(op)) {
        if (depth || !written ||
            barrier.getScope() != gpu::BarrierScope::Workgroup ||
            !ready.insert(written).second)
          return false;
        written = {};
        emit(Step::Barrier);
      } else if (auto alloc = dyn_cast<memref::AllocaOp>(op)) {
        auto type = alloc.getType();
        if (depth || type.getRank() != 1 || !type.hasStaticShape() ||
            type.getNumElements() <= 0 ||
            type.getMemorySpace() !=
                gpu::AddressSpaceAttr::get(op.getContext(),
                                           gpu::AddressSpace::Workgroup))
          return false;
        auto vector = dyn_cast<VectorType>(type.getElementType());
        if (!vector || vector.getShape() != ArrayRef<int64_t>{3} ||
            !vector.getElementType().isF32())
          return false;
        allocations[alloc.getResult()] = type.getNumElements();
        bytes += type.getNumElements() * 16;
        emit(Step::Allocate, type.getNumElements());
      } else if (auto write = dyn_cast<memref::StoreOp>(op)) {
        auto loop = dyn_cast<scf::ForOp>(op.getParentOp());
        auto mem = write.getMemref();
        if (!loop || written || ready.contains(mem) ||
            !allocations.contains(mem) || write.getIndices().size() != 1 ||
            write.getIndices()[0] != loop.getInductionVar())
          return false;
        written = mem;
        emit(Step::Write, b, c, a);
      } else if (auto read = dyn_cast<memref::LoadOp>(op)) {
        if (!ready.contains(read.getMemref()) || read.getIndices().size() != 1)
          return false;
        emit(Step::Read, a, b);
      } else if (auto value = dyn_cast<arith::ConstantOp>(op)) {
        if (auto i = dyn_cast<IntegerAttr>(value.getValue()))
          emit(Step::Int, uint32_t(i.getInt()));
        else if (auto f = dyn_cast<FloatAttr>(value.getValue()))
          emit(Step::Float,
               uint32_t(f.getValue().bitcastToAPInt().getZExtValue()));
        else
          return false;
      } else if (auto tid = dyn_cast<gpu::ThreadIdOp>(op))
        emit(Step::Thread, uint32_t(tid.getDimension()));
      else if (auto bid = dyn_cast<gpu::BlockIdOp>(op))
        emit(Step::Group, uint32_t(bid.getDimension()));
      else if (auto gid = dyn_cast<gpu::GlobalIdOp>(op))
        emit(Step::Global, uint32_t(gid.getDimension()));
      else if (isa<arith::AddIOp, arith::AddFOp>(op))
        emit(Step::Add, a, b);
      else if (isa<arith::SubIOp>(op))
        emit(Step::Sub, a, b);
      else if (isa<arith::MulIOp, arith::MulFOp>(op))
        emit(Step::Mul, a, b);
      else if (isa<arith::DivUIOp>(op))
        emit(Step::Div, a, b);
      else if (isa<arith::RemUIOp>(op))
        emit(Step::Rem, a, b);
      else if (isa<arith::MinSIOp>(op))
        emit(Step::Min, a, b);
      else if (isa<arith::MaxSIOp>(op))
        emit(Step::Max, a, b);
      else if (isa<arith::AndIOp>(op))
        emit(Step::And, a, b);
      else if (isa<vector::BroadcastOp>(op))
        emit(Step::Splat, a);
      else if (auto cmp = dyn_cast<arith::CmpIOp>(op)) {
        if (cmp.getPredicate() == arith::CmpIPredicate::slt)
          emit(Step::Less, a, b);
        else if (cmp.getPredicate() == arith::CmpIPredicate::sge)
          emit(Step::Ge, a, b);
        else
          return false;
      } else if (auto call = dyn_cast<func::CallOp>(op)) {
        StringRef name = call.getCallee();
        if (name == "xrs_width" || name == "xrs_height")
          emit(Step::Extent, name == "xrs_height");
        else {
          auto tag = llvm::StringSwitch<std::optional<Step>>(name)
                         .Case("xrs_a", Step::Producer)
                         .Case("xrs_store_half", Step::StoreHalf)
                         .Case("xrs_read_half", Step::ReadHalf)
                         .Case("highlight", Step::Highlight)
                         .Case("xrs_mix", Step::Mix)
                         .Case("xrs_save_mid", Step::SaveMid)
                         .Case("xrs_save_end", Step::SaveEnd)
                         .Default(std::nullopt);
          if (!tag)
            return false;
          if (*tag == Step::SaveEnd) {
            if (depth != 1 || written || ready.size() != allocations.size())
              return false;
            ++stores;
          }
          emit(*tag, a, b, c);
        }
      } else
        return false;
      if (op.getNumResults())
        ids[op.getResult(0)] = id;
    }
    return true;
  }
};
} // namespace

bool encodeWorkgroup(ModuleOp module, llvm::SmallVectorImpl<XrsStep> &steps) {
  auto f = module.lookupSymbol<func::FuncOp>("xrs_fused");
  if (!f || !f.getBody().hasOneBlock())
    return false;
  auto shape =
      module->getAttrOfType<DenseI32ArrayAttr>("xrs.workgroup").asArrayRef();
  Encoder e{steps};
  e.lanes = shape[0] * shape[1];
  return e.block(f.getBody().front()) && e.stores == 1 && !e.written &&
         e.ready.size() == e.allocations.size() &&
         e.bytes ==
             module->getAttrOfType<IntegerAttr>("xrs.shared_bytes").getInt();
}

// Windows carry data-dependent branches and ordered local updates. Decode
// these separately from the barrier and workgroup-memory protocol above.
bool encodeWindow(ModuleOp module, llvm::SmallVectorImpl<XrsStep> &steps) {
  auto fn = module.lookupSymbol<func::FuncOp>("xrs_window");
  if (!fn || !fn.getBody().hasOneBlock())
    return false;
  llvm::DenseMap<Value, uint32_t> ids;
  auto emit = [&](Step tag, uint32_t a = 0, uint32_t b = 0, uint32_t c = 0) {
    steps.push_back({uint32_t(tag), {a, b, c}});
  };
  if (auto guard = module->getAttrOfType<DenseI32ArrayAttr>("xrs.interior")) {
    auto values = guard.asArrayRef();
    if (values.size() != 3)
      return false;
    emit(Step::Interior, values[0], values[1], values[2]);
  }
  auto walk = [&](auto &&self, Block &body, unsigned depth) -> bool {
    if (depth > 16)
      return false;
    for (Operation &op : body) {
      if (steps.size() > 65520 || op.getNumOperands() > 8 ||
          op.getNumResults() > 1)
        return false;
      SmallVector<uint32_t, 8> refs;
      for (auto v : op.getOperands()) {
        auto ref = ids.find(v);
        if (ref == ids.end())
          return false;
        refs.push_back(ref->second);
      }
      if (isa<scf::YieldOp, func::ReturnOp>(op)) {
        if (!refs.empty())
          return false;
        continue;
      }
      if (auto loop = dyn_cast<scf::ForOp>(op)) {
        if (loop.getNumRegionIterArgs())
          return false;
        ids[loop.getInductionVar()] = steps.size();
        emit(Step::For, refs[0], refs[1], refs[2]);
        if (!self(self, *loop.getBody(), depth + 1))
          return false;
        emit(Step::End);
      } else if (auto branch = dyn_cast<scf::IfOp>(op)) {
        if (branch.getNumResults())
          return false;
        emit(Step::If, refs[0]);
        if (!self(self, branch.getThenRegion().front(), depth + 1))
          return false;
        if (!branch.getElseRegion().empty()) {
          emit(Step::Else);
          if (!self(self, branch.getElseRegion().front(), depth + 1))
            return false;
        }
        emit(Step::End);
      } else if (isa<arith::TruncIOp>(op)) {
        ids[op.getResult(0)] = refs[0];
        continue;
      } else if (auto c = dyn_cast<arith::ConstantIntOp>(op)) {
        emit(Step::Int, uint32_t(c.value()));
      } else if (auto input = dyn_cast<CaptureOp>(op)) {
        emit(Step::Capture, input.getSlot());
      } else if (auto local = dyn_cast<LocalF32Op>(op)) {
        emit(Step::Capture, local.getSlot());
      } else if (isa<arith::SelectOp>(op)) {
        emit(Step::Choose, refs[0], refs[1], refs[2]);
      } else if (isa<ReadValueOp>(op)) {
        emit(Step::Load, refs[0]);
      } else if (isa<AssignOp>(op)) {
        emit(Step::Store, refs[0], refs[1]);
      } else if (auto value = dyn_cast<EvalOp>(op)) {
        for (auto id : refs)
          emit(Step::Argument, id);
        emit(Step::Eval, value.getRecipe(), refs.size());
      } else if (isa<math::AbsIOp>(op)) {
        emit(Step::AbsIndex, refs[0]);
      } else
        return false;
      if (op.getNumResults())
        ids[op.getResult(0)] = steps.size() - 1;
    }
    return true;
  };
  return walk(walk, fn.getBody().front(), 0);
}

} // namespace xrs
