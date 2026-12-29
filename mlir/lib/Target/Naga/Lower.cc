#include "mlir/CAPI/IR.h"
#include "mlir/Dialect/Arith/IR/Arith.h"
#include "mlir/Dialect/Func/IR/FuncOps.h"
#include "mlir/Dialect/Math/IR/Math.h"
#include "mlir/IR/Builders.h"
#include "mlir/IR/IRMapping.h"
#include "mlir/IR/Verifier.h"
#include "mlir/Pass/PassManager.h"
#include "mlir/Transforms/Passes.h"
#include "xrack-c/Render.h"
#include "xrack/Dialect/XRS/IR/XRSDialect.h"
#include "xrack/Pass/RenderPipelines.h"
#include "xrack/Target/Naga/Instructions.h"
#include "xrack/Target/Naga/Schedule.h"
#include "llvm/ADT/DenseMap.h"
#include <bit>
#include <chrono>
#include <cmath>

namespace {
using namespace mlir;
using namespace xrs;
using Code = llvm::SmallVector<XrsInstruction, 64>;

// Convert typed scalar declarations to real functions and block arguments.
// Never reassociate floating point operations or propagate fast-math flags.
bool lowerFunctions(ModuleOp root) {
  auto *ctx = root.getContext();
  ctx->getOrLoadDialect<arith::ArithDialect>();
  ctx->getOrLoadDialect<math::MathDialect>();
  ctx->getOrLoadDialect<func::FuncDialect>();
  OpBuilder builder(ctx);
  for (auto entry : llvm::make_early_inc_range(root.getOps<ModuleOp>())) {
    auto name = entry->getAttrOfType<StringAttr>("xrs.function");
    if (!name || entry.getBody()->empty() ||
        !isa<SurfaceOp>(entry.getBody()->back()))
      return false;
    auto signature = dyn_cast<SignatureOp>(entry.getBody()->front());
    if (!signature || name.getValue().empty() || signature.getArity() > 32)
      return false;
    unsigned arity = signature.getArity();
    builder.setInsertionPoint(entry);
    SmallVector<Type> args(arity, builder.getF32Type());
    auto fn = func::FuncOp::create(
        builder, entry.getLoc(), name.getValue(),
        builder.getFunctionType(args, {builder.getF32Type()}));
    auto *body = fn.addEntryBlock();
    builder.setInsertionPointToStart(body);
    IRMapping values;
    for (Operation &op : llvm::drop_begin(*entry.getBody())) {
      auto loc = op.getLoc();
      for (Value v : op.getOperands())
        if (!values.contains(v))
          return false;
      auto at = [&](unsigned i) { return values.lookup(op.getOperand(i)); };
      Value value;
      if (auto input = dyn_cast<ParameterOp>(op)) {
        if (input.getIndex() >= arity)
          return false;
        value = body->getArgument(input.getIndex());
      } else if (auto literal = dyn_cast<FloatOp>(op)) {
        auto x = std::bit_cast<float>(uint32_t(literal.getBits()));
        if (!std::isfinite(x))
          return false;
        value =
            arith::ConstantOp::create(builder, loc, builder.getF32FloatAttr(x))
                .getResult();
      } else if (isa<FaddOp>(op))
        value = arith::AddFOp::create(builder, loc, at(0), at(1)).getResult();
      else if (isa<FsubOp>(op))
        value = arith::SubFOp::create(builder, loc, at(0), at(1)).getResult();
      else if (isa<FmulOp>(op))
        value = arith::MulFOp::create(builder, loc, at(0), at(1)).getResult();
      else if (isa<FdivOp>(op))
        value = arith::DivFOp::create(builder, loc, at(0), at(1)).getResult();
      else if (isa<FmaxOp>(op))
        value =
            arith::MaxNumFOp::create(builder, loc, at(0), at(1)).getResult();
      else if (isa<FminOp>(op))
        value =
            arith::MinNumFOp::create(builder, loc, at(0), at(1)).getResult();
      else if (isa<FpowOp>(op))
        value = math::PowFOp::create(builder, loc, at(0), at(1)).getResult();
      else if (isa<FabsOp>(op))
        value = math::AbsFOp::create(builder, loc, at(0)).getResult();
      else if (isa<FnegOp>(op))
        value = arith::NegFOp::create(builder, loc, at(0)).getResult();
      else if (isa<FsqrtOp>(op))
        value = math::SqrtOp::create(builder, loc, at(0)).getResult();
      else if (isa<SurfaceOp>(op)) {
        if (&op != &entry.getBody()->back())
          return false;
        func::ReturnOp::create(builder, loc, ValueRange{at(0)});
        continue;
      } else
        return false;
      values.map(op.getResult(0), value);
    }
    entry.erase();
  }
  return succeeded(verify(root));
}

bool exportBlock(Block &body, Code &code) {
  llvm::DenseMap<Value, uint32_t> ids;
  for (Value arg : body.getArguments())
    ids.try_emplace(arg, ids.size());
  for (Operation &op : body) {
    if (isa<ImageInOp, func::FuncOp>(op))
      continue;
    if (auto tap = dyn_cast<TapOp>(op)) {
      code.push_back({XRS_TAP, tap.getDx4(), tap.getDy4(), 0});
    } else {
      for (Value v : op.getOperands())
        if (!ids.contains(v))
          return false;
      auto id = [&](unsigned i) { return ids.lookup(op.getOperand(i)); };
      if (auto f = dyn_cast<FilterOp>(op)) {
        code.push_back(
            {XRS_FILTER, id(0), f.getStride(), uint32_t(f.getKeep())});
        ids.clear();
        continue;
      }
      if (isa<func::ReturnOp>(op)) {
        if (op.getNumOperands() != 1)
          return false;
        code.push_back({XRS_RETURN, id(0), 0, 0});
        continue;
      }
      if (auto c = dyn_cast<arith::ConstantOp>(op)) {
        auto x = dyn_cast<FloatAttr>(c.getValue());
        if (!x || !x.getType().isF32())
          return false;
        code.push_back({XRS_CONSTANT,
                        uint32_t(x.getValue().bitcastToAPInt().getZExtValue()),
                        0, 0});
      } else if (isa<math::SqrtOp>(op))
        code.push_back({XRS_SQRT, id(0), 0, 0});
      else if (isa<math::AbsFOp>(op))
        code.push_back({XRS_ABS, id(0), 0, 0});
      else if (isa<arith::NegFOp>(op))
        code.push_back({XRS_NEG, id(0), 0, 0});
      else if (isa<HighlightOp>(op))
        code.push_back({XRS_HIGHLIGHT, id(0), 0, 0});
      else if (auto gain = dyn_cast<GainOp>(op))
        code.push_back({XRS_GAIN, id(0), gain.getNumerator(), 0});
      else {
        XrsOpcode kind;
        if (isa<arith::AddFOp, AddOp>(op))
          kind = XRS_ADD;
        else if (isa<arith::MulFOp, MulOp>(op))
          kind = XRS_MUL;
        else if (isa<arith::SubFOp>(op))
          kind = XRS_SUB;
        else if (isa<arith::DivFOp>(op))
          kind = XRS_DIV;
        else if (isa<arith::MaxNumFOp>(op))
          kind = XRS_MAX;
        else if (isa<arith::MinNumFOp>(op))
          kind = XRS_MIN;
        else if (isa<math::PowFOp>(op))
          kind = XRS_POW;
        else
          return false;
        code.push_back({kind, id(0), id(1), 0});
      }
    }
    if (op.getNumResults() != 1)
      return false;
    ids.try_emplace(op.getResult(0), ids.size());
  }
  return true;
}
} // namespace

extern "C" size_t xrackXrgCandidateGroups(const void *module, uint32_t *groups,
                                           size_t capacity) {
  if (!module || !groups)
    return 0;
  auto root = unwrap(MlirModule{module});
  auto attr = root->getAttrOfType<mlir::DenseI32ArrayAttr>("xrs.candidate_groups");
  if (!attr || attr.size() % 2 || attr.size() > 6 ||
      static_cast<size_t>(attr.size()) > capacity)
    return 0;
  llvm::copy(attr.asArrayRef(), groups);
  return attr.size() / 2;
}

extern "C" XrsResult xrackXrgLower(const void *module, XrsPipeline kind,
                                   XrsLowered *out) {
  using namespace mlir;
  using Clock = std::chrono::steady_clock;
  auto elapsed = [](Clock::time_point t) {
    return std::chrono::duration_cast<std::chrono::nanoseconds>(Clock::now() -
                                                                t)
        .count();
  };
  XrsResult result{};
  auto fail = [&](const char *reason) {
    result.error = reason;
    return result;
  };
  if (!module || !out)
    return fail("missing shader module");
  *out = {};
  auto root = unwrap(MlirModule{module});
  auto start = Clock::now();
  if (failed(verify(root)))
    return fail("invalid XRS module");
  result.verify_ns = elapsed(start);
  start = Clock::now();
  PassManager pipeline(root.getContext());
  switch (kind) {
  case XRS_WINDOW:
  case XRS_UNROLL_WINDOW:
    if (!xrs::lowerWindow(root, kind == XRS_UNROLL_WINDOW))
      return fail("invalid or oversized XRS window");
    break;
  case XRS_PROBES:
    xrs::buildShaderPipeline(pipeline);
    for (auto entry : root.getOps<ModuleOp>())
      if (failed(pipeline.run(entry)))
        return fail("XRS probe optimization failed");
    break;
  case XRS_FUNCTIONS:
    if (!lowerFunctions(root))
      return fail("invalid XRS function signature or operation");
    xrs::buildFunctionPipeline(pipeline);
    break;
  case XRS_EFFECT_WINDOWS:
  case XRS_TILE:
    xrs::buildTilePipeline(pipeline);
    break;
  case XRS_FUSE:
  case XRS_SEPARATE:
    xrs::buildPixelPipeline(pipeline, kind == XRS_FUSE);
    break;
  default:
    return fail("unknown XRS pipeline");
  }
  if (kind != XRS_PROBES && failed(pipeline.run(root)))
    return fail("invalid XRS operations or resource budget");
  if (kind == XRS_TILE && !xrs::lowerWorkgroup(root))
    return fail("invalid XRS workgroup program");
  result.optimize_ns = elapsed(start);
  start = Clock::now();
  static thread_local Code code;
  code.clear();
  if (kind == XRS_WINDOW || kind == XRS_UNROLL_WINDOW) {
    static thread_local llvm::SmallVector<XrsStep, 256> window;
    window.clear();
    if (!xrs::encodeWindow(root, window))
      return fail("could not encode window operations");
    out->steps = window.data();
    out->step_count = window.size();
  } else if (kind == XRS_FUNCTIONS) {
    uint32_t slot = 0;
    for (Operation &op : *root.getBody()) {
      auto fn = dyn_cast<func::FuncOp>(op);
      if (!fn || !fn.getBody().hasOneBlock())
        return fail("unsupported scalar function body");
      code.push_back({XRS_FUNCTION, slot++, fn.getNumArguments(), 0});
      if (!exportBlock(fn.getBody().front(), code))
        return fail("unsupported scalar instruction");
    }
    if (slot == 0)
      return fail("missing XRS function");
  } else if (kind == XRS_PROBES) {
    uint32_t index = 0;
    for (Operation &op : *root.getBody()) {
      auto entry = dyn_cast<ModuleOp>(op);
      if (!entry || !entry->getAttrOfType<StringAttr>("xrs.kernel"))
        return fail("missing XRS kernel");
      code.push_back({XRS_KERNEL, index++, 0, 0});
      if (!xrs::encodeShader(*entry.getBody(), code))
        return fail("invalid probe operation");
    }
  } else if (kind == XRS_EFFECT_WINDOWS) {
    auto array = [&](StringRef key) {
      return root->getAttrOfType<DenseI32ArrayAttr>(key);
    };
    auto group = array("xrs.workgroup"), windows = array("xrs.window"),
         pads = array("xrs.padding");
    auto bytes = root->getAttrOfType<IntegerAttr>("xrs.shared_bytes");
    if (!group || group.size() != 2 || !windows || !pads || !bytes ||
        windows.size() != pads.size())
      return fail("missing effect window plan");
    llvm::copy(group.asArrayRef(), out->group);
    out->shared_bytes = bytes.getInt();
    uint32_t k = 0;
    for (auto stage : root.getOps<xrs::EffectWindowOp>()) {
      auto w = windows.asArrayRef(), p = pads.asArrayRef();
      if (k > w.size())
        return fail("invalid effect window count");
      bool last = k == w.size();
      code.push_back({XRS_REGION, stage.getFirst(), stage.getCount(),
                      uint32_t(stage.getTaps().size())});
      if (!last) {
        if (k + 1 >= w.size())
          return fail("truncated effect window");
        code.push_back({XRS_PADDING, uint32_t(w[k]), uint32_t(w[k + 1]),
                        uint32_t(p[k]) | (uint32_t(p[k + 1]) << 16)});
      }
      k += 2;
    }
    if (k != windows.size() + 2)
      return fail("incorrect effect window count");
  } else if (kind == XRS_TILE) {
    auto copy = [&](StringRef name, uint32_t *dest) {
      auto values = root->getAttrOfType<DenseI32ArrayAttr>(name).asArrayRef();
      llvm::copy(values.take_front(2), dest);
    };
    copy("xrs.workgroup", out->group);
    copy("xrs.taps", out->taps);
    static thread_local llvm::SmallVector<XrsStep, 256> steps;
    steps.clear();
    if (!xrs::encodeWorkgroup(root, steps))
      return fail("invalid workgroup dependencies or unsupported control flow");
    out->steps = steps.data();
    out->step_count = steps.size();
    out->shared_bytes =
        root->getAttrOfType<IntegerAttr>("xrs.shared_bytes").getInt();
    if (!exportBlock(*root.getBody(), code))
      return fail("unsupported tile instruction");
  } else if (!xrs::encodeShader(*root.getBody(), code))
    return fail("invalid pixel operation");
  out->instructions = code.data();
  out->length = code.size();
  result.emit_ns = elapsed(start);
  return result;
}
