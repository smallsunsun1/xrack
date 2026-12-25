#include "RewriteUtils.h"
#include "mlir/IR/IRMapping.h"
#include "xrack/Dialect/XR/Analysis/PropertyAnalysis.h"
#include "xrack/Dialect/XR/Transforms/Passes.h"
#include "llvm/ADT/DenseSet.h"
#include "llvm/ADT/StringSet.h"

namespace xrack::dialect {
#define GEN_PASS_DEF_XRBATCHSPATIALQUERIES
#define GEN_PASS_DEF_XRHOISTGAMEINVARIANTS
#include "xrack/Dialect/XR/Transforms/Passes.h.inc"

using namespace ::mlir;

namespace {
bool stored(ReadOp read, const PropertyAnalysis &properties) {
  auto p = properties.resolve(read);
  return p && p.getVisibility() == "private" &&
         p.getMode().value_or("") != "formula" &&
         p.getAlias().value_or("") != "true";
}

// Only copy scalar inputs or handles whose evaluation cannot call back into
// the game. Locals outside this loop have already taken their snapshot.
bool stableLeaf(Value v, ForOp loop, const PropertyAnalysis &properties) {
  auto *op = v.getDefiningOp();
  if (auto read = dyn_cast_or_null<ReadOp>(op))
    return stored(read, properties);
  return isa_and_nonnull<LiteralOp, ParamOp>(op) ||
         (isa_and_nonnull<LocalOp>(op) && !loop->isAncestor(op));
}

// Match the entire reduction. In particular reject an additional statement
// in either block, even if it has no SSA result.
bool batch(ForOp loop, const PropertyAnalysis &properties, IRRewriter &rw) {
  if (!isa<RecordListType>(loop.getModel().getType()))
    return false;
  Block &body = loop.getBody().front();
  auto guard = dyn_cast_or_null<IfOp>(body.back().getPrevNode());
  if (!guard || !guard.getElseBody().front().without_terminator().empty())
    return false;
  Block &yes = guard.getThenBody().front();
  auto store = dyn_cast_or_null<StoreLocalOp>(yes.back().getPrevNode());
  if (!store || !isa<IntType>(store.getTarget().getType()) ||
      loop->isAncestor(store.getTarget().getDefiningOp()))
    return false;
  auto add = store.getInput().getDefiningOp<BinaryOp>();
  if (!add || add.getValue() != "+" || add.getLhs() != store.getTarget() ||
      !isIntLiteral(add.getRhs(), 1))
    return false;
  for (Operation &op : yes.without_terminator())
    if (&op != store.getOperation() && !isExpression(op))
      return false;

  Value condition = guard.getCondition();
  bool negate = false;
  if (auto unary = condition.getDefiningOp<UnaryOp>();
      unary && unary.getValue() == "!") {
    negate = true;
    condition = unary.getInput();
  }
  auto cmp = condition.getDefiningOp<BinaryOp>();
  if (!cmp || !isIntLiteral(cmp.getRhs(), 0))
    return false;
  bool empty = cmp.getValue() == "==";
  if (!empty && cmp.getValue() != ">" && cmp.getValue() != "!=")
    return false;
  auto query = cmp.getLhs().getDefiningOp<PhysicsFunctionOp>();
  LocalOp hit;
  if (auto projection = cmp.getLhs().getDefiningOp<PhysicsHit3DFieldOp>()) {
    // A ray hit used exclusively as a boolean needs no nearest-hit payload.
    if (projection.getValue() != "body")
      return false;
    hit = projection.getInput().getDefiningOp<LocalOp>();
    if (!hit || hit->getBlock() != &body || !hit.getResult().hasOneUse())
      return false;
    query = hit.getInput().getDefiningOp<PhysicsFunctionOp>();
    if (!query || query.getValue() != "ray-cast")
      return false;
  } else {
    if (!query || (query.getValue() != "shape-overlap" &&
                   query.getValue() != "ray-cast-all"))
      return false;
    auto cap = query->getAttrOfType<IntegerAttr>("xr.count_limit");
    if (!cap || cap.getInt() != 1)
      return false;
  }
  for (Operation &op : body.without_terminator())
    if (&op != guard.getOperation() && (!hit || &op != hit.getOperation()) &&
        !isExpression(op))
      return false;
  if (query.getInputs().size() != 7)
    return false;
  auto field = query.getInputs()[1].getDefiningOp<GetFieldOp>();
  if (!field)
    return false;
  auto row = field.getInput().getDefiningOp<LoopParamOp>();
  if (!row || row.getValue() != loop.getItem() ||
      row->getParentOp() != loop.getOperation())
    return false;
  for (auto [i, input] : llvm::enumerate(query.getInputs()))
    if (i != 1 && !stableLeaf(input, loop, properties))
      return false;

  rw.setInsertionPoint(loop);
  SmallVector<Value> operands{loop.getModel()};
  IRMapping mapping;
  for (auto [i, input] : llvm::enumerate(query.getInputs())) {
    if (i == 1)
      continue;
    if (loop->isAncestor(input.getDefiningOp()) && !mapping.contains(input))
      rw.clone(*input.getDefiningOp(), mapping);
    operands.push_back(mapping.lookupOrDefault(input));
  }
  auto type = store.getTarget().getType();
  auto result = SpatialBatchOp::create(
      rw, query.getLoc(), type, operands[0], operands[1], operands[2],
      operands[3], operands[4], operands[5], operands[6],
      empty != negate ? "empty" : "any", field.getValue());
  auto sum = BinaryOp::create(rw, add.getLoc(), type, store.getTarget(),
                              result.getResult(), "+");
  StoreLocalOp::create(rw, store.getLoc(), store.getTarget(), sum.getResult());
  rw.eraseOp(loop);
  return true;
}

struct BatchSpatialQueries
    : impl::XrBatchSpatialQueriesBase<BatchSpatialQueries> {
  void runOnOperation() override {
    IRRewriter rw(&getContext());
    bool changed = false;
    getOperation().walk([&](ForOp loop) {
      if (isa<RecordListType>(loop.getModel().getType()))
        changed |= batch(loop, getAnalysis<PropertyAnalysis>(), rw);
    });
    if (!changed)
      markAllAnalysesPreserved();
  }
};

// Strict expressions only. Do not speculate across short circuit operators,
// division traps, early exits, calls, property writes or model edits.
bool strict(Operation *op) {
  if (auto b = dyn_cast<BinaryOp>(op))
    return b.getValue() != "&&" && b.getValue() != "||" &&
           b.getValue() != "/" && b.getValue() != "%";
  return isa<LiteralOp, ParamOp, LoopParamOp, ReadOp, GetFieldOp, UnaryOp,
             CastOp, MathFunctionOp, SpatialNormOp, SpatialFiniteOp,
             ModelCountOp, ModelIsEmptyOp, ModelIndexOfOp>(op);
}

struct HoistGameInvariants
    : impl::XrHoistGameInvariantsBase<HoistGameInvariants> {
  void runOnOperation() override {
    IRRewriter rw(&getContext());
    llvm::StringSet<> names;
    SmallVector<ForOp> loops;
    getOperation().walk([&](Operation *op) {
      if (auto loop = dyn_cast<ForOp>(op)) {
        if (isa<IntType>(loop.getModel().getType()) &&
            isa_and_nonnull<ParamOp, LocalOp, LiteralOp>(
                loop.getModel().getDefiningOp()) &&
            !isIntLiteral(loop.getModel(), 1))
          loops.push_back(loop);
        names.insert(loop.getItem());
        names.insert(loop.getIndex());
      }
      if (isa<LocalOp, VariableOp>(op))
        names.insert(op->getAttrOfType<StringAttr>("name").getValue());
      if (isa<ParamOp, LoopParamOp>(op))
        names.insert(op->getAttrOfType<StringAttr>("value").getValue());
    });
    unsigned next = 0;
    for (auto loop : loops) {
      Block &body = loop.getBody().front();
      llvm::DenseSet<Value> invariant;
      SmallVector<Operation *> candidates;
      bool valid = true;
      for (Operation &op : body.without_terminator()) {
        if (!isa<StoreLocalOp, LocalOp>(op) && !strict(&op)) {
          valid = false;
          break;
        }
        bool fixed = true;
        for (auto input : op.getOperands()) {
          auto *def = input.getDefiningOp();
          if (!def || (def->getBlock() != &body &&
                       !isa<LiteralOp, LocalOp, ParamOp, VariableOp>(def))) {
            valid = false;
            break;
          }
          if (!invariant.contains(input) &&
              !stableLeaf(input, loop, getAnalysis<PropertyAnalysis>()))
            fixed = false;
        }
        if (!valid)
          break;
        if (isa<StoreLocalOp, LocalOp, LoopParamOp>(op))
          continue;
        if (auto read = dyn_cast<ReadOp>(op);
            read && !stored(read, getAnalysis<PropertyAnalysis>())) {
          valid = false;
          break;
        }
        if (!fixed)
          continue;
        invariant.insert(op.getResult(0));
        // Reading a field of a stored tuning record can materialize the
        // whole record on each iteration. Only scalar projections of stable
        // snapshots qualify. The loop-entry guard below preserves zero trips.
        auto field = dyn_cast<GetFieldOp>(op);
        bool project = field && isa<RecordType>(field.getInput().getType());
        if ((project || isa<MathFunctionOp, SpatialNormOp, SpatialFiniteOp,
                            ModelCountOp, ModelIsEmptyOp, ModelIndexOfOp>(op)) &&
            isa<IntType, FloatType, BoolType>(op.getResult(0).getType()))
          candidates.push_back(&op);
      }
      if (!valid || candidates.empty())
        continue;
      rw.setInsertionPoint(loop);
      IRMapping mapping;
      auto zero =
          LiteralOp::create(rw, loop.getLoc(), loop.getModel().getType(), "0");
      auto enters =
          BinaryOp::create(rw, loop.getLoc(), BoolType::get(&getContext()),
                           loop.getModel(), zero.getResult(), ">");
      llvm::DenseSet<Operation *> needed;
      SmallVector<Operation *> pending = candidates;
      while (!pending.empty()) {
        auto *op = pending.pop_back_val();
        if (needed.insert(op).second)
          for (auto input : op->getOperands())
            if (input.getDefiningOp()->getBlock() == &body)
              pending.push_back(input.getDefiningOp());
      }
      for (Operation &op : body.without_terminator()) {
        if (!needed.contains(&op))
          continue;
        auto *copy = rw.clone(op, mapping);
        if (!llvm::is_contained(candidates, &op))
          continue;
        auto type = op.getResult(0).getType();
        auto fallback = LiteralOp::create(rw, op.getLoc(), type,
                                          isa<BoolType>(type) ? "false" : "0");
        auto value =
            SelectOp::create(rw, op.getLoc(), type, enters.getResult(),
                             copy->getResult(0), fallback.getResult(), "");
        std::string name;
        do {
          name = "xr_invariant_" + std::to_string(next++);
        } while (!names.insert(name).second);
        auto local =
            LocalOp::create(rw, op.getLoc(), type, value.getResult(), name);
        local->setAttr("xr.loop_invariant",
                       rw.getStringAttr(op.getName().getStringRef()));
        mapping.map(op.getResult(0), local.getResult());
      }
      for (auto *op : candidates)
        op->getResult(0).replaceAllUsesWith(mapping.lookup(op->getResult(0)));
    }
    if (!next)
      markAllAnalysesPreserved();
  }
};
} // namespace
} // namespace xrack::dialect
