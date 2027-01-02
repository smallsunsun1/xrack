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

// Local hints depend on the component's own expressions and static layout.
void buildLocalVisualPlanning(OpPassManager &passes) {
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
}

// Shared subtree group numbers depend on module traversal order.
void buildSharedVisualPlanning(OpPassManager &passes) {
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

// This prefix reads only the component being rewritten and record schemas.
// Keep module-wide plans and any new cross-component analyses in the suffix.
void buildComponentPipeline(OpPassManager &passes) {
  buildEarlySimplification(passes);
  buildGameSpecialization(passes);
  buildStateSimplification(passes);
  buildLoopPlanning(passes);
  buildLocalVisualPlanning(passes);
}

void buildPlanningPipeline(OpPassManager &passes) {
  buildSharedVisualPlanning(passes);
  buildCleanup(passes);
}

void buildPipeline(OpPassManager &passes) {
  buildComponentPipeline(passes);
  buildPlanningPipeline(passes);
}
} // namespace xrack::dialect
