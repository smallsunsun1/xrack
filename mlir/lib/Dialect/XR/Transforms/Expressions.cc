#include "RewriteUtils.h"
#include "mlir/IR/PatternMatch.h"
#include "xrack/Dialect/XR/IR/XrackDialect.h"
#include "xrack/Dialect/XR/Transforms/Passes.h"
#include "llvm/ADT/STLExtras.h"
#include <utility>

namespace xrack::dialect {
#define GEN_PASS_DEF_XRSIMPLIFYEXPRESSIONS
#define GEN_PASS_DEF_XRFUSESTRINGCONCATS
#include "xrack/Dialect/XR/Transforms/Passes.h.inc"

using namespace ::mlir;

namespace {
Value simplifyIdentity(BinaryOp op) {
  Value lhs = op.getLhs(), rhs = op.getRhs();
  Type type = op.getResult().getType();
  if (lhs.getType() != type || rhs.getType() != type)
    return {};
  auto spelling = op.getValue();
  // Always retain evaluation of the non-identity operand. In particular, x*0
  // and x&&false could discard a getter, callback or a trapping computation.
  if (isa<IntType>(type)) {
    if ((spelling == "+" || spelling == "-") && isIntLiteral(rhs, 0))
      return lhs;
    if (spelling == "+" && isIntLiteral(lhs, 0))
      return rhs;
    if ((spelling == "*" || spelling == "/") && isIntLiteral(rhs, 1))
      return lhs;
    if (spelling == "*" && isIntLiteral(lhs, 1))
      return rhs;
  } else if (isa<BoolType>(type)) {
    if ((spelling == "&&" || spelling == "==") && isBoolLiteral(rhs, true))
      return lhs;
    if ((spelling == "||" || spelling == "!=") && isBoolLiteral(rhs, false))
      return lhs;
    if (spelling == "==" && isBoolLiteral(lhs, true))
      return rhs;
    if (spelling == "!=" && isBoolLiteral(lhs, false))
      return rhs;
  } else if (isa<StringType>(type) && spelling == "+") {
    auto left = stringLiteral(lhs.getDefiningOp<LiteralOp>());
    auto right = stringLiteral(rhs.getDefiningOp<LiteralOp>());
    if (left && left->empty())
      return rhs;
    if (right && right->empty())
      return lhs;
  }
  return {};
}

struct SimplifyBinary : OpRewritePattern<BinaryOp> {
  using OpRewritePattern::OpRewritePattern;

  LogicalResult matchAndRewrite(BinaryOp op,
                                PatternRewriter &rewriter) const override {
    auto kept = simplifyIdentity(op);
    if (kept) {
      rewriter.replaceOp(op, kept);
      return success();
    }
    auto lhs = op.getLhs(), rhs = op.getRhs();
    if (!isa<BoolType>(lhs.getType()) || lhs.getType() != rhs.getType())
      return failure();
    bool equal = op.getValue() == "==";
    if (!equal && op.getValue() != "!=")
      return failure();
    // x == false and x != true (in either operand order) evaluate x once.
    if (isBoolLiteral(lhs, !equal))
      kept = rhs;
    else if (isBoolLiteral(rhs, !equal))
      kept = lhs;
    else
      return failure();
    rewriter.replaceOpWithNewOp<UnaryOp>(op, kept.getType(), kept, "!");
    return success();
  }
};

struct SimplifyBooleanSelect : OpRewritePattern<SelectOp> {
  using OpRewritePattern::OpRewritePattern;

  LogicalResult matchAndRewrite(SelectOp op,
                                PatternRewriter &rewriter) const override {
    auto type = op.getResult().getType();
    if (!isa<BoolType>(type))
      return failure();
    auto whenTrue = op.getOnTrue(), whenFalse = op.getOnFalse();
    bool trueArmLiteral = !!whenTrue.getDefiningOp<LiteralOp>();
    bool falseArmLiteral = !!whenFalse.getDefiningOp<LiteralOp>();
    if (!trueArmLiteral && !falseArmLiteral)
      return failure();
    Value condition = op.getCondition();
    if (trueArmLiteral && falseArmLiteral) {
      bool onTrue = isBoolLiteral(whenTrue, true);
      if (isBoolLiteral(whenFalse, onTrue))
        return failure(); // The condition must still be evaluated.
      if (onTrue)
        rewriter.replaceOp(op, condition);
      else
        rewriter.replaceOpWithNewOp<UnaryOp>(op, type, condition, "!");
      return success();
    }

    // Keep the original condition first and evaluate the other arm only
    // where the original select would have taken it.
    bool skipValue = isBoolLiteral(trueArmLiteral ? whenTrue : whenFalse, true);
    if (trueArmLiteral != skipValue)
      condition = UnaryOp::create(rewriter, op.getLoc(), type, condition, "!")
                      .getResult();
    rewriter.replaceOpWithNewOp<BinaryOp>(
        op, type, condition, trueArmLiteral ? whenFalse : whenTrue,
        skipValue ? "||" : "&&");
    return success();
  }
};

struct SimplifyUnary : OpRewritePattern<UnaryOp> {
  using OpRewritePattern::OpRewritePattern;

  LogicalResult matchAndRewrite(UnaryOp op,
                                PatternRewriter &rewriter) const override {
    if (op.getValue() == "+" &&
        isa<IntType, FloatType, LengthType>(op.getInput().getType())) {
      rewriter.replaceOp(op, op.getInput());
      return success();
    }
    auto inner = op.getInput().getDefiningOp<UnaryOp>();
    if (inner && op.getValue() == "!" && inner.getValue() == "!" &&
        isa<BoolType>(op.getInput().getType())) {
      rewriter.replaceOp(op, inner.getInput());
      return success();
    }
    return failure();
  }
};

struct SimplifyExpressions
    : impl::XrSimplifyExpressionsBase<SimplifyExpressions> {
  void runOnOperation() override {
    RewritePatternSet patterns(&getContext());
    patterns.add<SimplifyUnary, SimplifyBinary, SimplifyBooleanSelect>(&getContext());
    bool changed = false;
    if (failed(
            rewriteExpressions(getOperation(), std::move(patterns), &changed)))
      signalPassFailure();
    else if (!changed)
      markAllAnalysesPreserved();
  }
};

// Leave explicitly planned invariant operands intact. Consuming them as a
// single operand keeps their original cache and its lazy evaluation scope.
struct FuseStringConcats : impl::XrFuseStringConcatsBase<FuseStringConcats> {
  void runOnOperation() override {
    IRRewriter rewriter(&getContext());
    bool changed = false;
    getOperation()->walk([&](BinaryOp add) {
      if (add.getValue() != "+" || !isa<StringType>(add.getResult().getType()))
        return;
      llvm::SmallVector<Value> parts;
      llvm::SmallVector<Value> pending{add.getRhs(), add.getLhs()};
      while (!pending.empty()) {
        Value value = pending.pop_back_val();
        if (auto *def = value.getDefiningOp();
            def && !def->hasAttr("xr.repeat_subexpression_group")) {
          if (auto binary = dyn_cast<BinaryOp>(def); binary && binary.getValue() == "+" &&
              isa<StringType>(binary.getResult().getType())) {
            pending.push_back(binary.getRhs());
            pending.push_back(binary.getLhs());
            continue;
          }
          if (auto concat = dyn_cast<ConcatOp>(def)) {
            llvm::append_range(pending, llvm::reverse(concat.getParts()));
            continue;
          }
        }
        parts.push_back(value);
      }
      if (parts.size() <= 2)
        return;
      rewriter.setInsertionPoint(add);
      auto concat = rewriter.create<ConcatOp>(add.getLoc(), add.getResult().getType(),
                                              parts, rewriter.getStringAttr(""));
      for (auto attr : add->getDiscardableAttrs())
        concat->setDiscardableAttr(attr.getName(), attr.getValue());
      rewriter.replaceOp(add, concat.getResult());
      changed = true;
    });
    if (!changed)
      markAllAnalysesPreserved();
  }
};
} // namespace
} // namespace xrack::dialect
