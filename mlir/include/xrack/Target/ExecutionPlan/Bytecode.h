#pragma once
#include "mlir/IR/BuiltinOps.h"
#include "llvm/ADT/SmallVector.h"
#include <cstdint>

namespace xrg {
using Code = llvm::SmallVector<uint8_t, 64>;
mlir::LogicalResult lowerRegion(mlir::ModuleOp module, Code &out);
} // namespace xrg
