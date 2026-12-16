#pragma once
#include "mlir/IR/PatternMatch.h"
#include "xrack/Dialect/XR/IR/XrackDialect.h"
#include "llvm/ADT/APFloat.h"
#include <cstdint>
#include <optional>
#include <string>

namespace xrack::dialect {
class PropertyAnalysis;

void replaceLiteral(mlir::PatternRewriter &rewriter, mlir::Operation *op,
                    llvm::StringRef spelling);
mlir::LogicalResult replaceFloatLiteral(mlir::PatternRewriter &rewriter,
                                        mlir::Operation *op,
                                        const llvm::APFloat &value);
std::optional<std::string> stringLiteral(LiteralOp literal);
bool isIntLiteral(mlir::Value value, int64_t expected);
bool isBoolLiteral(mlir::Value value, bool expected);
mlir::LogicalResult rewriteExpressions(mlir::ModuleOp module,
                                       mlir::RewritePatternSet patterns,
                                       bool *changed = nullptr);
void populateGeometryFoldingPatterns(mlir::RewritePatternSet &patterns);
mlir::LogicalResult foldConstants(mlir::ModuleOp module,
                                  const PropertyAnalysis &properties);
} // namespace xrack::dialect
