#include "xrack/Pass/XrackPipeline.h"
#include "mlir/Pass/PassManager.h"
#include "mlir/Transforms/Passes.h"
#include "xrack/Dialect/XR/Transforms/Passes.h"

namespace xrack::dialect {
using namespace ::mlir;

namespace {
// Expose constant values and record projections before matching queries.
void buildEarlySimplification(OpPassManager &passes) {
  passes.addPass(createXrCollapsePrivateAliases());
  passes.addPass(createXrFoldConstants());
  passes.addPass(createXrSimplifyExpressions());
  passes.addPass(createXrFoldRecordProjections());
}

// Specialize calls before pruning branches and canonicalizing SSA.
void buildGameSpecialization(OpPassManager &passes) {
  passes.addPass(createXrSpecializeGameDispatch());
  passes.addPass(createXrPruneStaticActions());
  passes.addPass(createXrFuseGameLookups());
  passes.addPass(createXrSpecializeSpatialQueries());
  passes.addPass(createXrPlanSpatialLoops());
  passes.addPass(createXrFuseSpatialNorms());
  passes.addPass(createXrFuseSpatialGuards());
  passes.addPass(createXrSpecializeRotationTracks());
}

// Drop superseded operands before computing live loop dependencies.
void buildStateSimplification(OpPassManager &passes) {
  passes.addPass(createXrSimplifyVisuals());
  passes.addPass(createCanonicalizerPass());
  passes.addPass(createCSEPass());
  passes.addPass(createXrPruneConstantStates());
  passes.addPass(createXrSimplifyStateTransitions());
  passes.addPass(createXrMergeStateCases());
  passes.addPass(createXrMaterializeStaticStates());
  passes.addPass(createXrPruneExpressions());
}

// Hoist guarded queries only after pruning dead expressions.
void buildLoopPlanning(OpPassManager &passes) {
  passes.addPass(createXrHoistSpatialGuards());
  passes.addPass(createXrBatchSpatialQueries());
  passes.addPass(createXrHoistGameInvariants());
}

// Plan effects and caches before hoisting repeat expressions.
void buildVisualPlanning(OpPassManager &passes) {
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
  passes.addPass(createXrPlanRenderTree());
}

// Finish with dead expression elimination.
void buildCleanup(OpPassManager &passes) {
  passes.addPass(createXrFuseStringConcats());
  passes.addPass(createXrPruneExpressions());
}

} // namespace

void buildPipeline(OpPassManager &passes) {
  buildEarlySimplification(passes);
  buildGameSpecialization(passes);
  buildStateSimplification(passes);
  buildLoopPlanning(passes);
  buildVisualPlanning(passes);
  buildCleanup(passes);
}
} // namespace xrack::dialect
