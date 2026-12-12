#ifndef XRACK_MLIR_VERIFY_MODULE_H
#define XRACK_MLIR_VERIFY_MODULE_H

#include "mlir/xrack_dialect.h"
#include "llvm/ADT/DenseMap.h"
#include "llvm/ADT/DenseSet.h"
#include "llvm/ADT/StringMap.h"
#include <string>

namespace xrack::dialect::verification {
using Components = llvm::StringMap<ComponentOp>;
using ComboValueTypes = llvm::DenseMap<mlir::Operation *, std::string>;

mlir::LogicalResult verifyReferences(ComponentOp component,
                                     const Components &components,
                                     const ComboValueTypes &comboValues);
mlir::LogicalResult
verifyInstanceTree(ComponentOp component, const Components &components,
                   llvm::DenseSet<mlir::Operation *> &active,
                   llvm::DenseSet<mlir::Operation *> &done);
} // namespace xrack::dialect::verification

#endif
