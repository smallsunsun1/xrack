#include "RewriteUtils.h"
#include "xrack/Dialect/XR/Analysis/PropertyAnalysis.h"
#include "xrack/Dialect/XR/Transforms/Passes.h"
#include "llvm/ADT/STLExtras.h"
#include <algorithm>
#include <limits>

namespace xrack::dialect {
#define GEN_PASS_DEF_XRSPECIALIZESPATIALQUERIES
#define GEN_PASS_DEF_XRPLANSPATIALLOOPS
#define GEN_PASS_DEF_XRHOISTSPATIALGUARDS
#include "xrack/Dialect/XR/Transforms/Passes.h.inc"

using namespace ::mlir;

namespace {
constexpr int64_t fullCount = std::numeric_limits<int64_t>::max();

PhysicsFunctionOp listQuery(Value value) {
  auto query = value.getDefiningOp<PhysicsFunctionOp>();
  if (!query || query->hasAttr("xr.count_limit") ||
      !isSpatialListQuery(query.getValue()))
    return {};
  return query;
}

// Saturating the count at k is legal only if every use has the same answer
// for k, k+1, ... . Equality must distinguish k from k+1 as well as k-1.
int64_t requiredCount(Value count, Operation *user) {
  auto compare = dyn_cast<BinaryOp>(user);
  if (!compare || !isa<BoolType>(compare.getResult().getType()))
    return fullCount;
  bool lhs = compare.getLhs() == count;
  auto other = lhs ? compare.getRhs() : compare.getLhs();
  auto literal = other.getDefiningOp<LiteralOp>();
  int64_t k;
  if (!literal || literal.getValue().getAsInteger(10, k) || k < 0 ||
      k == fullCount)
    return fullCount;
  auto op = compare.getValue();
  if (op == "==" || op == "!=" || op == (lhs ? ">" : "<") ||
      op == (lhs ? "<=" : ">="))
    return k + 1;
  if (op == (lhs ? "<" : ">") || op == (lhs ? ">=" : "<="))
    return std::max<int64_t>(1, k);
  return fullCount;
}

struct SpecializeSpatialQueries
    : impl::XrSpecializeSpatialQueriesBase<SpecializeSpatialQueries> {
  void runOnOperation() override {
    IRRewriter rewriter(&getContext());
    auto integer = IntType::get(&getContext());
    bool changed = false;
    // XR expressions execute at use sites. Rewrite each demand independently
    // and keep calls, short circuits and writes at their original sites.
    // In particular, don't bypass an explicit local that took a list snapshot.
    getOperation().walk([&](Operation *op) {
      if (auto at = dyn_cast<ModelAtOp>(op)) {
        auto query = listQuery(at.getModel());
        if (!query || query.getValue() == "shape-overlap" ||
            !isIntLiteral(at.getIndex(), 0))
          return;
        rewriter.setInsertionPoint(at);
        auto name =
            query.getValue() == "shape-cast-all" ? "shape-cast" : "ray-cast";
        auto nearest = PhysicsFunctionOp::create(rewriter, query.getLoc(),
                                                 at.getResult().getType(),
                                                 query.getInputs(), name);
        rewriter.replaceOpWithNewOp<PhysicsHitOrOp>(
            at, at.getResult().getType(), nearest.getResult(), at.getFallback(),
            "");
        changed = true;
        return;
      }
      if (!isa<ModelCountOp, ModelIsEmptyOp>(op))
        return;
      auto query = listQuery(op->getOperand(0));
      if (!query)
        return;
      int64_t limit = 1;
      if (isa<ModelCountOp>(op)) {
        for (auto *user : op->getUsers()) {
          limit = std::max(limit, requiredCount(op->getResult(0), user));
          if (limit == fullCount)
            break;
        }
      }
      rewriter.setInsertionPoint(op);
      auto count =
          PhysicsFunctionOp::create(rewriter, query.getLoc(), integer,
                                    query.getInputs(), query.getValueAttr());
      count->setAttr("xr.count_limit", rewriter.getI64IntegerAttr(limit));
      if (isa<ModelIsEmptyOp>(op)) {
        auto zero = LiteralOp::create(rewriter, op->getLoc(), integer, "0");
        rewriter.replaceOpWithNewOp<BinaryOp>(op, op->getResult(0).getType(),
                                              count.getResult(),
                                              zero.getResult(), "==");
      } else {
        rewriter.replaceOp(op, count.getResult());
      }
      changed = true;
    });
    if (!changed)
      markAllAnalysesPreserved();
  }
};
// The physics layer already owns a sorted snapshot. Keep the consumer
// explicit so a second use of the same expression can still request a model.
struct PlanSpatialLoops : impl::XrPlanSpatialLoopsBase<PlanSpatialLoops> {
  void runOnOperation() override {
    bool changed = false;
    getOperation().walk([&](ForOp loop) {
      if (!loop->hasAttr("xr.spatial_snapshot") && listQuery(loop.getModel())) {
        loop->setAttr("xr.spatial_snapshot",
                      StringAttr::get(&getContext(), "true"));
        changed = true;
      }
    });
    if (!changed)
      markAllAnalysesPreserved();
  }
};
// An XR expression is lazy at its use site. Moving just its SSA definition
// would still run the query on every iteration. Move the guard itself, and
// retain the original loop inside its true branch.
bool safeInputs(Operation &op, Block &block, bool localWrites) {
  return llvm::all_of(op.getOperands(), [&](Value value) {
    auto *def = value.getDefiningOp();
    return def && (def->getBlock() == &block ||
                   isa<LiteralOp, ParamOp, LocalOp>(def) ||
                   (localWrites && isa<VariableOp>(def)));
  });
}

bool invariantGuard(ForOp loop, IfOp guard,
                    const PropertyAnalysis &properties) {
  if (!isa<IntType>(loop.getModel().getType()) ||
      !isa_and_nonnull<LiteralOp, ParamOp, LocalOp>(
          loop.getModel().getDefiningOp()) ||
      !guard.getElseBody().front().without_terminator().empty())
    return false;
  Block &body = loop.getBody().front();
  Block &taken = guard.getThenBody().front();
  // No writes to models, components or physics, including through callbacks.
  // The accumulator may change, but it must not feed the condition.
  for (Operation &op : taken.without_terminator()) {
    if (!isa<StoreLocalOp, LiteralOp, ParamOp, LoopParamOp, BinaryOp, UnaryOp,
             CastOp>(op) ||
        !safeInputs(op, taken, true))
      return false;
    if (auto store = dyn_cast<StoreLocalOp>(op);
        store && !isa<IntType, FloatType, BoolType>(store.getInput().getType()))
      return false;
  }
  bool spatial = false;
  for (Operation &op : body.without_terminator()) {
    if (!safeInputs(op, body, false))
      return false;
    if (&op == guard.getOperation())
      break;
    if (auto read = dyn_cast<ReadOp>(op)) {
      auto property = properties.resolve(read);
      if (!property || property.getVisibility() != "private" ||
          property.getAlias().value_or("") == "true" ||
          property.getMode().value_or("") == "formula")
        return false;
    } else if (auto query = dyn_cast<PhysicsFunctionOp>(op)) {
      if (!query->hasAttr("xr.count_limit"))
        return false;
      spatial = true;
    } else if (!isa<LiteralOp, ParamOp, BinaryOp, UnaryOp, CastOp, GetFieldOp>(
                   op)) {
      return false;
    }
  }
  return spatial;
}

struct HoistSpatialGuards : impl::XrHoistSpatialGuardsBase<HoistSpatialGuards> {
  void runOnOperation() override {
    SmallVector<ForOp> loops;
    getOperation().walk([&](ForOp loop) {
      if (isa_and_nonnull<IfOp>(loop.getBody().front().back().getPrevNode()))
        loops.push_back(loop);
    });
    IRRewriter rewriter(&getContext());
    bool changed = false;
    for (ForOp loop : loops) {
      Block &body = loop.getBody().front();
      auto guard = cast<IfOp>(body.back().getPrevNode());
      if (!invariantGuard(loop, guard, getAnalysis<PropertyAnalysis>()))
        continue;
      auto loc = loop.getLoc();
      auto type = guard.getCondition().getType();
      for (Operation &op :
           llvm::make_early_inc_range(body.without_terminator()))
        op.moveBefore(loop);
      rewriter.setInsertionPoint(guard);
      // Do not even read the world when a dynamic trip count is zero.
      auto zero =
          LiteralOp::create(rewriter, loc, loop.getModel().getType(), "0");
      auto enters = BinaryOp::create(rewriter, loc, type, loop.getModel(),
                                     zero.getResult(), ">");
      auto condition =
          BinaryOp::create(rewriter, guard.getLoc(), type, enters.getResult(),
                           guard.getCondition(), "&&");
      guard->setOperand(0, condition.getResult());
      Block &taken = guard.getThenBody().front();
      for (Operation &op :
           llvm::make_early_inc_range(taken.without_terminator()))
        op.moveBefore(&body.back());
      loop->moveBefore(&taken.back());
      changed = true;
    }
    if (!changed)
      markAllAnalysesPreserved();
  }
};
} // namespace
} // namespace xrack::dialect
