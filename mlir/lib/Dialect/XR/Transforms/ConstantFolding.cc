#include "RewriteUtils.h"
#include "mlir/IR/PatternMatch.h"
#include "xrack/Dialect/XR/Analysis/PropertyAnalysis.h"
#include "xrack/Dialect/XR/IR/XrackDialect.h"
#include "xrack/Dialect/XR/Transforms/Passes.h"
#include "llvm/ADT/APInt.h"
#include "llvm/ADT/STLExtras.h"
#include "llvm/ADT/StringSwitch.h"
#include "llvm/Support/JSON.h"
#include "llvm/Support/raw_ostream.h"
#include <algorithm>
#include <cmath>
#include <limits>
#include <type_traits>
#include <utility>

namespace xrack::dialect {
#define GEN_PASS_DEF_XRFOLDCONSTANTS
#include "xrack/Dialect/XR/Transforms/Passes.h.inc"

using namespace ::mlir;

namespace {
void replaceStringLiteral(PatternRewriter &rewriter, Operation *op,
                          llvm::StringRef value) {
  std::string spelling;
  llvm::raw_string_ostream stream(spelling);
  stream << llvm::json::Value(value);
  replaceLiteral(rewriter, op, stream.str());
}

struct FoldUnary : OpRewritePattern<UnaryOp> {
  using OpRewritePattern::OpRewritePattern;

  LogicalResult matchAndRewrite(UnaryOp op,
                                PatternRewriter &rewriter) const override {
    auto literal = op.getInput().getDefiningOp<LiteralOp>();
    if (!literal)
      return failure();
    if (isa<BoolType>(op.getResult().getType()) && op.getValue() == "!") {
      replaceLiteral(rewriter, op,
                     literal.getValue() == "true" ? "false" : "true");
      return success();
    }
    if (isa<FloatType, LengthType>(op.getResult().getType()) &&
        op.getValue() == "-") {
      auto number = parseFloatLiteral(literal.getValue());
      if (!number)
        return failure();
      llvm::APFloat value(*number);
      value.changeSign();
      return replaceFloatLiteral(rewriter, op, value);
    }
    int64_t value;
    if (!isa<IntType>(op.getResult().getType()) ||
        literal.getValue().getAsInteger(10, value))
      return failure();
    if (op.getValue() == "+") {
      rewriter.replaceOp(op, literal.getResult());
      return success();
    }
    if (op.getValue() != "-")
      return failure();
    auto negated = -llvm::APInt(64, static_cast<uint64_t>(value));
    replaceLiteral(rewriter, op, std::to_string(negated.getSExtValue()));
    return success();
  }
};

LogicalResult foldInt(BinaryOp op, PatternRewriter &rewriter, int64_t left,
                      int64_t right) {
  auto spelling = op.getValue();
  if (isa<BoolType>(op.getResult().getType())) {
    auto value = llvm::StringSwitch<std::optional<bool>>(spelling)
                     .Case("==", left == right)
                     .Case("!=", left != right)
                     .Case("<", left < right)
                     .Case("<=", left <= right)
                     .Case(">", left > right)
                     .Case(">=", left >= right)
                     .Default(std::nullopt);
    if (!value)
      return failure();
    replaceLiteral(rewriter, op, *value ? "true" : "false");
    return success();
  }
  if (!isa<IntType>(op.getResult().getType()))
    return failure();
  llvm::APInt lhs(64, static_cast<uint64_t>(left));
  llvm::APInt rhs(64, static_cast<uint64_t>(right));
  llvm::APInt value;
  if (spelling == "+")
    value = lhs + rhs;
  else if (spelling == "-")
    value = lhs - rhs;
  else if (spelling == "*")
    value = lhs * rhs;
  else if ((spelling == "/" || spelling == "%") && right != 0 &&
           !(left == INT64_MIN && right == -1))
    value = spelling == "/" ? lhs.sdiv(rhs) : lhs.srem(rhs);
  else
    return failure();
  replaceLiteral(rewriter, op, std::to_string(value.getSExtValue()));
  return success();
}

LogicalResult foldFloat(BinaryOp op, PatternRewriter &rewriter, LiteralOp lhs,
                        LiteralOp rhs) {
  auto left = parseFloatLiteral(lhs.getValue());
  auto right = parseFloatLiteral(rhs.getValue());
  if (!left || !right)
    return failure();
  llvm::APFloat value(*left), operand(*right);
  auto spelling = op.getValue();
  if (isa<BoolType>(op.getResult().getType())) {
    if (op.getLhs().getType() != op.getRhs().getType())
      return failure();
    auto order = value.compare(operand);
    auto result = llvm::StringSwitch<std::optional<bool>>(spelling)
                      .Case("==", order == llvm::APFloat::cmpEqual)
                      .Case("!=", order != llvm::APFloat::cmpEqual)
                      .Case("<", order == llvm::APFloat::cmpLessThan)
                      .Case("<=", order != llvm::APFloat::cmpGreaterThan)
                      .Case(">", order == llvm::APFloat::cmpGreaterThan)
                      .Case(">=", order != llvm::APFloat::cmpLessThan)
                      .Default(std::nullopt);
    if (!result)
      return failure();
    replaceLiteral(rewriter, op, *result ? "true" : "false");
    return success();
  }
  if (!isa<FloatType, LengthType>(op.getResult().getType()))
    return failure();
  auto rounding = llvm::APFloat::rmNearestTiesToEven;
  if (spelling == "+")
    value.add(operand, rounding);
  else if (spelling == "-")
    value.subtract(operand, rounding);
  else if (spelling == "*")
    value.multiply(operand, rounding);
  else if (spelling == "/")
    value.divide(operand, rounding);
  else
    return failure();
  return replaceFloatLiteral(rewriter, op, value);
}

LogicalResult foldString(BinaryOp op, PatternRewriter &rewriter, LiteralOp lhs,
                         LiteralOp rhs) {
  auto left = stringLiteral(lhs);
  auto right = stringLiteral(rhs);
  if (!left || !right)
    return failure();
  auto spelling = op.getValue();
  auto type = op.getResult().getType();
  if (isa<BoolType>(type) && (spelling == "==" || spelling == "!=")) {
    auto equal = *left == *right;
    replaceLiteral(rewriter, op,
                   equal == (spelling == "==") ? "true" : "false");
    return success();
  }
  // Bound literal growth when a graph repeatedly concatenates shared values.
  if (spelling != "+" || !isa<StringType>(type) ||
      left->size() + right->size() > 64 * 1024)
    return failure();
  *left += *right;
  replaceStringLiteral(rewriter, op, *left);
  return success();
}

struct FoldBinary : OpRewritePattern<BinaryOp> {
  using OpRewritePattern::OpRewritePattern;

  LogicalResult matchAndRewrite(BinaryOp op,
                                PatternRewriter &rewriter) const override {
    auto lhs = op.getLhs().getDefiningOp<LiteralOp>();
    if (!lhs)
      return failure();
    auto rhs = op.getRhs().getDefiningOp<LiteralOp>();
    auto spelling = op.getValue();
    if (isa<BoolType>(op.getLhs().getType()) &&
        op.getLhs().getType() == op.getRhs().getType() &&
        isa<BoolType>(op.getResult().getType())) {
      bool left = lhs.getValue() == "true";
      if (spelling == "&&" || spelling == "||") {
        // The left operand is a literal, so this preserves reads and calls
        // in the right operand precisely when the language evaluates it.
        bool skip = spelling == "&&" ? !left : left;
        rewriter.replaceOp(op, skip ? op.getLhs() : op.getRhs());
        return success();
      }
      if (rhs && (spelling == "==" || spelling == "!=")) {
        bool equal = lhs.getValue() == rhs.getValue();
        replaceLiteral(rewriter, op,
                       (equal == (spelling == "==")) ? "true" : "false");
        return success();
      }
    }
    if (!rhs)
      return failure();
    if (isa<FloatType, LengthType>(op.getLhs().getType()) &&
        isa<FloatType, LengthType>(op.getRhs().getType()))
      return foldFloat(op, rewriter, lhs, rhs);
    if (isa<StringType>(op.getLhs().getType()) &&
        isa<StringType>(op.getRhs().getType()))
      return foldString(op, rewriter, lhs, rhs);
    int64_t left, right;
    if (!isa<IntType>(op.getLhs().getType()) ||
        !isa<IntType>(op.getRhs().getType()) ||
        lhs.getValue().getAsInteger(10, left) ||
        rhs.getValue().getAsInteger(10, right))
      return failure();
    return foldInt(op, rewriter, left, right);
  }
};

struct FoldCast : OpRewritePattern<CastOp> {
  using OpRewritePattern::OpRewritePattern;

  LogicalResult matchAndRewrite(CastOp op,
                                PatternRewriter &rewriter) const override {
    auto literal = op.getInput().getDefiningOp<LiteralOp>();
    int64_t number;
    if (!literal || literal.getValue().getAsInteger(10, number))
      return failure();
    llvm::APFloat value(0.0);
    value.convertFromAPInt(llvm::APInt(64, static_cast<uint64_t>(number)), true,
                           llvm::APFloat::rmNearestTiesToEven);
    return replaceFloatLiteral(rewriter, op, value);
  }
};

struct FoldMathFunction : OpRewritePattern<MathFunctionOp> {
  using OpRewritePattern::OpRewritePattern;

  LogicalResult matchAndRewrite(MathFunctionOp op,
                                PatternRewriter &rewriter) const override {
    Type input = op.getInputs().front().getType();
    auto operation = op.getValue();
    bool bitwise = operation == "bit-and" || operation == "bit-or";
    if (operation != "min" && operation != "max" && operation != "clamp" &&
        operation != "abs" && !bitwise)
      return failure();
    if (isa<IntType>(input)) {
      llvm::SmallVector<int64_t, 3> values;
      for (Value operand : op.getInputs()) {
        auto literal = operand.getDefiningOp<LiteralOp>();
        int64_t value;
        if (!literal || literal.getValue().getAsInteger(10, value))
          return failure();
        values.push_back(value);
      }
      int64_t a = values[0];
      int64_t result;
      if (operation == "abs") {
        result = a == std::numeric_limits<int64_t>::min()
                     ? std::numeric_limits<int64_t>::max()
                     : (a < 0 ? -a : a);
      } else if (operation == "clamp") {
        auto [min, max] = std::minmax(values[1], values[2]);
        result = std::clamp(a, min, max);
      } else if (bitwise) {
        result = operation == "bit-and" ? a & values[1] : a | values[1];
      } else {
        result = operation == "min" ? std::min(a, values[1])
                                    : std::max(a, values[1]);
      }
      replaceLiteral(rewriter, op, std::to_string(result));
      return success();
    }

    // Percent literals are stored in display units, while runtime percent
    // operands hold ratios. Keep these operations at runtime to avoid changing
    // precision by introducing an extra conversion.
    if (bitwise || isa<PercentType>(input))
      return failure();
    llvm::SmallVector<double, 3> values;
    for (Value operand : op.getInputs()) {
      auto literal = operand.getDefiningOp<LiteralOp>();
      auto value = literal ? parseFloatLiteral(literal.getValue()) : std::nullopt;
      if (!value)
        return failure();
      values.push_back(*value);
    }
    double a = values[0];
    double result;
    // Match the runtime helpers when numerically equal zeros have different signs.
    auto minimum = [](double left, double right) {
      if (left == 0.0 && right == 0.0)
        return std::signbit(left) ? left : right;
      return std::min(left, right);
    };
    auto maximum = [](double left, double right) {
      if (left == 0.0 && right == 0.0)
        return std::signbit(left) ? right : left;
      return std::max(left, right);
    };
    if (operation == "abs") {
      result = std::abs(a);
    } else if (operation == "clamp") {
      result = std::clamp(a, minimum(values[1], values[2]),
                          maximum(values[1], values[2]));
    } else {
      result = operation == "min" ? minimum(a, values[1]) : maximum(a, values[1]);
    }
    return replaceFloatLiteral(rewriter, op, llvm::APFloat(result));
  }
};

struct FoldRound : OpRewritePattern<RoundOp> {
  using OpRewritePattern::OpRewritePattern;

  LogicalResult matchAndRewrite(RoundOp op,
                                PatternRewriter &rewriter) const override {
    auto literal = op.getInput().getDefiningOp<LiteralOp>();
    auto value = literal ? parseFloatLiteral(literal.getValue()) : std::nullopt;
    if (!value)
      return failure();
    double rounded = std::round(*value);
    constexpr double upper = 0x1p63;
    int64_t result;
    if (rounded >= upper)
      result = std::numeric_limits<int64_t>::max();
    else if (rounded <= -upper)
      result = std::numeric_limits<int64_t>::min();
    else
      result = static_cast<int64_t>(rounded);
    replaceLiteral(rewriter, op, std::to_string(result));
    return success();
  }
};

struct FoldToRatio : OpRewritePattern<ToRatioOp> {
  using OpRewritePattern::OpRewritePattern;

  LogicalResult matchAndRewrite(ToRatioOp op,
                                PatternRewriter &rewriter) const override {
    auto literal = op.getInput().getDefiningOp<LiteralOp>();
    auto number = literal ? parseFloatLiteral(literal.getValue()) : std::nullopt;
    if (!number)
      return failure();
    llvm::APFloat value(*number);
    value.divide(llvm::APFloat(100.0), llvm::APFloat::rmNearestTiesToEven);
    return replaceFloatLiteral(rewriter, op, value);
  }
};

struct FoldStringify : OpRewritePattern<StringifyOp> {
  using OpRewritePattern::OpRewritePattern;

  LogicalResult matchAndRewrite(StringifyOp op,
                                PatternRewriter &rewriter) const override {
    auto literal = op.getInput().getDefiningOp<LiteralOp>();
    if (!literal)
      return failure();
    auto type = literal.getResult().getType();
    if (isa<BoolType>(type)) {
      replaceStringLiteral(rewriter, op, literal.getValue());
      return success();
    }
    int64_t number;
    if (!isa<IntType>(type) || literal.getValue().getAsInteger(10, number))
      return failure();
    replaceStringLiteral(rewriter, op, std::to_string(number));
    return success();
  }
};

template <typename Field, typename Make>
struct FoldBuiltinField : OpRewritePattern<Field> {
  FoldBuiltinField(MLIRContext *context, const PropertyAnalysis &properties)
      : OpRewritePattern<Field>(context), properties(properties) {}

  LogicalResult matchAndRewrite(Field field,
                                PatternRewriter &rewriter) const override {
    Value input = field.getInput();
    if (auto read = input.getDefiningOp<ReadOp>()) {
      auto property = properties.resolve(read);
      if (!properties.isImmutablePrivate(property))
        return failure();
      input = property.getInitial();
    }
    auto make = input.getDefiningOp<Make>();
    if (!make || !llvm::all_of(make->getOperands(), [](Value operand) {
          return static_cast<bool>(operand.getDefiningOp<LiteralOp>());
        }))
      return failure();

    auto name = field.getValue();
    auto index = [&]() -> std::optional<unsigned> {
      if constexpr (std::is_same_v<Field, DateFieldOp>)
        return llvm::StringSwitch<std::optional<unsigned>>(name)
            .Case("year", 0).Case("month", 1).Case("day", 2).Default(std::nullopt);
      if constexpr (std::is_same_v<Field, TimeFieldOp>)
        return llvm::StringSwitch<std::optional<unsigned>>(name)
            .Case("hour", 0).Case("minute", 1).Case("second", 2).Default(std::nullopt);
      return llvm::StringSwitch<std::optional<unsigned>>(name)
          .Case("family", 0).Case("size", 1).Case("weight", 2).Case("italic", 3)
          .Default(std::nullopt);
    }();
    if (!index || *index >= make->getNumOperands())
      return failure();
    auto literal = make->getOperand(*index).template getDefiningOp<LiteralOp>();
    if (literal.getResult().getType() != field.getResult().getType())
      return failure();
    if constexpr (std::is_same_v<Field, TimeFieldOp>) {
      // Match Time::normalized() used by both execution backends.
      int64_t value;
      if (literal.getValue().getAsInteger(10, value))
        return failure();
      replaceLiteral(rewriter, field, std::to_string(
          std::clamp<int64_t>(value, 0, *index == 0 ? 23 : 59)));
    } else {
      replaceLiteral(rewriter, field, literal.getValue());
    }
    return success();
  }

private:
  const PropertyAnalysis &properties;
};
} // namespace

LogicalResult foldConstants(ModuleOp module, const PropertyAnalysis &properties) {
  auto *context = module.getContext();
  for (;;) {
    RewritePatternSet patterns(context);
    patterns.add<FoldUnary, FoldBinary, FoldCast, FoldMathFunction>(context);
    populateGeometryFoldingPatterns(patterns);
    patterns.add<FoldRound, FoldToRatio, FoldStringify>(context);
    patterns.add<FoldBuiltinField<DateFieldOp, MakeDateOp>,
                 FoldBuiltinField<TimeFieldOp, MakeTimeOp>,
                 FoldBuiltinField<FontFieldOp, MakeFontOp>>(context, properties);
    if (failed(rewriteExpressions(module, std::move(patterns))))
      return failure();

    // Named reads are not SSA uses of their property initializer. Revisit
    // them after folding to propagate through chains of properties.
    llvm::SmallVector<std::pair<ReadOp, StringAttr>> constants;
    module.walk([&](ReadOp read) {
      auto property = properties.resolve(read);
      if (properties.isImmutablePrivateScalar(property))
        if (auto literal = property.getInitial().getDefiningOp<LiteralOp>())
          constants.emplace_back(read, literal.getValueAttr());
    });
    if (constants.empty())
      return success();
    IRRewriter rewriter(context);
    for (auto [read, spelling] : constants) {
      rewriter.setInsertionPoint(read);
      rewriter.replaceOpWithNewOp<LiteralOp>(read, read.getResult().getType(),
                                             spelling);
    }
  }
}

namespace {
struct FoldConstants : impl::XrFoldConstantsBase<FoldConstants> {
  void runOnOperation() override {
    if (failed(foldConstants(getOperation(), getAnalysis<PropertyAnalysis>())))
      signalPassFailure();
  }
};
} // namespace
} // namespace xrack::dialect
