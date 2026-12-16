#pragma once
#include "mlir/Pass/Pass.h"

namespace xrack::dialect {
#define GEN_PASS_DECL
#include "xrack/Dialect/XR/Transforms/Passes.h.inc"
} // namespace xrack::dialect
