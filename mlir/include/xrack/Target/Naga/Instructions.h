#pragma once
#include "mlir/IR/Block.h"
#include "xrack-c/ShaderIR.h"
#include "llvm/ADT/SmallVector.h"

namespace xrs {
// The offline compiler and live C ABI use the same post-pass encoding.
bool encodeShader(mlir::Block &body,
                  llvm::SmallVectorImpl<XrsInstruction> &code);
} // namespace xrs
