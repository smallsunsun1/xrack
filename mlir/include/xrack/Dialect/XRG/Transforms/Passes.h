#pragma once
#include "mlir/Pass/Pass.h"
#include <memory>

namespace xrg {
std::unique_ptr<mlir::Pass> createSchedulePass();
std::unique_ptr<mlir::Pass> createSpecializeReceiverPass();
std::unique_ptr<mlir::Pass> createFoldImagesPass();
std::unique_ptr<mlir::Pass> createFuseImagesPass();
std::unique_ptr<mlir::Pass> createScheduleImagesPass();
std::unique_ptr<mlir::Pass> createAssignImagesPass();
std::unique_ptr<mlir::Pass> createFilterChainsPass();
std::unique_ptr<mlir::Pass> createRemoveOverwritesPass();
std::unique_ptr<mlir::Pass> createMergeComputePass();
std::unique_ptr<mlir::Pass> createFuseHistoryPass();
std::unique_ptr<mlir::Pass> createHoistAlbedoPass();
std::unique_ptr<mlir::Pass> createAssignScratchPass();
} // namespace xrg
