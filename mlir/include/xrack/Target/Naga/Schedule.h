#pragma once
#include "mlir/IR/BuiltinOps.h"
#include "xrack-c/Render.h"

namespace xrs {
bool lowerWindow(mlir::ModuleOp module, bool unroll);
bool encodeWindow(mlir::ModuleOp module, llvm::SmallVectorImpl<XrsStep> &steps);
bool lowerWorkgroup(mlir::ModuleOp module);
bool encodeWorkgroup(mlir::ModuleOp module,
                     llvm::SmallVectorImpl<XrsStep> &steps);
} // namespace xrs
