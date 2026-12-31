#include "xrack/Pass/RenderPipelines.h"
#include "mlir/Pass/PassManager.h"
#include "mlir/Transforms/Passes.h"
#include "xrack/Dialect/XRG/Transforms/Passes.h"
#include "xrack/Dialect/XRS/Transforms/Passes.h"

void xrg::buildFramePipeline(mlir::PassManager &manager) {
  manager.enableVerifier(true);
  manager.addPass(createPlanFramePass());
}

void xrg::buildRowPipeline(mlir::PassManager &manager) {
  manager.enableVerifier(true);
  manager.addPass(createForwardRowsPass());
}

void xrg::buildProgramPipeline(mlir::PassManager &manager) {
  manager.enableVerifier(true);
  manager.addPass(createPlanProgramsPass());
}

void xrg::buildImagePipeline(mlir::PassManager &manager) {
  manager.enableVerifier(true);
  manager.addPass(createFoldImagesPass());
  manager.addPass(createFuseImagesPass());
  manager.addPass(createScheduleImagesPass());
  manager.addPass(createAssignImagesPass());
}

void xrg::buildSchedulePipeline(mlir::PassManager &manager) {
  manager.enableVerifier(true);
  manager.addPass(createSchedulePass());
  manager.addPass(createFilterChainsPass());
  manager.addPass(createSpecializeReceiverPass());
}

bool xrg::buildLightingPipeline(mlir::PassManager &manager,
                                llvm::StringRef pipeline) {
  manager.enableVerifier(true);
  for (char pass : pipeline) {
    if (pass == 'c')
      manager.addPass(createRemoveOverwritesPass());
    else if (pass == 'h')
      manager.addPass(createHoistAlbedoPass());
    else if (pass == 'f')
      manager.addPass(createFuseHistoryPass());
    else if (pass == 'm')
      manager.addPass(createMergeComputePass());
    else
      return false;
  }
  if (pipeline.contains('f'))
    manager.addPass(createAssignScratchPass());
  return true;
}

void xrs::buildShaderPipeline(mlir::PassManager &manager) {
  manager.enableVerifier(true);
  manager.addPass(createContractStencilPass());
}

void xrs::buildPixelPipeline(mlir::PassManager &manager, bool fuse) {
  manager.enableVerifier(true);
  manager.addPass(createSpecializePixelsPass());
  if (fuse) {
    manager.addPass(createFusePixelsPass());
    // Fusion can expose identical samples and arithmetic from separate stages.
    manager.addPass(mlir::createCSEPass());
  }
}

void xrs::buildTilePipeline(mlir::PassManager &manager) {
  manager.enableVerifier(true);
  manager.addPass(mlir::createCSEPass());
  manager.addPass(createTileFiltersPass());
}

void xrs::buildFunctionPipeline(mlir::PassManager &manager) {
  manager.enableVerifier(true);
  manager.addPass(mlir::createCSEPass());
}
