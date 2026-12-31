#pragma once
#include "llvm/ADT/StringRef.h"
namespace mlir {
class PassManager;
}

namespace xrg {
void buildFramePipeline(mlir::PassManager &manager);
void buildRowPipeline(mlir::PassManager &manager);
void buildProgramPipeline(mlir::PassManager &manager);
void buildImagePipeline(mlir::PassManager &manager);
void buildSchedulePipeline(mlir::PassManager &manager);
bool buildLightingPipeline(mlir::PassManager &manager,
                           llvm::StringRef pipeline);
} // namespace xrg
namespace xrs {
void buildShaderPipeline(mlir::PassManager &manager);
void buildPixelPipeline(mlir::PassManager &manager, bool fuse);
void buildTilePipeline(mlir::PassManager &manager);
void buildFunctionPipeline(mlir::PassManager &manager);
} // namespace xrs
