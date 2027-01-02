#ifndef XRACK_MLIR_C_API_H
#define XRACK_MLIR_C_API_H

#include "mlir-c/BuiltinAttributes.h"
#include "mlir-c/BuiltinTypes.h"
#include "mlir-c/Diagnostics.h"
#include "mlir-c/IR.h"
#include "mlir-c/Pass.h"

#ifdef __cplusplus
extern "C" {
#endif

MLIR_DECLARE_CAPI_DIALECT_REGISTRATION(Xrack, xr);
MlirAttribute xrackMlirItemKindAttrGet(MlirContext context, uint32_t kind);
uint32_t xrackMlirGetElementKind(MlirOperation operation);
void xrackMlirNormalizeElementKinds(MlirModule module);
MlirType xrackMlirGetType(MlirContext context, MlirStringRef mnemonic,
                          MlirStringRef recordName);
MlirOperation xrackMlirBuildOp(MlirBlock block, MlirLocation location,
                               MlirStringRef mnemonic, intptr_t numResults,
                               const MlirType *results, intptr_t numOperands,
                               const MlirValue *operands,
                               intptr_t numAttributes,
                               const MlirNamedAttribute *attributes);
bool xrackMlirVerifyModule(MlirModule module);
bool xrackMlirParseFloatLiteral(MlirStringRef spelling, double *result);
void xrackMlirAddPipeline(MlirPassManager manager);
// Incremental compilation runs the component prefix on cache misses and the
// planning suffix on the complete module, in the same order as the full pipeline.
void xrackMlirAddComponentPipeline(MlirPassManager manager);
void xrackMlirAddPlanningPipeline(MlirPassManager manager);
// Synchronously stream one JSON record per top-level XR pipeline pass.
void xrackMlirEnablePassReport(MlirPassManager manager, MlirStringCallback callback,
                               void *userData);

#ifdef __cplusplus
}
#endif

#endif
