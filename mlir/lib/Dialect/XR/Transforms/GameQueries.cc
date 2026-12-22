#include "mlir/IR/Iterators.h"
#include "mlir/IR/PatternMatch.h"
#include "xrack/Dialect/XR/Analysis/PropertyAnalysis.h"
#include "xrack/Dialect/XR/IR/XrackDialect.h"
#include "xrack/Dialect/XR/Transforms/Passes.h"
#include "llvm/ADT/SmallString.h"
#include "llvm/ADT/SmallVector.h"

namespace xrack::dialect {
#define GEN_PASS_DEF_XRFUSEGAMELOOKUPS
#define GEN_PASS_DEF_XRFUSESPATIALNORMS
#define GEN_PASS_DEF_XRFUSESPATIALGUARDS
#include "xrack/Dialect/XR/Transforms/Passes.h.inc"

using namespace ::mlir;

namespace {
// XR expressions are evaluated at their users. Even identical SSA operands
// can mean two calls, two projections or two newly constructed model handles.
// Only elide the second read of a stored model, before evaluating the key.
bool sameStorage(Value a, Value b, const PropertyAnalysis &properties) {
  if (a.getType() != b.getType())
    return false;
  while (auto left = a.getDefiningOp<GetFieldOp>()) {
    auto right = b.getDefiningOp<GetFieldOp>();
    if (!right || left.getValue() != right.getValue())
      return false;
    a = left.getInput();
    b = right.getInput();
    if (a.getType() != b.getType())
      return false;
  }
  auto *lhs = a.getDefiningOp();
  auto *rhs = b.getDefiningOp();
  if (!lhs || !rhs || lhs->getBlock() != rhs->getBlock())
    return false;
  if (isa<LocalOp, VariableOp>(lhs))
    return a == b;
  if (isa<ParamOp, LoopParamOp>(lhs))
    return lhs->getName() == rhs->getName() &&
           lhs->getAttr("value") == rhs->getAttr("value");
  auto left = dyn_cast<ReadOp>(lhs);
  auto right = dyn_cast<ReadOp>(rhs);
  if (!left || !right)
    return false;
  auto property = properties.resolve(left);
  return property && property == properties.resolve(right) &&
         property.getMode().value_or("") != "formula" &&
         property.getAlias().value_or("") != "true";
}

struct FuseGameLookups : impl::XrFuseGameLookupsBase<FuseGameLookups> {
  void runOnOperation() override {
    auto module = getOperation();
    IRRewriter rewriter(&getContext());
    bool changed = false;
    module.walk([&](ModelAtOp at) {
      auto query = at.getIndex().getDefiningOp<ModelIndexOfOp>();
      if (!query || !sameStorage(at.getModel(), query.getModel(),
                                 getAnalysis<PropertyAnalysis>()))
        return;
      rewriter.setInsertionPoint(at);
      rewriter.replaceOpWithNewOp<ModelFindOp>(
          at, at.getResult().getType(), at.getModel(), query.getKey(),
          at.getFallback(), query.getValueAttr());
      if (query->use_empty())
        rewriter.eraseOp(query);
      changed = true;
    });
    // Standalone index requests (e.g. before a row update) still need the
    // original position. Never retain an index on a temporary projection.
    module.walk([&](ModelIndexOfOp query) {
      if (query->hasAttr("xr.indexed") ||
          !sameStorage(query.getModel(), query.getModel(),
                       getAnalysis<PropertyAnalysis>()))
        return;
      query->setAttr("xr.indexed", rewriter.getStringAttr("true"));
      changed = true;
    });
    if (!changed)
      markAllAnalysesPreserved();
  }
};

// Match a projection or a difference along one axis. Keep subtraction
// direction, axis order and the exact nesting of hypot, including for NaNs.
struct Axis {
  StringRef name;
  Value left, right;
};

Axis projection(Value value) {
  if (auto field = value.getDefiningOp<Point3DFieldOp>())
    return {field.getValue(), field.getInput(), {}};
  if (auto field = value.getDefiningOp<Vector3DFieldOp>())
    return {field.getValue(), field.getInput(), {}};
  return {};
}

Axis coordinate(Value value) {
  auto delta = value.getDefiningOp<BinaryOp>();
  if (!delta || delta.getValue() != "-")
    return projection(value);
  auto a = projection(delta.getLhs());
  auto b = projection(delta.getRhs());
  if (!a.left || !b.left || a.name != b.name ||
      a.left.getType() != b.left.getType())
    return {};
  return {a.name, a.left, b.left};
}

struct FuseSpatialNorms : impl::XrFuseSpatialNormsBase<FuseSpatialNorms> {
  void runOnOperation() override {
    IRRewriter rewriter(&getContext());
    bool changed = false;
    // Visit outer norms first so the 3D case wins over its XY prefix.
    getOperation()->walk<WalkOrder::PostOrder, ReverseIterator>(
        [&](MathFunctionOp op) {
          if (op.getValue() != "hypot" || op.getInputs().size() != 2 ||
              op->use_empty())
            return;
          llvm::SmallVector<Value, 3> components;
          auto inner = op.getInputs()[0].getDefiningOp<MathFunctionOp>();
          if (inner && inner.getValue() == "hypot" &&
              inner.getInputs().size() == 2)
            components.append(inner.getInputs().begin(),
                              inner.getInputs().end());
          else
            components.push_back(op.getInputs()[0]);
          components.push_back(op.getInputs()[1]);
          auto first = coordinate(components.front());
          if (!first.left)
            return;
          llvm::SmallString<3> axes;
          const auto &properties = getAnalysis<PropertyAnalysis>();
          for (Value value : components) {
            auto axis = coordinate(value);
            if (!axis.left || !sameStorage(first.left, axis.left, properties) ||
                bool(first.right) != bool(axis.right) ||
                (first.right &&
                 !sameStorage(first.right, axis.right, properties)))
              return;
            axes.append(axis.name);
          }
          if (axes != "xy" && axes != "xz" && axes != "yz" && axes != "xyz")
            return;
          llvm::SmallVector<Value, 2> inputs{first.left};
          if (first.right)
            inputs.push_back(first.right);
          rewriter.setInsertionPoint(op);
          rewriter.replaceOpWithNewOp<SpatialNormOp>(
              op, op.getResult().getType(), inputs,
              rewriter.getStringAttr(axes));
          changed = true;
        });
    if (!changed)
      markAllAnalysesPreserved();
  }
};

Axis finiteAxis(Value value) {
  auto check = value.getDefiningOp<MathFunctionOp>();
  if (!check || check.getValue() != "is-finite" ||
      check.getInputs().size() != 1)
    return {};
  return projection(check.getInputs().front());
}

// Split the last test from a left-associated chain without moving earlier
// conditions out of their short-circuit scope.
Axis lastTest(Value &chain) {
  if (auto op = chain.getDefiningOp<BinaryOp>(); op && op.getValue() == "&&") {
    chain = op.getLhs();
    return finiteAxis(op.getRhs());
  }
  auto axis = finiteAxis(chain);
  chain = {};
  return axis;
}

struct FuseSpatialGuards : impl::XrFuseSpatialGuardsBase<FuseSpatialGuards> {
  void runOnOperation() override {
    IRRewriter rewriter(&getContext());
    bool changed = false;
    getOperation()->walk<WalkOrder::PostOrder, ReverseIterator>(
        [&](BinaryOp op) {
          if (op.getValue() != "&&" || op->use_empty())
            return;
          auto last = finiteAxis(op.getRhs());
          if (!last.left)
            return;
          Value prefix = op.getLhs();
          auto first = lastTest(prefix);
          if (!first.left || first.name >= last.name)
            return;
          const auto &properties = getAnalysis<PropertyAnalysis>();
          if (!sameStorage(first.left, last.left, properties))
            return;
          llvm::SmallString<3> axes;
          if (prefix && first.name == "y" && last.name == "z") {
            Value rest = prefix;
            auto x = lastTest(rest);
            if (x.left && x.name == "x" &&
                sameStorage(x.left, first.left, properties)) {
              first = x;
              prefix = rest;
              axes.append("xy");
            }
          }
          if (axes.empty())
            axes.append(first.name);
          axes.append(last.name);
          rewriter.setInsertionPoint(op);
          auto type = op.getResult().getType();
          auto finite =
              SpatialFiniteOp::create(rewriter, op.getLoc(), type, first.left,
                                      rewriter.getStringAttr(axes));
          if (prefix)
            rewriter.replaceOpWithNewOp<BinaryOp>(op, type, prefix,
                                                  finite.getResult(), "&&");
          else
            rewriter.replaceOp(op, finite.getResult());
          changed = true;
        });
    if (!changed)
      markAllAnalysesPreserved();
  }
};
} // namespace
} // namespace xrack::dialect
