#pragma once
#include "mlir/IR/BuiltinOps.h"

namespace xrg {
bool specializeLighting(mlir::ModuleOp graph, mlir::ModuleOp body);
}
