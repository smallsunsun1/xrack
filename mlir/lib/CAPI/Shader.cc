// Ownership stays with the Rust builder's context and block.
// These declarations only build XRS operations. Lowering lives in Target/Naga.
#include "mlir/CAPI/IR.h"
#include "mlir/IR/Builders.h"
#include "xrack-c/Render.h"
#include "xrack/Dialect/XRS/IR/XRSDialect.h"

#include "xrack-c/xrs_ops.cpp.inc"
