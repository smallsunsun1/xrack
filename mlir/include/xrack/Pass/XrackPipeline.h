#ifndef XRACK_MLIR_XRACK_PIPELINE_H
#define XRACK_MLIR_XRACK_PIPELINE_H

namespace mlir {
class OpPassManager;
}

namespace xrack::dialect {
void buildPipeline(mlir::OpPassManager &passes);
}

#endif
