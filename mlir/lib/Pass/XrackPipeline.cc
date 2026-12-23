#include "xrack/Pass/XrackPipeline.h"
#include "mlir/Pass/PassManager.h"
#include "mlir/Transforms/Passes.h"
#include "xrack/Dialect/XR/Transforms/Passes.h"

namespace xrack::dialect {
using namespace ::mlir;

void buildPipeline(OpPassManager &passes) {
  passes.addPass(createXrCollapsePrivateAliases());
  passes.addPass(createXrFoldConstants());
  passes.addPass(createXrSimplifyExpressions());
  passes.addPass(createXrFoldRecordProjections());
  passes.addPass(createXrSpecializeGameDispatch());
  passes.addPass(createXrPruneStaticActions());
  passes.addPass(createXrFuseGameLookups());
  passes.addPass(createXrSpecializeSpatialQueries());
  passes.addPass(createXrPlanSpatialLoops());
  passes.addPass(createXrFuseSpatialNorms());
  passes.addPass(createXrFuseSpatialGuards());
  passes.addPass(createXrSpecializeRotationTracks());
  passes.addPass(createXrSimplifyVisuals());
  passes.addPass(createCanonicalizerPass());
  passes.addPass(createCSEPass());
  passes.addPass(createXrPruneConstantStates());
  passes.addPass(createXrSimplifyStateTransitions());
  passes.addPass(createXrMergeStateCases());
  passes.addPass(createXrMaterializeStaticStates());
  passes.addPass(createXrPruneExpressions());
  // Inspect only live guard dependencies, after removing superseded
  // list-valued physics queries and discarded branch operands.
  passes.addPass(createXrHoistSpatialGuards());
  passes.addPass(createXrBatchSpatialQueries());
  passes.addPass(createXrHoistGameInvariants());
  passes.addPass(createXrRemoveUnusedProperties());
  passes.addPass(createXrSpecializeHiddenVisuals());

  passes.addPass(createXrSpecializeEmptyRepeats());
  passes.addPass(createXrPrecompileStaticPaths());
  passes.addPass(createXrPlanStaticGrid());
  passes.addPass(createXrCacheStaticGradients());
  passes.addPass(createXrPlanUpdateEffects());
  passes.addPass(createXrPlanFixedTextUpdates());
  passes.addPass(createXrPlanFixedImageUpdates());
  passes.addPass(createXrPlanStaticZOrder());
  passes.addPass(createXrPlanRepeatRows());
  passes.addPass(createXrCacheStaticSubtrees());
  passes.addPass(createXrSpecializeStaticRepeats());
  passes.addPass(createXrShareStaticSubtrees());

  passes.addPass(createXrHoistRepeatInvariants());
  passes.addPass(createXrHoistRepeatSubexpressions());
  passes.addPass(createXrShareVisualBindings());

  passes.addPass(createXrFuseStringConcats());
  passes.addPass(createXrPruneExpressions());
}
} // namespace xrack::dialect
