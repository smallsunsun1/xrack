#pragma once
#include "mlir/Pass/Pass.h"
#include <memory>

namespace xrs {
std::unique_ptr<mlir::Pass> createContractStencilPass();
std::unique_ptr<mlir::Pass> createSpecializePixelsPass();
std::unique_ptr<mlir::Pass> createFusePixelsPass();
std::unique_ptr<mlir::Pass> createTileFiltersPass();
} // namespace xrs
