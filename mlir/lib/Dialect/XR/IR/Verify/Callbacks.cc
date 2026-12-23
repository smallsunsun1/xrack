#include "Controls.h"
#include "mlir/IR/Builders.h"
#include "mlir/IR/OpImplementation.h"
#include "xrack/Dialect/XR/IR/ItemSchema.h"
#include "xrack/Dialect/XR/IR/XrackDialect.h"
#include "llvm/ADT/STLExtras.h"
#include "llvm/ADT/StringSwitch.h"
#include "llvm/Support/JSON.h"

namespace xrack::dialect {
using namespace ::mlir;
using namespace verification;

static LogicalResult verifyStatementBlock(Region &body, bool allowReturn) {
  for (Operation &child : body.front()) {
    if (isa<ReturnOp>(child) &&
        (!allowReturn || !isa_and_nonnull<EndOp>(child.getNextNode())))
      return child.emitOpError("must be immediately before xr.end in a callback");
    if (!isa<IfOp, ForOp, LocalOp, VariableOp, StoreLocalOp, LoopBreakOp,
             LoopContinueOp, EarlyReturnOp, AssignOp, InvokeOp, EmitOp, EvaluateOp, LogOp, NavigateOp, TimerCommandOp, MediaCommandOp, PopupCommandOp,
             FileDialogOpenOp, NativeDialogOpenOp, WindowCloseOp, WindowCommandOp, CheckGroupCommandOp,
             SecondaryWindowCommandOp, FocusCommandOp, ButtonClickOp, ButtonToggleOp, SwipeCancelOp, TextCommandOp, ScrollCommandOp, SceneTouchOp, SceneHitTouchOp, PositionChildOp, SourceSelectionOp, TreeCommandOp, TableSortCommandOp, TableSelectionCommandOp, TableHistoryCommandOp, SplitRestoreOp, CancelFlickOp, ReturnToBoundsOp, MoveColumnOp, MoveRowOp, MoveNavigationItemOp, ModelEditOp,
             SetRowHeightOp, ReturnOp, EndOp>(child) &&
        !isExpression(child))
      return child.emitOpError("is not valid in a callback or event handler");
  }
  return success();
}

LogicalResult StoreLocalOp::verify() {
  if (!getTarget().getDefiningOp<VariableOp>())
    return emitOpError("requires a mutable local variable");
  return success();
}

LogicalResult LoopBreakOp::verify() {
  if (!(*this)->getParentOfType<ForOp>())
    return emitOpError("requires an enclosing xr.for");
  return success();
}

LogicalResult LoopContinueOp::verify() {
  if (!(*this)->getParentOfType<ForOp>())
    return emitOpError("requires an enclosing xr.for");
  return success();
}

LogicalResult EarlyReturnOp::verify() {
  auto *parent = (*this)->getParentOp();
  while (isa_and_nonnull<IfOp, ForOp>(parent))
    parent = parent->getParentOp();
  if (!isa_and_nonnull<HandlerOp, CallbackOp>(parent))
    return emitOpError("requires an enclosing callback or handler");
  auto &body = parent->getRegion(0).front();
  auto result = dyn_cast_or_null<ReturnOp>(body.back().getPrevNode());
  if (bool(result) != bool(getInput()) ||
      (result && result.getInput().getType() != getInput().getType()))
    return emitOpError("result must match the callback return type");
  return success();
}

LogicalResult IfOp::verify() {
  if (failed(verifyStatementBlock(getThenBody(), false)))
    return failure();
  return verifyStatementBlock(getElseBody(), false);
}

LogicalResult ForOp::verify() {
  if (getItem().empty() || getItem() == getIndex())
    return emitOpError("requires a named item and a distinct optional index");
  if (auto attr = (*this)->getAttr("xr.spatial_snapshot")) {
    auto marker = dyn_cast<StringAttr>(attr);
    auto query = getModel().getDefiningOp<PhysicsFunctionOp>();
    if (!marker || marker.getValue() != "true" || !query ||
        query->hasAttr("xr.count_limit") || !isSpatialListQuery(query.getValue()))
      return emitOpError("xr.spatial_snapshot requires a direct spatial list query");
  }
  return verifyStatementBlock(getBody(), false);
}

static LogicalResult verifyCallback(Operation *op, Region &body,
                                    llvm::StringRef parameters) {
  auto parsed = llvm::json::parse(parameters);
  if (!parsed) {
    llvm::consumeError(parsed.takeError());
    return op->emitOpError("parameters must be a JSON array");
  }
  auto *args = parsed->getAsArray();
  if (!args)
    return op->emitOpError("parameters must be a JSON array");
  if (auto handler = dyn_cast<HandlerOp>(op)) {
    auto element = dyn_cast_or_null<ElementOp>(op->getParentOp());
    if (!element)
      return handler.emitOpError("requires an xr.element parent");
    if (failed(verifyIntrinsicEvent(element, handler, *args)))
      return failure();
  }
  return verifyStatementBlock(body, true);
}

static bool canPlanCallbackDefault(CallbackOp callback, bool withParameters) {
  auto component = dyn_cast_or_null<ComponentOp>(callback->getParentOp());
  if (!component || callback.getPure().value_or("") != "true" ||
      (callback.getParameters() != "[]") != withParameters || callback.getAliasOwner())
    return false;
  bool hasReturn = false;
  for (auto &op : callback.getBody().front()) {
    if (auto result = dyn_cast<ReturnOp>(op)) {
      hasReturn = isa<IntType, FloatType, BoolType, StringType, LengthType>(
          result.getInput().getType());
      if (!hasReturn)
        return false;
    } else if (auto read = dyn_cast<ReadOp>(op)) {
      if (read.getOwner().value_or("root") != "root")
        return false;
      bool privateLiteral = llvm::any_of(component.getBody().front().getOps<PropertyOp>(),
          [&](PropertyOp property) {
            return property.getName() == read.getValue() &&
                   property.getVisibility() == "private" &&
                   property.getInitial().getDefiningOp<LiteralOp>();
          });
      if (!privateLiteral)
        return false;
    } else if (!isa<LiteralOp, ParamOp, UnaryOp, BinaryOp, ConcatOp, SelectOp, CastOp, EndOp>(op)) {
      return false;
    }
  }
  return hasReturn;
}

bool isCacheableCallbackDefault(CallbackOp callback) {
  return canPlanCallbackDefault(callback, false);
}

bool isInlineableCallbackDefault(CallbackOp callback) {
  return canPlanCallbackDefault(callback, true);
}

LogicalResult CallbackOp::verify() {
  if ((*this)->hasAttr("xr.inline_callback_default")) {
    auto plan = (*this)->getAttrOfType<StringAttr>("xr.inline_callback_default");
    if (!plan || plan.getValue() != "true" || !isInlineableCallbackDefault(*this))
      return emitOpError("invalid inline default callback plan");
  }
  if ((*this)->hasAttr("xr.cache_callback_default")) {
    auto cache = (*this)->getAttrOfType<StringAttr>("xr.cache_callback_default");
    if (!cache || cache.getValue() != "true" || !isCacheableCallbackDefault(*this))
      return emitOpError("invalid cached default callback plan");
  }
  if ((*this)->hasAttr("xr.signal")) {
    auto marker = (*this)->getAttrOfType<StringAttr>("xr.signal");
    if (!marker || marker.getValue() != "true" ||
        (!isa<ComponentOp, InstanceOp>((*this)->getParentOp()) &&
         !(isa<ElementOp>((*this)->getParentOp()) &&
           getComposedBody().value_or("") == "true")) ||
        getPure() || getAliasOwner() || (*this)->hasAttr("xr.method") ||
        (*this)->hasAttr("xr.private") || (*this)->hasAttr("xr.observe") ||
        !getBody().front().getOps<ReturnOp>().empty())
      return emitOpError("signals are public, effectful and have no return value or alias");
  }
  if (getPure() && *getPure() != "true")
    return emitOpError("pure marker must be true");
  if (getAliasOwner().has_value() != getAliasName().has_value() ||
      (getAliasOwner() && (getAliasOwner()->empty() || getAliasName()->empty() ||
                           isa<InstanceOp>((*this)->getParentOp()))))
    return emitOpError("requires a named alias target on a callback declaration");
  if (getImplementation() && *getImplementation() != "true")
    return emitOpError("implementation marker must be true");
  if (getPure() && (*this)->walk([](AssignOp assign) {
        assign.emitOpError("assignment is not allowed in a pure callback");
        return WalkResult::interrupt();
      }).wasInterrupted())
    return failure();
  return verifyCallback(*this, getBody(), getParameters());
}

LogicalResult HandlerOp::verify() {
  return verifyCallback(*this, getBody(), getParameters());
}
} // namespace xrack::dialect
