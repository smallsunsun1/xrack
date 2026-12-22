#include "RewriteUtils.h"
#include "xrack/Dialect/XR/Analysis/PropertyAnalysis.h"
#include "xrack/Dialect/XR/Transforms/Passes.h"
#include "llvm/ADT/DenseSet.h"
#include "llvm/ADT/StringMap.h"
#include "llvm/ADT/Twine.h"
#include "llvm/Support/JSON.h"

namespace xrack::dialect {
#define GEN_PASS_DEF_XRSPECIALIZEGAMEDISPATCH
#define GEN_PASS_DEF_XRPRUNESTATICACTIONS
#include "xrack/Dialect/XR/Transforms/Passes.h.inc"

using namespace ::mlir;

namespace {
// Pure constructors can still contain calls, mutable models or trapping
// arithmetic. Only share a closed tree of immutable values.
bool constantTree(Value value, llvm::DenseSet<Value> &known) {
  if (known.contains(value))
    return true;
  Operation *op = value.getDefiningOp();
  if (!isa_and_nonnull<LiteralOp, EnumConstructOp, MakeRecordOp>(op))
    return false;
  if (isa<LiteralOp>(op) &&
      !isa<BoolType, IntType, FloatType, StringType, LengthType, PercentType,
           ColorType>(value.getType()))
    return false;
  for (Value input : op->getOperands())
    if (!constantTree(input, known))
      return false;
  known.insert(value);
  return true;
}

std::optional<llvm::json::Value> schema(ModuleOp module, Value subject) {
  auto type = cast<RecordType>(subject.getType());
  auto decl = module.lookupSymbol<RecordDeclOp>(type.getName());
  if (!decl || !decl.getVariantPayloads())
    return std::nullopt;
  auto parsed = llvm::json::parse(*decl.getVariantPayloads());
  if (!parsed) {
    llvm::consumeError(parsed.takeError());
    return std::nullopt;
  }
  return std::move(*parsed);
}

// The declaration specifies the binding order. A named constructor may
// evaluate its arguments in a different order.
bool mapPayload(ModuleOp module, EnumConstructOp make, EnumCaseOp arm,
                llvm::StringMap<Value> &bindings) {
  if (make.getPayload().empty())
    return true;
  auto parsed = schema(module, make.getResult());
  auto *variants = parsed ? parsed->getAsArray() : nullptr;
  if (!variants || make.getTag() >= variants->size())
    return false;
  auto *variant = (*variants)[make.getTag()].getAsObject();
  auto *fields = variant ? variant->getArray("fields") : nullptr;
  if (!fields || fields->size() != make.getPayload().size())
    return false;
  llvm::StringMap<Value> byName;
  for (auto [field, value] :
       llvm::zip_equal(make.getFields(), make.getPayload()))
    byName[cast<StringAttr>(field).getValue()] = value;
  for (auto [index, field] : llvm::enumerate(*fields)) {
    auto *object = field.getAsObject();
    auto name = object ? object->getString("name") : std::nullopt;
    if (!name || !byName.count(*name))
      return false;
    bindings[(arm.getName() + "_" + llvm::Twine(index)).str()] =
        byName.lookup(*name);
  }
  return true;
}

bool specialize(EnumMatchOp match, ModuleOp module,
                const PropertyAnalysis &properties, IRRewriter &rewriter) {
  Value subject = match.getSubject();
  if (auto read = subject.getDefiningOp<ReadOp>()) {
    auto property = properties.resolve(read);
    if (!properties.isImmutablePrivate(property))
      return false;
    subject = property.getInitial();
  }
  if (auto local = subject.getDefiningOp<LocalOp>())
    subject = local.getInput();
  auto make = subject.getDefiningOp<EnumConstructOp>();
  llvm::DenseSet<Value> known;
  if (!make || !constantTree(subject, known))
    return false;
  for (auto arm : match.getBody().front().getOps<EnumCaseOp>()) {
    if (arm.getOrdinal() != make.getTag())
      continue;
    llvm::StringMap<Value> bindings;
    if (!mapPayload(module, make, arm, bindings))
      return false;
    Block &block = arm.getBody().front();
    block.walk([&](EnumParameterOp param) {
      Value replacement = bindings.lookup(param.getValue());
      if (!replacement)
        return;
      // A nested match may have captured this arm's binding. Respect any
      // closer case with the same scope in a hand-written MLIR module.
      for (auto *parent = param->getParentOp(); parent != arm.getOperation();
           parent = parent->getParentOp()) {
        auto nested = dyn_cast<EnumCaseOp>(parent);
        if (nested && nested.getName() == arm.getName())
          return;
      }
      rewriter.replaceOp(param, replacement);
    });
    auto yield = cast<EnumResultOp>(block.back().getPrevNode());
    Value result = yield.getInput();
    rewriter.eraseOp(yield);
    rewriter.eraseOp(&block.back());
    rewriter.inlineBlockBefore(&block, match);
    rewriter.replaceOp(match, result);
    return true;
  }
  return false;
}

Value armResult(EnumCaseOp arm) {
  return cast<EnumResultOp>(arm.getBody().front().back().getPrevNode())
      .getInput();
}

// A signal or a finished animation is often compared by nesting two
// exhaustive matches. Only lower the exact equality matrix, including the
// payload comparison on every diagonal that carries data.
bool foldEventEquality(EnumMatchOp outer, ModuleOp module,
                       IRRewriter &rewriter) {
  auto lhs = outer.getSubject().getDefiningOp<ParamOp>();
  if (!lhs || !isa<BoolType>(outer.getResult().getType()))
    return false;
  auto arms = outer.getBody().front().getOps<EnumCaseOp>();
  if (!llvm::all_of(arms, [](EnumCaseOp arm) {
        return bool(armResult(arm).getDefiningOp<EnumMatchOp>());
      }))
    return false;
  auto parsed = schema(module, outer.getSubject());
  auto *variants = parsed ? parsed->getAsArray() : nullptr;
  if (!variants)
    return false;
  ParamOp rhs;
  for (auto row : arms) {
    auto inner = armResult(row).getDefiningOp<EnumMatchOp>();
    auto subject = inner.getSubject().getDefiningOp<ParamOp>();
    if (!subject ||
        inner.getSubject().getType() != outer.getSubject().getType() ||
        (rhs && rhs.getValue() != subject.getValue()))
      return false;
    rhs = subject;
    if (row.getOrdinal() >= variants->size())
      return false;
    auto *variant = (*variants)[row.getOrdinal()].getAsObject();
    auto *fields = variant ? variant->getArray("fields") : nullptr;
    if (!fields || fields->size() > 1)
      return false;
    for (auto column : inner.getBody().front().getOps<EnumCaseOp>()) {
      Value value = armResult(column);
      if (row.getOrdinal() != column.getOrdinal()) {
        if (!isBoolLiteral(value, false))
          return false;
      } else if (fields->empty()) {
        if (!isBoolLiteral(value, true))
          return false;
      } else {
        auto equal = value.getDefiningOp<BinaryOp>();
        if (!equal || equal.getValue() != "==" ||
            !isa<StringType, IntType, BoolType>(equal.getLhs().getType()) ||
            row.getName() == column.getName())
          return false;
        auto left = equal.getLhs().getDefiningOp<EnumParameterOp>();
        auto right = equal.getRhs().getDefiningOp<EnumParameterOp>();
        if (!left || !right ||
            left.getValue() != (row.getName() + "_0").str() ||
            right.getValue() != (column.getName() + "_0").str())
          return false;
      }
    }
  }
  if (!rhs)
    return false;
  rewriter.setInsertionPoint(outer);
  Value right = rewriter.clone(*rhs.getOperation())->getResult(0);
  rewriter.replaceOpWithNewOp<BinaryOp>(outer, outer.getResult().getType(),
                                        outer.getSubject(), right, "==");
  return true;
}

// Give the standard MLIR CSE pass a common block for equal result trees.
// Keep all dynamic work inside the arm, including calls with equal spellings.
bool shareResults(EnumMatchOp match) {
  llvm::DenseSet<Value> known;
  bool changed = false;
  for (auto arm : match.getBody().front().getOps<EnumCaseOp>()) {
    Block &block = arm.getBody().front();
    auto yield = cast<EnumResultOp>(block.back().getPrevNode());
    if (!constantTree(yield.getInput(), known))
      continue;
    for (Operation &op : llvm::make_early_inc_range(block)) {
      if (op.getNumResults() == 1 && known.contains(op.getResult(0))) {
        if (isa<MakeRecordOp>(op))
          op.setAttr("xr.constant_decision",
                     StringAttr::get(op.getContext(), "true"));
        op.moveBefore(match);
        changed = true;
      }
    }
  }
  return changed;
}

struct SpecializeGameDispatch
    : impl::XrSpecializeGameDispatchBase<SpecializeGameDispatch> {
  void runOnOperation() override {
    auto module = getOperation();
    IRRewriter rewriter(&getContext());
    bool selected = false, shared = false;
    module.walk([&](EnumMatchOp match) {
      if (foldEventEquality(match, module, rewriter) ||
          specialize(match, module, getAnalysis<PropertyAnalysis>(), rewriter))
        selected = true;
      else
        shared |= shareResults(match);
    });
    // A selected payload can expose arithmetic and guards to the next pass.
    if (selected &&
        failed(foldConstants(module, getAnalysis<PropertyAnalysis>())))
      signalPassFailure();
    else if (!selected && !shared)
      markAllAnalysesPreserved();
  }
};

struct PruneStaticActions : impl::XrPruneStaticActionsBase<PruneStaticActions> {
  void runOnOperation() override {
    IRRewriter rewriter(&getContext());
    bool changed = false;
    getOperation().walk([&](Operation *op) {
      if (auto branch = dyn_cast<IfOp>(op)) {
        auto condition = branch.getCondition();
        bool takeThen = isBoolLiteral(condition, true);
        if (!takeThen && !isBoolLiteral(condition, false))
          return;
        Block &body =
            (takeThen ? branch.getThenBody() : branch.getElseBody()).front();
        rewriter.eraseOp(&body.back());
        rewriter.inlineBlockBefore(&body, branch);
      } else if (auto loop = dyn_cast<ForOp>(op)) {
        Value model = loop.getModel();
        auto *list = model.getDefiningOp();
        if (!isIntLiteral(model, 0) &&
            !(isa_and_nonnull<RecordArrayOp, IntArrayOp, DateArrayOp, ArrayOp>(
                  list) &&
              list->getNumOperands() == 0))
          return;
      } else {
        return;
      }
      rewriter.eraseOp(op);
      changed = true;
    });
    if (!changed)
      markAllAnalysesPreserved();
  }
};
} // namespace
} // namespace xrack::dialect
