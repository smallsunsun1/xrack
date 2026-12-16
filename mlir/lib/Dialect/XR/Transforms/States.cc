#include "RewriteUtils.h"
#include "mlir/IR/PatternMatch.h"
#include "xrack/Dialect/XR/IR/XrackDialect.h"
#include "xrack/Dialect/XR/Transforms/Passes.h"
#include "llvm/ADT/DenseMap.h"
#include "llvm/ADT/STLExtras.h"
#include "llvm/ADT/StringSwitch.h"
#include <tuple>

namespace xrack::dialect {
#define GEN_PASS_DEF_XRPRUNECONSTANTSTATES
#define GEN_PASS_DEF_XRSIMPLIFYSTATETRANSITIONS
#define GEN_PASS_DEF_XRMERGESTATECASES
#define GEN_PASS_DEF_XRMATERIALIZESTATICSTATES
#include "xrack/Dialect/XR/Transforms/Passes.h.inc"

using namespace ::mlir;

namespace {
struct PruneConstantStates
    : impl::XrPruneConstantStatesBase<PruneConstantStates> {
  void runOnOperation() override {
    bool changed = false;
    getOperation()->walk([&](StateSelectOp selector) {
      llvm::SmallVector<Operation *> users;
      for (auto &use : selector.getResult().getUses()) {
        auto *user = use.getOwner();
        // These ops put the selector first. Its numeric value can also be
        // consumed by hand-written IR, where renumbering would change data.
        if (use.getOperandNumber() != 0 ||
            !isa<StateSetOp, InstanceStateOp, StateTimingOp>(user))
          return;
        users.push_back(user);
      }
      llvm::SmallVector<int64_t> indices;
      llvm::SmallVector<Value> conditions;
      llvm::SmallVector<Attribute> names;
      bool unconditional = false;
      for (auto [condition, name] :
           llvm::zip_equal(selector.getConditions(), selector.getNames())) {
        if (unconditional || isBoolLiteral(condition, false)) {
          indices.push_back(-1);
        } else {
          indices.push_back(conditions.size());
          conditions.push_back(condition);
          names.push_back(name);
          unconditional = isBoolLiteral(condition, true);
        }
      }
      if (conditions.size() == indices.size())
        return;
      changed = true;
      Builder builder(&getContext());
      for (auto *user : users) {
        auto index = user->getAttrOfType<IntegerAttr>("case_index").getInt();
        if (indices[index] < 0)
          user->erase();
        else
          user->setAttr("case_index",
                        builder.getI64IntegerAttr(indices[index]));
      }
      if (conditions.empty()) {
        selector.erase();
      } else {
        selector.getConditionsMutable().assign(conditions);
        selector.setNamesAttr(builder.getArrayAttr(names));
      }
    });
    if (!changed)
      markAllAnalysesPreserved();
  }
};

struct SimplifyStateTransitions
    : impl::XrSimplifyStateTransitionsBase<SimplifyStateTransitions> {
  void runOnOperation() override {
    bool changed = false;
    getOperation()->walk([&](StateTimingOp timing) {
      auto enabled = timing.getEnabled();
      // Both backends evaluate enabled before duration. A disabled timing
      // contributes no entry or exit animation to the selected state.
      if (enabled && isBoolLiteral(enabled, false)) {
        timing.erase();
        changed = true;
      } else if (enabled && isBoolLiteral(enabled, true)) {
        timing.getEnabledMutable().clear();
        changed = true;
      }
    });
    if (!changed)
      markAllAnalysesPreserved();
  }
};

Value joinStateConditions(ValueRange conditions, IRRewriter &rewriter,
                          Location loc) {
  if (conditions.size() == 1)
    return conditions.front();
  // Balance large groups while retaining left-to-right short-circuit order.
  auto midpoint = conditions.size() / 2;
  auto left = joinStateConditions(conditions.take_front(midpoint), rewriter, loc);
  auto right = joinStateConditions(conditions.drop_front(midpoint), rewriter, loc);
  return BinaryOp::create(rewriter, loc, left.getType(), left, right, "||")
      .getResult();
}

struct MergeStateCases : impl::XrMergeStateCasesBase<MergeStateCases> {
  void runOnOperation() override {
    IRRewriter rewriter(&getContext());
    bool changed = false;
    getOperation()->walk([&](StateSelectOp selector) {
      using Target = std::tuple<Operation *, OperationName, StringAttr>;
      struct Case {
        llvm::DenseMap<Target, Value> overrides;
        llvm::SmallVector<Operation *, 2> users;
      };
      auto conditions = selector.getConditions();
      if (conditions.size() < 2)
        return;
      llvm::SmallVector<Case> cases(conditions.size());
      for (auto &use : selector.getResult().getUses()) {
        auto *user = use.getOwner();
        // Transition tracking and ordinary SSA consumers observe the case
        // index itself. A group containing either must keep its cases apart.
        if (use.getOperandNumber() != 0 || !isa<StateSetOp, InstanceStateOp>(user))
          return;
        auto index = user->getAttrOfType<IntegerAttr>("case_index").getInt();
        auto name = user->getAttrOfType<StringAttr>("name");
        auto &entry = cases[index];
        entry.overrides.try_emplace(Target(user->getParentOp(), user->getName(), name),
                                    user->getOperand(1));
        entry.users.push_back(user);
      }

      llvm::SmallVector<Value> mergedConditions;
      llvm::SmallVector<Attribute> mergedNames;
      rewriter.setInsertionPoint(selector);
      for (size_t start = 0; start < cases.size();) {
        size_t end = start + 1;
        while (end < cases.size() && cases[end].overrides == cases[start].overrides)
          ++end;
        if (mergedConditions.size() != start) {
          auto index = rewriter.getI64IntegerAttr(mergedConditions.size());
          for (auto *user : cases[start].users)
            user->setAttr("case_index", index);
        }
        for (size_t duplicate = start + 1; duplicate < end; ++duplicate)
          for (auto *user : cases[duplicate].users)
            rewriter.eraseOp(user);
        mergedConditions.push_back(joinStateConditions(
            conditions.slice(start, end - start), rewriter, selector.getLoc()));
        mergedNames.push_back(selector.getNames()[start]);
        start = end;
      }
      if (mergedConditions.size() != cases.size()) {
        selector.getConditionsMutable().assign(mergedConditions);
        selector.setNamesAttr(rewriter.getArrayAttr(mergedNames));
        changed = true;
      }
    });
    if (!changed)
      markAllAnalysesPreserved();
  }
};

bool canMaterializeState(StateSetOp state) {
  if (!state.getInput().getDefiningOp<LiteralOp>())
    return false;
  auto *owner = state->getParentOp();
  // Keep properties whose storage or effective value can also change via
  // a control, component input or layout feedback on their normal path.
  auto name = state.getName();
  if (llvm::StringSwitch<bool>(name)
          .Cases({"x", "y", "width", "height", "min-width", "max-width",
                  "min-height", "max-height", "preferred-width",
                  "preferred-height", "horizontal-stretch", "vertical-stretch",
                  "row", "col", "rowspan", "colspan", "z", "opacity"}, true)
          .Default(false))
    return isa<ElementOp, InstanceOp>(owner);

  auto element = dyn_cast<ElementOp>(owner);
  if (!element)
    return false;
  auto kind = element.getItemKind();
  return (kind == ItemKind::Rectangle && name == "background") ||
         ((kind == ItemKind::Text || kind == ItemKind::Label) &&
          (name == "text" || name == "color"));
}

template <typename Binding>
void materializeState(IRRewriter &rewriter, StateSetOp state) {
  auto &body = state->getParentOp()->getRegion(0).front();
  for (auto binding : llvm::make_early_inc_range(body.getOps<Binding>()))
    if (binding.getName() == state.getName())
      rewriter.eraseOp(binding);
  rewriter.setInsertionPoint(state);
  rewriter.replaceOpWithNewOp<Binding>(state, state.getInput(), state.getNameAttr(), StringAttr{});
}

struct MaterializeStaticStates
    : impl::XrMaterializeStaticStatesBase<MaterializeStaticStates> {
  void runOnOperation() override {
    IRRewriter rewriter(&getContext());
    bool changed = false;
    llvm::SmallVector<StateSelectOp> selectors;
    getOperation()->walk(
        [&](StateSelectOp selector) { selectors.push_back(selector); });
    for (auto selector : selectors) {
      auto conditions = selector.getConditions();
      if (conditions.size() != 1 || !isBoolLiteral(conditions.front(), true))
        continue;
      llvm::SmallVector<StateSetOp> overrides;
      bool supported = true;
      for (auto &use : selector.getResult().getUses()) {
        auto state = dyn_cast<StateSetOp>(use.getOwner());
        if (use.getOperandNumber() != 0 || !state || !canMaterializeState(state)) {
          supported = false;
          break;
        }
        overrides.push_back(state);
      }
      if (!supported)
        continue;
      for (auto state : overrides) {
        if (isa<InstanceOp>(state->getParentOp()))
          materializeState<LayoutBindOp>(rewriter, state);
        else
          materializeState<BindOp>(rewriter, state);
      }
      rewriter.eraseOp(selector);
      changed = true;
    }
    if (!changed)
      markAllAnalysesPreserved();
  }
};
} // namespace
} // namespace xrack::dialect
