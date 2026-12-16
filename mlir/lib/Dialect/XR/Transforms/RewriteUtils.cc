#include "RewriteUtils.h"

#include "mlir/Transforms/GreedyPatternRewriteDriver.h"
#include "llvm/ADT/SmallString.h"
#include "llvm/Support/JSON.h"
#include <utility>

namespace xrack::dialect {
using namespace ::mlir;

void replaceLiteral(PatternRewriter &rewriter, Operation *op,
                    llvm::StringRef spelling) {
  rewriter.replaceOpWithNewOp<LiteralOp>(op, op->getResult(0).getType(),
                                         rewriter.getStringAttr(spelling));
}

LogicalResult replaceFloatLiteral(PatternRewriter &rewriter, Operation *op,
                                  const llvm::APFloat &value) {
  // XR's literal verifier accepts finite values. Keep operations that produce
  // infinities or NaN so their IEEE behavior remains in the generated Rust.
  if (!value.isFinite())
    return failure();
  llvm::SmallString<32> spelling;
  value.toString(spelling);
  replaceLiteral(rewriter, op, spelling);
  return success();
}

std::optional<std::string> stringLiteral(LiteralOp literal) {
  if (!literal || !isa<StringType>(literal.getResult().getType()))
    return std::nullopt;
  auto parsed = llvm::json::parse(literal.getValue());
  if (!parsed) {
    llvm::consumeError(parsed.takeError());
    return std::nullopt;
  }
  auto value = parsed->getAsString();
  return value ? std::optional(value->str()) : std::nullopt;
}

bool isIntLiteral(Value value, int64_t expected) {
  auto literal = value.getDefiningOp<LiteralOp>();
  int64_t number;
  return literal && !literal.getValue().getAsInteger(10, number) &&
         number == expected;
}

bool isBoolLiteral(Value value, bool expected) {
  auto literal = value.getDefiningOp<LiteralOp>();
  return literal && isa<BoolType>(value.getType()) &&
         literal.getValue() == (expected ? "true" : "false");
}

LogicalResult rewriteExpressions(ModuleOp module, RewritePatternSet patterns,
                                 bool *changed) {
  GreedyRewriteConfig config;
  config.setRegionSimplificationLevel(GreedySimplifyRegionLevel::Disabled);
  return applyPatternsGreedily(module, std::move(patterns), config, changed);
}
} // namespace xrack::dialect
