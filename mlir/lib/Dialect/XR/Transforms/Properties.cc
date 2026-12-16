#include "mlir/IR/Iterators.h"
#include "mlir/IR/PatternMatch.h"
#include "mlir/Interfaces/SideEffectInterfaces.h"
#include "xrack/Dialect/XR/Analysis/PropertyAnalysis.h"
#include "xrack/Dialect/XR/IR/XrackDialect.h"
#include "xrack/Dialect/XR/Transforms/Passes.h"
#include "llvm/ADT/DenseMap.h"
#include "llvm/ADT/DenseSet.h"
#include "llvm/ADT/STLExtras.h"
#include "llvm/ADT/SetVector.h"
#include "llvm/ADT/StringMap.h"

namespace xrack::dialect {
#define GEN_PASS_DEF_XRCOLLAPSEPRIVATEALIASES
#define GEN_PASS_DEF_XRPRUNEEXPRESSIONS
#define GEN_PASS_DEF_XRREMOVEUNUSEDPROPERTIES
#include "xrack/Dialect/XR/Transforms/Passes.h.inc"

using namespace ::mlir;

namespace {
struct CollapsePrivateAliases
    : impl::XrCollapsePrivateAliasesBase<CollapsePrivateAliases> {
  void runOnOperation() override {
    bool changed = false;
    for (auto component : getOperation().getOps<ComponentOp>()) {
      llvm::StringMap<PropertyOp> properties;
      for (auto property : component.getBody().front().getOps<PropertyOp>())
        properties.try_emplace(property.getName(), property);

      llvm::StringMap<StringAttr> aliases;
      for (const auto &entry : properties) {
        auto property = entry.second;
        if (property.getVisibility() != "private" ||
            property.getAlias().value_or("") != "true")
          continue;
        auto target = property.getInitial().getDefiningOp<ReadOp>();
        if (target && target.getOwner().value_or("root") == "root" &&
            properties.contains(target.getValue()))
          aliases.try_emplace(property.getName(), target.getValueAttr());
      }
      if (aliases.empty())
        continue;

      llvm::StringMap<StringAttr> resolved;
      for (const auto &entry : aliases) {
        llvm::SmallVector<llvm::StringRef, 4> path;
        llvm::DenseSet<llvm::StringRef> visiting;
        auto current = entry.getKey();
        StringAttr terminal;
        while (true) {
          if (auto known = resolved.find(current); known != resolved.end()) {
            terminal = known->second;
            break;
          }
          auto alias = aliases.find(current);
          if (alias == aliases.end()) {
            if (auto property = properties.lookup(current);
                property && property.getAlias().value_or("") != "true")
              terminal = StringAttr::get(&getContext(), current);
            break;
          }
          if (!visiting.insert(current).second)
            break;
          path.push_back(current);
          current = alias->second.getValue();
        }
        for (auto name : path)
          resolved.try_emplace(name, terminal);
      }

      // Public aliases and links retain their declaration; only the local
      // property operand changes to name the same backing storage directly.
      component.walk([&](ReadOp read) {
        if (read.getOwner().value_or("root") == "root")
          if (auto terminal = resolved.lookup(read.getValue()))
            read.setValueAttr(terminal);
      });
      component.walk([&](AssignOp assign) {
        if (assign.getOwner().value_or("root") == "root")
          if (auto terminal = resolved.lookup(assign.getName()))
            assign.setNameAttr(terminal);
      });
      for (const auto &entry : resolved)
        if (entry.second) {
          properties.lookup(entry.getKey()).erase();
          changed = true;
        }
    }
    if (!changed)
      markAllAnalysesPreserved();
  }
};

bool unusedExpression(Operation *op) {
  return op && op->use_empty() && (isExpression(*op) || isa<StateSelectOp>(op));
}

struct RemoveUnusedProperties
    : impl::XrRemoveUnusedPropertiesBase<RemoveUnusedProperties> {
  void runOnOperation() override {
    const auto &properties = getAnalysis<PropertyAnalysis>();
    llvm::DenseMap<Operation *, size_t> readCounts;
    getOperation()->walk([&](ReadOp read) {
      if (auto property = properties.resolve(read))
        ++readCounts[property];
    });

    // Property initializers are lazy in both backends. Once the last read of
    // a private binding is gone, its initializer cannot run. Follow released
    // SSA uses and named property reads together to remove whole chains.
    llvm::SmallSetVector<Operation *, 16> pending;
    auto scheduleProperty = [&](PropertyOp property) {
      if (properties.isImmutablePrivate(property) && !readCounts.lookup(property))
        pending.insert(property);
    };
    getOperation()->walk([&](PropertyOp property) { scheduleProperty(property); });
    if (pending.empty()) {
      markAllAnalysesPreserved();
      return;
    }
    while (!pending.empty()) {
      auto *op = pending.pop_back_val();
      if (auto read = dyn_cast<ReadOp>(op)) {
        if (auto property = properties.resolve(read)) {
          --readCounts[property];
          scheduleProperty(property);
        }
      }
      llvm::SmallVector<Value> operands(op->getOperands());
      op->erase();
      for (auto operand : operands)
        if (auto *definition = operand.getDefiningOp(); unusedExpression(definition))
          pending.insert(definition);
    }
  }
};

struct PruneExpressions : impl::XrPruneExpressionsBase<PruneExpressions> {
  void runOnOperation() override {
    // XR scopes have one block. Visit users before definitions, including uses
    // in nested scopes, so dead expression trees disappear in a single walk.
    bool changed = false;
    getOperation()->walk<WalkOrder::PostOrder, ReverseIterator>(
        [&](Operation *op) {
          // These expressions are lowered at their use sites. An unused xr.call
          // never executes; standalone calls are represented by xr.invoke.
          if (unusedExpression(op)) {
            op->erase();
            changed = true;
          }
        });
    if (!changed)
      markAllAnalysesPreserved();
  }
};
} // namespace
} // namespace xrack::dialect
