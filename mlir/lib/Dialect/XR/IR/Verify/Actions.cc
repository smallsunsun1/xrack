#include "Controls.h"
#include "mlir/IR/Builders.h"
#include "mlir/IR/OpImplementation.h"
#include "xrack/Dialect/XR/IR/ItemSchema.h"
#include "xrack/Dialect/XR/IR/XrackDialect.h"
#include "llvm/ADT/ArrayRef.h"
#include "llvm/ADT/STLExtras.h"
#include "llvm/ADT/StringMap.h"
#include "llvm/ADT/StringSet.h"
#include "llvm/ADT/StringSwitch.h"
#include <cmath>
#include <initializer_list>
#include <utility>

namespace xrack::dialect {
using namespace ::mlir;
using namespace verification;

static ElementOp enclosingRepeatedElement(InstanceOp instance) {
  for (auto element = instance->getParentOfType<ElementOp>(); element;
       element = element->getParentOfType<ElementOp>())
    if (!element.getBody().front().getOps<RepeatOp>().empty())
      return element;
  return {};
}

static bool supportsRepeatedChildInstances(ElementOp row) {
  return row &&
         llvm::is_contained(
             std::initializer_list<ItemKind>{ItemKind::TableRow, ItemKind::TreeRow,
                                   ItemKind::TabButton, ItemKind::SwipePage,
                                   ItemKind::Tab, ItemKind::StackItem},
             row.getItemKind());
}

LogicalResult InstanceOp::verify() {
  if (getKey().empty())
    return emitOpError("requires a nonempty instance key");
  llvm::StringMap<Operation *> bindings;
  llvm::StringSet<> handlers;
  const bool secondary =
      cast<ElementOp>((*this)->getParentOp()).getItemKind() ==
      ItemKind::SecondaryWindow;
  bool repeated = false;
  bool clipboard = false;
  if (auto row = enclosingRepeatedElement(*this);
      row && (!supportsRepeatedChildInstances(row) || !getId().empty() ||
              !getBody().front().getOps<RepeatOp>().empty()))
    return emitOpError("requires an anonymous component with a static path in a TableRow, TreeRow, TabButton, Tab, or SwipePage");
  for (Operation &child : getBody().front()) {
    if (secondary && isa<LayoutBindOp, RepeatOp, ShowIfOp, StateSetOp, StateTimingOp>(child))
      return child.emitOpError("a secondary window instance only accepts input bindings");
    if (isa<BindOp, InstanceLinkOp, LayoutBindOp>(child)) {
      auto name = child.getAttrOfType<StringAttr>("name").getValue();
      if (geometryProperty(name))
        return child.emitOpError("layout geometry is read-only");
      if (!bindings.try_emplace(name, &child).second)
        return child.emitOpError("duplicate instance binding ") << name;
      if (auto bind = dyn_cast<BindOp>(child);
          bind && name == "clipboard-text" &&
          cast<ElementOp>((*this)->getParentOp()).getItemKind() ==
              ItemKind::TableRow &&
          !isa<StringType>(bind.getInput().getType()))
        return child.emitOpError("clipboard-text requires a string on a direct table cell");
    } else if (isa<ClipboardPasteOp>(child)) {
      if (std::exchange(clipboard, true))
        return child.emitOpError("duplicate clipboard-paste handler");
    } else if (auto callback = dyn_cast<CallbackOp>(child)) {
      if (!handlers.insert(callback.getName()).second && !callback->hasAttr("xr.signal"))
        return child.emitOpError("duplicate instance callback handler ") << callback.getName();
    } else if (auto repeat = dyn_cast<RepeatOp>(child)) {
      auto parent = cast<ElementOp>((*this)->getParentOp());
      if (parent.getItemKind() == ItemKind::Loader || parent.getItemKind() == ItemKind::Loader3D) {
        if (repeated || !getId().empty() || repeat.getItem() != "_" ||
            !repeat.getIndex().empty() || !isa<IntType>(repeat.getInput().getType()))
          return child.emitOpError(
              "Loader requires an anonymous component and an integer repeat with no named parameters");
      } else if (repeated || !getId().empty()) {
        return child.emitOpError(
            "requires an anonymous component with a single repeat");
      }
      repeated = true;
    } else if (!isa<EndOp, ShowIfOp, StateSelectOp, StateSetOp, StateTimingOp, InstanceStateOp>(child) && !isExpression(child)) {
      return child.emitOpError("is not valid in an instance body");
    }
  }
  return success();
}

RepeatOp verification::instanceRepeat(InstanceOp instance) {
  auto repeats = instance.getBody().front().getOps<RepeatOp>();
  if (llvm::hasSingleElement(repeats))
    return *repeats.begin();
  auto row = enclosingRepeatedElement(instance);
  if (!supportsRepeatedChildInstances(row))
    return {};
  auto rowRepeats = row.getBody().front().getOps<RepeatOp>();
  return llvm::hasSingleElement(rowRepeats) ? *rowRepeats.begin() : RepeatOp{};
}

ReadOp verification::instanceRowModel(InstanceLinkOp link) {
  auto repeat = instanceRepeat(cast<InstanceOp>(link->getParentOp()));
  if (!repeat)
    return {};
  auto value = recordFieldBase(link.getInput());
  auto item = value.getDefiningOp<ParamOp>();
  if (!item || item.getValue() != repeat.getItem())
    return {};
  if (auto model = dyn_cast<RecordListType>(repeat.getInput().getType())) {
    auto record = dyn_cast<RecordType>(value.getType());
    if (!record || record.getName() != model.getName())
      return {};
  } else if (value != link.getInput() || !isa<StringListType>(repeat.getInput().getType()) ||
             !isa<StringType>(value.getType())) {
    return {};
  }
  return repeat.getInput().getDefiningOp<ReadOp>();
}

LogicalResult InstanceLinkOp::verify() {
  if (getInput().getDefiningOp<ReadOp>() || instanceRowModel(*this))
    return success();
  return emitOpError("requires a property reference or a repeated item of a writable model");
}

InstanceLinkOp verification::clipboardTarget(ClipboardPasteOp parser) {
  auto instance = cast<InstanceOp>(parser->getParentOp());
  for (auto link : instance.getBody().front().getOps<InstanceLinkOp>())
    if (link.getName() == parser.getTarget())
      return link;
  return {};
}

ReturnOp verification::clipboardResult(ClipboardPasteOp parser) {
  auto *terminator = parser.getBody().front().getTerminator();
  return terminator ? dyn_cast_or_null<ReturnOp>(terminator->getPrevNode()) : ReturnOp{};
}

LogicalResult ClipboardPasteOp::verify() {
  auto instance = cast<InstanceOp>((*this)->getParentOp());
  auto row = enclosingRepeatedElement(instance);
  auto repeat = instanceRepeat(instance);
  auto link = clipboardTarget(*this);
  if (!row || row.getItemKind() != ItemKind::TableRow || !repeat || !link ||
      !instanceRowModel(link))
    return emitOpError("requires a component input linked to a table model row");
  auto result = clipboardResult(*this);
  if (!result || !isa<RecordType>(result.getInput().getType()))
    return emitOpError("requires a record result");
  auto text = getTextParameter();
  if (text.empty() || text == repeat.getItem() || text == repeat.getIndex())
    return emitOpError("requires a text parameter distinct from the row item and index");
  for (auto &child : getBody().front()) {
    if (auto param = dyn_cast<ParamOp>(child)) {
      auto name = param.getValue();
      auto type = param.getResult().getType();
      auto model = repeat.getInput().getType();
      auto record = dyn_cast<RecordType>(type);
      auto list = dyn_cast<RecordListType>(model);
      const bool itemType = (isa<StringListType>(model) && isa<StringType>(type)) ||
                            (isa<IntListType>(model) && isa<IntType>(type)) ||
                            (isa<Hit3DListType>(model) && isa<Hit3DType>(type)) ||
                            (isa<PhysicsContact3DListType>(model) && isa<PhysicsContact3DType>(type)) ||
                            (isa<PhysicsHit3DListType>(model) && isa<PhysicsHit3DType>(type)) ||
                            (isa<DateListType>(model) && isa<DateType>(type)) ||
          (list && record && list.getName() == record.getName());
      if (name.empty() || (name == text && !isa<StringType>(type)) ||
          (name != text && name != repeat.getItem() && name != repeat.getIndex()) ||
          (name == repeat.getItem() && !itemType) ||
          (name == repeat.getIndex() && !isa<IntType>(type)))
        return param.emitOpError("incorrect clipboard-paste parameter");
    }
    if (&child != result.getOperation() && !isa<EndOp>(child) && !isExpression(child))
      return child.emitOpError("clipboard-paste requires one pure result expression");
  }
  return success();
}

template <typename Op> static LogicalResult verifyTiming(Op animation) {
  auto duration = animation.getInput().template getDefiningOp<LiteralOp>();
  int64_t milliseconds;
  if (!duration || duration.getValue().getAsInteger(10, milliseconds) ||
      milliseconds < 0 || milliseconds > 60000)
    return animation.emitOpError("requires a constant duration between 0 and 60000ms");
  if (auto delay = animation.getDelayAttr(); delay && (delay.getInt() < 0 || delay.getInt() > 60000))
    return animation.emitOpError("requires a delay between 0 and 60000ms");
  if (auto curve = animation.getCurveAttr()) {
    auto coordinates = curve.asArrayRef();
    if (coordinates.size() != 4 ||
        !llvm::all_of(coordinates, [](double value) { return std::isfinite(value); }) ||
        coordinates[0] < 0 || coordinates[0] > 1 ||
        coordinates[2] < 0 || coordinates[2] > 1)
      return animation.emitOpError("requires four finite curve coordinates with both x coordinates in [0, 1]");
  }
  return success();
}

LogicalResult AnimateOp::verify() {
  auto kind = cast<ElementOp>((*this)->getParentOp()).getItemKind();
  if (isViewCountProperty(kind, getName()) || isSelectedIndexProperty(kind, getName()))
    return emitOpError("view counts and selection positions are read-only");
  if (isScrollControl(kind) && (isScrollThumbMetric(getName()) || isScrollStateMetric(kind, getName())))
    return emitOpError("scroll control metrics are read-only");
  if (isViewport(kind) && isViewportProperty(getName()))
    return emitOpError("viewport geometry is read-only");
  if (isTextSubmissionRule(kind, getName()) || isTextSelectionProperty(kind, getName()) ||
      isTextCommandProperty(kind, getName()))
    return emitOpError("cannot animate text editor state");
  return verifyTiming(*this);
}

LogicalResult StateSelectOp::verify() {
  auto *parent = (*this)->getParentOp();
  auto key = parent->getAttrOfType<StringAttr>("key");
  auto owner = key ? key.getValue() : parent->getAttrOfType<StringAttr>("id").getValue();
  if (getOwner() != owner ||
      getNames().empty() || getNames().size() != getConditions().size() ||
      !llvm::hasSingleElement(parent->getRegion(0).front().getOps<StateSelectOp>()))
    return emitOpError("requires one ordered state group on its owning element");
  llvm::StringSet<> names;
  for (auto attribute : getNames()) {
    auto name = dyn_cast<StringAttr>(attribute);
    if (!name || name.getValue().empty() || !names.insert(name.getValue()).second)
      return emitOpError("requires nonempty, unique state names");
  }
  return success();
}

static bool stateCase(Operation *use, Value selector, int64_t index) {
  auto state = selector.getDefiningOp<StateSelectOp>();
  if (!state || index < 0 || static_cast<uint64_t>(index) >= state.getNames().size())
    return false;
  for (auto *owner = use->getParentOp(); isa_and_nonnull<ElementOp, InstanceOp>(owner);
       owner = owner->getParentOp()) {
    if (owner == state->getParentOp())
      return true;
    if (!owner->getRegion(0).front().getOps<RepeatOp>().empty())
      return false;
  }
  return false;
}

static bool sameVisualType(Type a, Type b) {
  return a == b ||
      (isa<LengthType, PercentType>(a) && isa<LengthType, PercentType>(b));
}

static LogicalResult verifyInstanceLayout(Operation *op, llvm::StringRef name, Type value);

template <typename Op> static LogicalResult verifyStateValues(Op state) {
  if (!stateCase(state, state.getSelector(), state.getCaseIndexAttr().getInt()) || state.getName().empty())
    return state.emitOpError("requires a property and a state case in scope");
  auto &body = state->getParentOp()->getRegion(0).front();
  for (auto other : body.template getOps<Op>())
    if (other != state && other.getName() == state.getName() &&
        (other.getSelector() != state.getSelector() ||
         other.getCaseIndexAttr() == state.getCaseIndexAttr()))
      return state.emitOpError("requires one state group and one value per case");
  return success();
}

LogicalResult InstanceStateOp::verify() {
  if (failed(verifyStateValues(*this)))
    return failure();
  auto instance = cast<InstanceOp>((*this)->getParentOp());
  for (auto link : instance.getBody().front().getOps<InstanceLinkOp>())
    if (link.getName() == getName())
      return emitOpError("cannot override a two-way component input");
  return success();
}

LogicalResult StateSetOp::verify() {
  if (failed(verifyStateValues(*this)))
    return failure();
  if (isa<InstanceOp>((*this)->getParentOp()))
    return verifyInstanceLayout(*this, getName(), getInput().getType());
  auto element = cast<ElementOp>((*this)->getParentOp());
  if (!validTextEditorAppearance(element.getItemKind(), getName(),
                                 getInput().getType()))
    return emitOpError("incorrect text editor appearance property or type");
  if (getName() == "pressed" && isPushButton(element.getItemKind()))
    return emitOpError("button pressed state is read-only");
  if (isTextSubmissionRule(element.getItemKind(), getName()) ||
      isTextSelectionProperty(element.getItemKind(), getName()) ||
      isTextCommandProperty(element.getItemKind(), getName()))
    return emitOpError("cannot override text editor state in a visual state");
  if (isScrollControl(element.getItemKind()) &&
      (isScrollThumbMetric(getName()) ||
       isScrollStateMetric(element.getItemKind(), getName())))
    return emitOpError("scroll control metrics are read-only");
  if (geometryProperty(getName()) ||
      isSpatialPoseProperty(element.getItemKind(), getName(), getContext()))
    return emitOpError("geometry properties are read-only");
  if (isViewCountProperty(element.getItemKind(), getName()) ||
      isSelectedIndexProperty(element.getItemKind(), getName()) ||
      ((isRowSelectionView(element.getItemKind()) ||
        isTableView(element.getItemKind())) &&
       getName() == "selected-keys") ||
      (isRowSelectionView(element.getItemKind()) &&
       (getName() == "selection-count" || getName() == "has-selection")))
    return emitOpError("view counts and selection positions are read-only");
  if (isViewport(element.getItemKind()) && isViewportProperty(getName()))
    return emitOpError("viewport geometry is read-only");
  if (isViewport(element.getItemKind()) && getName() == "enabled" &&
      !isa<BoolType>(getInput().getType()))
    return emitOpError("viewport enabled requires a boolean");
  if (!validAnchorBinding(getName(), getInput().getType()))
    return emitOpError("incorrect anchor property type");
  if (!validTransformBinding(element.getItemKind(), getName(),
                             getInput().getType()))
    return emitOpError("incorrect visual transform property or type");
  if (getName() == "clip" && ((element.getItemKind() != ItemKind::Rectangle &&
                               element.getItemKind() != ItemKind::Flickable &&
                               !isPane(element.getItemKind())) ||
                              !isa<BoolType>(getInput().getType())))
    return emitOpError("clip requires a boolean on Rectangle, Flickable, Pane or ControlFrame");
  if (!validPaneBinding(element.getItemKind(), getName(), getInput().getType()))
    return emitOpError("incorrect Pane or ControlFrame property type");
  if (!validApplicationWindowBinding(element.getItemKind(), getName(),
                                     getInput().getType()))
    return emitOpError("ApplicationWindow padding and spacing require lengths");
  if (!validButtonGeometryBinding(element.getItemKind(), getName(),
                                  getInput().getType()))
    return emitOpError("incorrect RoundButton or ToolSeparator property type");
  if (!validBoxShadowBinding(element.getItemKind(), getName(),
                             getInput().getType()))
    return emitOpError("incorrect Rectangle shadow property type");
  if (getName() == "layout-direction" && !isa<LayoutDirectionType>(getInput().getType()))
    return emitOpError("layout-direction requires a LayoutDirection value");
  if (!validCompositionBinding(element.getItemKind(), getName(),
                               getInput().getType()))
    return emitOpError(getName() == "cache-rendering-hint"
                           ? "cache-rendering-hint requires a boolean on a visual item"
                           : "z and opacity require a visual item and a float");
  if (!validImageBinding(element.getItemKind(), getName(),
                         getInput().getType()))
    return emitOpError("incorrect Image property type");
  auto &body = element.getBody().front();
  for (auto binding : body.getOps<BindOp>())
    if (binding.getName() == getName() &&
        !sameVisualType(binding.getInput().getType(), getInput().getType()))
      return emitOpError("must preserve the base binding type");
  for (auto &op : body)
    if (isa<ControlLinkOp, RowLinkOp>(op))
      if (auto name = op.getAttrOfType<StringAttr>("name"); name && name.getValue() == getName())
        return emitOpError("cannot override a two-way property");
  for (auto binding : body.getOps<StateSetOp>())
    if (binding != *this && binding.getName() == getName() &&
        !sameVisualType(binding.getInput().getType(), getInput().getType()))
      return emitOpError("state cases must have compatible value types");
  return success();
}

LogicalResult StateTimingOp::verify() {
  if (!stateCase(*this, getSelector(), getCaseIndexAttr().getInt()) ||
      (getDirection() != "in" && getDirection() != "out"))
    return emitOpError("requires a state case and an in or out direction");
  auto *parent = (*this)->getParentOp();
  auto &body = parent->getRegion(0).front();
  auto element = dyn_cast<ElementOp>(parent);
  if ((element && isWindow(element.getItemKind())) ||
      llvm::any_of(body.getOps<AnimateOp>(),
                   [&](AnimateOp op) { return op.getName() == getName(); }))
    return emitOpError("requires a visual property without a standalone animation");
  const bool base = element
      ? llvm::any_of(body.getOps<BindOp>(), [&](BindOp op) { return op.getName() == getName(); })
      : llvm::any_of(body.getOps<LayoutBindOp>(), [&](LayoutBindOp op) { return op.getName() == getName(); });
  if (!base ||
      !llvm::any_of(body.getOps<StateSetOp>(), [&](StateSetOp op) {
        return op.getName() == getName() && op.getSelector() == getSelector() &&
               op.getCaseIndexAttr().getInt() == getCaseIndexAttr().getInt() &&
               isa<IntType, FloatType, LengthType, PercentType, ColorType, BrushType,
                   Point3DType, Vector3DType, Quaternion3DType>(op.getInput().getType());
      }))
    return emitOpError("requires a base binding and an animatable property in the state");
  for (auto timing : body.getOps<StateTimingOp>())
    if (timing != *this && timing.getName() == getName() &&
        timing.getSelector() == getSelector() && timing.getDirection() == getDirection() &&
        timing.getCaseIndexAttr().getInt() == getCaseIndexAttr().getInt())
      return emitOpError("duplicate state transition direction");
  return verifyTiming(*this);
}

LogicalResult ControlLinkOp::verify() {
  auto element = cast<ElementOp>((*this)->getParentOp());
  auto kind = element.getItemKind();
  auto type = getInput().getType();
  if (failed(verifyIntrinsicLink(element, *this)))
    return failure();
  const bool checked = getName() == "checked";
  if (checked && isPushButton(kind) && !element.getBody().front().getOps<RadioGroupRefOp>().empty())
    return emitOpError("bind the exclusive ButtonGroup selection instead of checked");
  const bool checkState = kind == ItemKind::CheckBox &&
                          getName() == "check-state" &&
                          isa<CheckStateType>(type);
  if (checkState && getInput().getDefiningOp<CheckGroupReadOp>()) {
    for (auto binding : element.getBody().front().getOps<BindOp>())
      if (binding.getName() == "tristate")
        return emitOpError("an aggregate CheckBox uses the group's three-state value without tristate");
    return success();
  }
  if ((isViewportOffset(kind, getName()) && !isStaticViewport(element)) ||
      !getInput().getDefiningOp<ReadOp>())
    return emitOpError(
        "requires a writable property reference for the control");
  return success();
}

static LogicalResult verifyCommandScope(Operation *op, StringRef purityError) {
  auto *parent = op->getParentOp();
  while (isa_and_nonnull<IfOp, ForOp>(parent))
    parent = parent->getParentOp();
  if (!isa_and_nonnull<HandlerOp, CallbackOp>(parent))
    return op->emitOpError("requires a handler or callback parent");
  if (auto callback = dyn_cast<CallbackOp>(parent);
      callback && callback.getPure().value_or("false") == "true")
    return op->emitOpError(purityError);
  return success();
}

LogicalResult NavigateOp::verify() {
  if (failed(verifyCommandScope(
          *this, "stack navigation is not allowed in a pure callback")))
    return failure();
  auto method = getMethod();
  const bool page = method == "push" || method == "replace" ||
                    method == "pop-to" || method == "reset";
  const bool path = method == "push-pages" || method == "reset-to";
  auto args = getArgs();
  if (method == "pop" && args.empty())
    return success();
  if ((!page && !path) || args.empty() || args.size() > 2)
    return emitOpError("invalid StackView navigation method or arguments");
  for (auto value : args)
    if ((page && !isa<StringType>(value.getType())) ||
        (path && !isa<StringListType>(value.getType())))
      return emitOpError("invalid StackView navigation method or arguments");
  if (path && args.size() == 2) {
    auto routes = args[0].getDefiningOp<ArrayOp>();
    auto arguments = args[1].getDefiningOp<ArrayOp>();
    if (routes && arguments &&
        routes.getItems().size() != arguments.getItems().size())
      return emitOpError("StackView requires one argument per route");
  }
  return success();
}

LogicalResult TimerCommandOp::verify() {
  if (auto callback = (*this)->getParentOfType<CallbackOp>();
      callback && callback.getPure().value_or("false") == "true")
    return emitOpError("timer commands are not allowed in a pure callback");
  auto command = getCommand();
  if (command != "start" && command != "stop" && command != "restart")
    return emitOpError("requires start, stop, or restart");
  return success();
}

LogicalResult MediaCommandOp::verify() {
  if (failed(verifyCommandScope(*this, "media commands require an impure callback")))
    return failure();
  auto method = getMethod();
  if ((method == "seek" && getPosition()) ||
      ((method == "play" || method == "pause" || method == "stop" || method == "go-live") && !getPosition()))
    return success();
  return emitOpError("requires play(), pause(), stop(), go-live(), or seek(float)");
}

LogicalResult PopupCommandOp::verify() {
  if (failed(verifyCommandScope(
          *this, "popup commands are not allowed in a pure callback")))
    return failure();
  if (getOpen() != "true" && getOpen() != "false")
    return emitOpError("requires a boolean open value");
  return success();
}

static LogicalResult verifyNativeDialogOpen(Operation *op) {
  return verifyCommandScope(op, "native dialogs cannot be opened in a pure callback");
}

LogicalResult FileDialogOpenOp::verify() { return verifyNativeDialogOpen(*this); }
LogicalResult NativeDialogOpenOp::verify() { return verifyNativeDialogOpen(*this); }

LogicalResult FocusTargetOp::verify() {
  auto parent = cast<ElementOp>((*this)->getParentOp());
  if (parent.getItemKind() != ItemKind::FocusScope || getTarget().empty() ||
      !llvm::hasSingleElement(parent.getBody().front().getOps<FocusTargetOp>()))
    return emitOpError("requires one initial-focus reference on a FocusScope");
  return success();
}

LogicalResult SplitFillOp::verify() {
  auto parent = cast<ElementOp>((*this)->getParentOp());
  auto &body = parent.getBody().front();
  if (parent.getItemKind() != ItemKind::SplitView || getTarget().empty() ||
      !llvm::hasSingleElement(body.getOps<SplitFillOp>()))
    return emitOpError("requires one fill-pane reference on a SplitView");
  for (auto child : body.getOps<ElementOp>()) {
    if (child.getId() != getTarget())
      continue;
    auto kind = child.getItemKind();
    if (kind == ItemKind::Menu || kind == ItemKind::Tooltip ||
        kind == ItemKind::Dialog || kind == ItemKind::Drawer ||
        kind == ItemKind::PopupWindow || kind == ItemKind::Shortcut ||
        isNativeDialog(kind))
      break;
    return success();
  }
  if (llvm::any_of(body.getOps<InstanceOp>(), [&](InstanceOp child) {
        return child.getId() == getTarget();
      }))
    return success();
  return emitOpError("fill-pane requires a named direct pane of this SplitView");
}

LogicalResult FocusCommandOp::verify() {
  if (!llvm::StringSwitch<bool>(getAction())
           .Cases({"focus", "clear", "open-popup", "close-popup"}, true)
           .Default(false))
    return emitOpError("unknown focus action");
  if (auto callback = (*this)->getParentOfType<CallbackOp>();
      callback && callback.getPure().value_or("false") == "true")
    return emitOpError("focus commands are not allowed in pure callbacks");
  return success();
}

LogicalResult ButtonClickOp::verify() {
  if (getAnimated() && getAnimated().value_or("") != "true")
    return emitOpError("animated must be true when present");
  if (auto callback = (*this)->getParentOfType<CallbackOp>();
      callback && callback.getPure().value_or("false") == "true")
    return emitOpError("button activation is not allowed in pure callbacks");
  return success();
}

LogicalResult ButtonToggleOp::verify() {
  if (auto callback = (*this)->getParentOfType<CallbackOp>();
      callback && callback.getPure().value_or("false") == "true")
    return emitOpError("button state changes are not allowed in pure callbacks");
  return success();
}

LogicalResult SwipeCancelOp::verify() {
  if (auto callback = (*this)->getParentOfType<CallbackOp>();
      callback && callback.getPure().value_or("false") == "true")
    return emitOpError("swipe cancellation is not allowed in pure callbacks");
  return success();
}

LogicalResult CancelFlickOp::verify() {
  if (auto callback = (*this)->getParentOfType<CallbackOp>();
      callback && callback.getPure().value_or("false") == "true")
    return emitOpError("cancel-flick is not allowed in pure callbacks");
  return success();
}

LogicalResult ReturnToBoundsOp::verify() {
  if (auto callback = (*this)->getParentOfType<CallbackOp>();
      callback && callback.getPure().value_or("false") == "true")
    return emitOpError("return-to-bounds is not allowed in pure callbacks");
  return success();
}

LogicalResult TextCommandOp::verify() {
  if (auto callback = (*this)->getParentOfType<CallbackOp>();
      callback && callback.getPure().value_or("false") == "true")
    return emitOpError("text commands are not allowed in pure callbacks");
  auto method = getMethod();
  auto args = getArgs();
  if ((method == "set-selection-offsets" || method == "edit-cell" || method == "remove-text") &&
      args.size() == 2 && isa<IntType>(args[0].getType()) && isa<IntType>(args[1].getType()))
    return success();
  if (method == "replace-text" && args.size() == 3 &&
      isa<IntType>(args[0].getType()) && isa<IntType>(args[1].getType()) &&
      isa<StringType>(args[2].getType()))
    return success();
  if (method == "insert-text" && args.size() == 2 &&
      isa<IntType>(args[0].getType()) && isa<StringType>(args[1].getType()))
    return success();
  if ((method == "set-paragraph-margin-left" ||
       method == "set-paragraph-margin-right" ||
       method == "set-first-line-indent" ||
       method == "set-paragraph-line-height") &&
      args.size() == 1 && isa<LengthType>(args[0].getType()))
    return success();
  if ((method == "set-paragraph-line-height-factor") &&
      args.size() == 1 && isa<FloatType>(args[0].getType()))
    return success();
  if ((method == "reset-paragraph-line-height" ||
       method == "reset-paragraph-background" ||
       method == "insert-horizontal-rule") &&
      args.empty())
    return success();
  if ((method == "set-quote-depth") &&
      args.size() == 1 && isa<IntType>(args[0].getType()))
    return success();
  if ((method == "set-paragraph-background") &&
      args.size() == 1 && isa<ColorType>(args[0].getType()))
    return success();
  if ((method == "merge-cell-right" ||
       method == "merge-cell-down" ||
       method == "split-cell" ||
       method == "reset-table-width" ||
       method == "reset-column-width" ||
       method == "reset-cell-padding" ||
       method == "reset-table-border-color") &&
      args.empty())
    return success();
  if ((method == "set-table-width" ||
       method == "set-column-width" ||
       method == "set-cell-padding" ||
       method == "set-cell-spacing" ||
       method == "set-table-border-width") &&
      args.size() == 1 && isa<LengthType>(args[0].getType()))
    return success();
  if ((method == "set-table-width-percent" ||
       method == "set-column-width-percent") &&
      args.size() == 1 && isa<FloatType>(args[0].getType()))
    return success();
  if ((method == "set-table-border-color") &&
      args.size() == 1 && isa<ColorType>(args[0].getType()))
    return success();
  if ((method == "set-font-weight") &&
      args.size() == 1 && isa<IntType>(args[0].getType()))
    return success();
  if ((method == "reset-font-weight" ||
       method == "reset-letter-spacing" ||
       method == "reset-word-spacing" ||
       method == "reset-font-features" ||
       method == "reset-font-variations") &&
      args.empty())
    return success();
  if ((method == "set-letter-spacing" ||
       method == "set-word-spacing") &&
      args.size() == 1 && isa<LengthType>(args[0].getType()))
    return success();
  if ((method == "set-font-features" ||
       method == "set-font-variations") &&
      args.size() == 1 && isa<StringType>(args[0].getType()))
    return success();
  if ((method == "set-heading-level" || method == "set-numbered-list") && args.size() == 1 &&
      isa<IntType>(args[0].getType()))
    return success();
  if (method == "set-cell-vertical-alignment" && args.size() == 1 &&
      isa<TextVerticalAlignmentType>(args[0].getType()))
    return success();
  if (method == "set-paragraph-alignment" && args.size() == 1 &&
      isa<TextHorizontalAlignmentType>(args[0].getType()))
    return success();
  if (method == "set-paragraph-direction" && args.size() == 1 &&
      isa<LayoutDirectionType>(args[0].getType()))
    return success();
  if ((method == "set-font-size" || method == "set-paragraph-space-before" ||
       method == "set-paragraph-space-after") && args.size() == 1 &&
      isa<LengthType>(args[0].getType()))
    return success();
  if ((method == "append-text" || method == "set-font-family" || method == "set-link") &&
      args.size() == 1 && isa<StringType>(args[0].getType()))
    return success();
  if (method == "insert-formatted-text" && args.size() == 1 &&
      isa<StyledTextType>(args[0].getType()))
    return success();
  if ((method == "set-text-color" || method == "set-text-background") &&
      args.size() == 1 &&
      isa<ColorType>(args[0].getType()))
    return success();
  if (args.empty() &&
      llvm::StringSwitch<bool>(method)
          .Cases({"toggle-bold", "toggle-italic", "toggle-underline",
                  "toggle-strikethrough", "toggle-overline", "toggle-monospace",
                  "reset-text-color", "reset-text-background",
                  "reset-font-size", "reset-font-family",
                  "toggle-superscript", "toggle-subscript",
                  "reset-paragraph-alignment", "reset-paragraph-direction",
                  "set-bulleted-list", "set-task-list", "toggle-task",
                  "indent-list", "outdent-list", "clear-list",
                  "insert-table-row", "remove-table-row", "insert-table-column",
                  "remove-table-column", "toggle-table-header", "remove-table",
                  "select-previous-cell", "select-next-cell",
                  "remove-link", "duplicate-selection", "clear-formatting"}, true)
          .Cases({"select-all", "select-word", "clear-selection", "undo", "redo", "cut", "copy", "paste",
                  "cancel-edit", "clear-text"}, true)
          .Default(false))
    return success();
  return emitOpError("requires set-selection-offsets(int, int), edit-cell(int, int), a valid text edit signature, or a known command with no operands");
}

static LogicalResult verifySceneTouch(Operation *op) {
  if (auto callback = op->getParentOfType<CallbackOp>();
      callback && callback.getPure().value_or("false") == "true")
    return op->emitOpError("touch commands are not allowed in pure callbacks");
  return success();
}

LogicalResult SceneTouchOp::verify() { return verifySceneTouch(*this); }
LogicalResult SceneHitTouchOp::verify() { return verifySceneTouch(*this); }

LogicalResult ScrollCommandOp::verify() {
  if (auto callback = (*this)->getParentOfType<CallbackOp>();
      callback && callback.getPure().value_or("false") == "true")
    return emitOpError("scroll commands are not allowed in pure callbacks");
  auto args = getArgs();
  auto method = getMethod();
  if ((method == "increase" || method == "decrease") && args.empty())
    return success();
  if (args.size() == 2) {
    auto first = args[0].getType();
    auto second = args[1].getType();
    if (((method == "scroll-to" || method == "scroll-by") &&
         isa<LengthType>(first) && isa<LengthType>(second)) ||
        ((method == "position-view-at-index" || method == "position-view-at-source-index" || method == "position-view-at-row" ||
          method == "position-view-at-column" || method == "position-view-at-key") && isa<IntType>(first) &&
         isa<ScrollAlignmentType>(second)))
      return success();
  }
  if ((method == "position-view-at-cell" || method == "position-view-at-source-cell") &&
      args.size() == 4 &&
      isa<IntType>(args[0].getType()) && isa<IntType>(args[1].getType()) &&
      isa<ScrollAlignmentType>(args[2].getType()) && isa<ScrollAlignmentType>(args[3].getType()))
    return success();
  return emitOpError("requires increase(), decrease(), scroll-to(length, length), scroll-by(length, length), position-view-at-index(int, ScrollAlignment), "
                     "position-view-at-source-index(int, ScrollAlignment), position-view-at-key(int, ScrollAlignment), "
                     "position-view-at-row(int, ScrollAlignment), position-view-at-column(int, ScrollAlignment), "
                     "position-view-at-cell(int, int, ScrollAlignment, ScrollAlignment), "
                     "or position-view-at-source-cell(int, int, ScrollAlignment, ScrollAlignment)");
}

LogicalResult PositionChildOp::verify() {
  if (auto callback = (*this)->getParentOfType<CallbackOp>();
      callback && callback.getPure().value_or("false") == "true")
    return emitOpError("scroll commands are not allowed in pure callbacks");
  return success();
}

LogicalResult TableSelectionCommandOp::verify() {
  if (auto callback = (*this)->getParentOfType<CallbackOp>();
      callback && callback.getPure().value_or("false") == "true")
    return emitOpError("table selection commands are not allowed in a pure callback");
  auto arity = llvm::StringSwitch<int>(getMethod())
      .Cases({"select-all", "clear-selection"}, 0)
      .Cases({"select-row", "toggle-row", "select-column"}, 1)
      .Cases({"select-cell", "set-current-cell", "toggle-cell"}, 2)
      .Case("select-range", 4).Default(-1);
  if (arity < 0 || getArgs().size() != static_cast<size_t>(arity))
    return emitOpError("invalid table selection command or arguments");
  return success();
}

LogicalResult SourceSelectionOp::verify() {
  if (auto callback = (*this)->getParentOfType<CallbackOp>();
      callback && callback.getPure().value_or("false") == "true")
    return emitOpError("source selection is not allowed in pure callbacks");
  auto method = getMethod();
  auto args = getArgs();
  if (method == "select-keys" && args.size() == 1 && isa<IntListType>(args[0].getType()))
    return success();
  if ((((method == "select-source-index" || method == "select-key") && args.size() == 1) ||
       (method == "select-source-cell" && args.size() == 2)) &&
      llvm::all_of(args, [](Value arg) { return isa<IntType>(arg.getType()); }))
    return success();
  return emitOpError("requires select-source-index(int), select-key(int), select-source-cell(int, int), or select-keys([int])");
}

LogicalResult TableSelectionReadOp::verify() {
  auto type = getResult().getType();
  if (((getValue() == "current-column" || getValue() == "selection-count") && isa<IntType>(type)) ||
      ((getValue() == "has-selection" || getValue() == "selection-active" ||
        getValue() == "selection-dragging") && isa<BoolType>(type)))
    return success();
  return emitOpError("requires a typed table selection property");
}

LogicalResult TableSortCommandOp::verify() {
  if (auto callback = (*this)->getParentOfType<CallbackOp>();
      callback && callback.getPure().value_or("false") == "true")
    return emitOpError("table sorting is not allowed in a pure callback");
  auto args = getArgs();
  if ((getMethod() == "clear-sort" && args.empty()) ||
      (getMethod() == "sort-by" && args.size() == 2 &&
       isa<IntType>(args[0].getType()) && isa<BoolType>(args[1].getType())))
    return success();
  return emitOpError("invalid table sort command or arguments");
}

LogicalResult TableSortReadOp::verify() {
  auto type = getResult().getType();
  if ((getValue() == "current-sort-column" && isa<IntType>(type)) ||
      (getValue() == "current-sort-descending" && isa<BoolType>(type)))
    return success();
  return emitOpError("requires a typed table sort property");
}

LogicalResult TableHistoryCommandOp::verify() {
  if (auto callback = (*this)->getParentOfType<CallbackOp>();
      callback && callback.getPure().value_or("false") == "true")
    return emitOpError("table history commands are not allowed in a pure callback");
  if (getMethod() != "undo" && getMethod() != "redo")
    return emitOpError("requires undo or redo");
  return success();
}

LogicalResult TableHistoryReadOp::verify() {
  if (getValue() != "can-undo" && getValue() != "can-redo")
    return emitOpError("requires can-undo or can-redo");
  return success();
}

LogicalResult SplitRestoreOp::verify() {
  if (auto callback = (*this)->getParentOfType<CallbackOp>();
      callback && callback.getPure().value_or("false") == "true")
    return emitOpError("restoring split state is not allowed in a pure callback");
  return success();
}

LogicalResult TreeCommandOp::verify() {
  if (auto callback = (*this)->getParentOfType<CallbackOp>();
      callback && callback.getPure().value_or("false") == "true")
    return emitOpError("tree commands are not allowed in pure callbacks");
  auto arity = llvm::StringSwitch<int>(getMethod())
      .Cases({"expand", "collapse", "toggle-expanded", "collapse-recursively", "expand-to"}, 1)
      .Case("expand-recursively", 2).Default(-1);
  if (arity < 0 || getArgs().size() != static_cast<size_t>(arity))
    return emitOpError("invalid tree command or arguments");
  return success();
}

LogicalResult TreeQueryOp::verify() {
  auto type = getResult().getType();
  auto name = getValue();
  if (((name == "is-expanded" || name == "is-row-selected" ||
        name == "is-key-selected") && isa<BoolType>(type)) ||
      ((name == "depth" || name == "row-for-key") && isa<IntType>(type)))
    return success();
  return emitOpError("requires a typed tree query");
}

LogicalResult ViewIndexOp::verify() {
  if (getValue() == "view-index-for-source" || getValue() == "source-index-for-view" ||
      getValue() == "view-index-for-key")
    return success();
  return emitOpError("requires view-index-for-source or source-index-for-view or view-index-for-key");
}

LogicalResult MoveColumnOp::verify() {
  if (auto callback = (*this)->getParentOfType<CallbackOp>();
      callback && callback.getPure().value_or("false") == "true")
    return emitOpError("moving a column is not allowed in a pure callback");
  return success();
}

LogicalResult MoveRowOp::verify() {
  if (auto callback = (*this)->getParentOfType<CallbackOp>();
      callback && callback.getPure().value_or("false") == "true")
    return emitOpError("moving a row is not allowed in a pure callback");
  return success();
}

LogicalResult MoveNavigationItemOp::verify() {
  if (auto callback = (*this)->getParentOfType<CallbackOp>();
      callback && callback.getPure().value_or("false") == "true")
    return emitOpError("move-item is not allowed in a pure callback");
  return success();
}

LogicalResult SetRowHeightOp::verify() {
  if (auto callback = (*this)->getParentOfType<CallbackOp>();
      callback && callback.getPure().value_or("false") == "true")
    return emitOpError("set-row-height is not allowed in a pure callback");
  return success();
}

static bool hasRootWindow(Operation *op) {
  auto component = op->getParentOfType<ComponentOp>();
  if (!component)
    return false;
  auto roots = component.getBody().front().getOps<ElementOp>();
  return llvm::hasSingleElement(roots) &&
         isWindow((*roots.begin()).getItemKind());
}

LogicalResult WindowReadOp::verify() {
  if (!hasRootWindow(*this) || !windowStatusProperty(getValue()))
    return emitOpError("requires a status property on the root Window");
  return success();
}

LogicalResult WindowGeometryReadOp::verify() {
  if (!hasRootWindow(*this))
    return emitOpError("requires a geometry property on the root Window");
  auto type = getResult().getType();
  if (getValue() == "keyboard-visible" ? !isa<BoolType>(type)
      : !windowGeometryLength(getValue()) || !isa<LengthType>(type))
    return emitOpError("requires a window geometry property with its declared type");
  return success();
}

LogicalResult WindowApplicationStateOp::verify() {
  if (!hasRootWindow(*this) || getValue() != "application-state")
    return emitOpError("requires application-state on the root Window");
  return success();
}

LogicalResult WindowCommandOp::verify() {
  if (!hasRootWindow(*this))
    return emitOpError("requires a component with a root Window");
  if (auto callback = (*this)->getParentOfType<CallbackOp>();
      callback && callback.getPure().value_or("false") == "true")
    return emitOpError("window commands are not allowed in a pure callback");
  if (getCommand() == "set-full-screen" && getEnabled())
    return success();
  if (!getEnabled() && llvm::StringSwitch<bool>(getCommand())
      .Cases({"minimize", "maximize", "restore", "toggle-maximized", "toggle-full-screen", "scroll-to-top"}, true)
      .Default(false))
    return success();
  return emitOpError("invalid window command or arguments");
}

LogicalResult CheckGroupCommandOp::verify() {
  if (auto callback = (*this)->getParentOfType<CallbackOp>();
      callback && callback.getPure().value_or("false") == "true")
    return emitOpError("group commands are not allowed in a pure callback");
  return success();
}

LogicalResult WindowCloseOp::verify() {
  if (!hasRootWindow(*this))
    return emitOpError("requires a component with a root Window");
  if (auto callback = (*this)->getParentOfType<CallbackOp>();
      callback && callback.getPure().value_or("false") == "true")
    return emitOpError("Window.close is not allowed in a pure callback");
  return success();
}

LogicalResult SecondaryWindowCommandOp::verify() {
  if (auto callback = (*this)->getParentOfType<CallbackOp>();
      callback && callback.getPure().value_or("false") == "true")
    return emitOpError("secondary window commands are not allowed in a pure callback");
  if (getCommand() != "show" && getCommand() != "hide" && getCommand() != "close")
    return emitOpError("requires show, hide, or close");
  return success();
}

LogicalResult MediaReadOp::verify() {
  auto name = getValue();
  auto type = getResult().getType();
  if (((name == "position" || name == "duration" || name == "buffer-progress" ||
        name == "seek-start" || name == "seek-end") && isa<FloatType>(type)) ||
      ((name == "ready" || name == "playing" || name == "ended" || name == "seekable" ||
        name == "has-audio" || name == "has-video" || name == "live" || name == "at-live-edge") && isa<BoolType>(type)) ||
      ((name == "audio-tracks" || name == "subtitle-tracks" || name == "bitrate" ||
        name == "loops-remaining") && isa<IntType>(type)) ||
      ((name == "error" || name == "status" || name == "media-title" ||
        name == "subtitle" || name == "audio-error" || name == "subtitle-error") && isa<StringType>(type)))
    return success();
  return emitOpError("incorrect media state property or type");
}

LogicalResult ImagePlaybackReadOp::verify() {
  return getValue() == "current-frame" || getValue() == "frame-count"
      ? success() : emitOpError("requires an AnimatedImage playback state property");
}

LogicalResult FocusReadOp::verify() {
  return getValue() == "has-focus" || getValue() == "focus-within" ||
                 getValue() == "visual-focus" || getValue() == "input-method-composing"
      ? success() : emitOpError("requires a focus state property");
}

LogicalResult Area2DReadOp::verify() {
  auto property = getValue();
  auto type = getResult().getType();
  if ((property == "overlap-count" && isa<IntType>(type)) ||
      (property == "overlap-handles" && isa<IntListType>(type)) ||
      (property == "overlap-tags" && isa<StringListType>(type)))
    return success();
  return emitOpError("requires a typed Area2D occupancy property");
}

LogicalResult Trigger3DReadOp::verify() {
  auto property = getValue();
  auto type = getResult().getType();
  if ((property == "overlap-count" && isa<IntType>(type)) ||
      (property == "overlap-handles" && isa<IntListType>(type)))
    return success();
  return emitOpError("requires a typed Trigger3D occupancy property");
}

LogicalResult GameClockReadOp::verify() {
  return getValue() == "tick" ? success() : emitOpError("requires the GameClock tick property");
}

LogicalResult ViewportReadOp::verify() {
  if (!isViewportProperty(getValue()))
    return emitOpError("requires a viewport geometry property");
  return success();
}

LogicalResult StackReadOp::verify() {
  auto name = getValue();
  auto type = getResult().getType();
  if (auto route = getRoute()) {
    if (!route.getDefiningOp<LiteralOp>())
      return emitOpError("requires a literal StackPage route");
    if ((name == "active" && isa<BoolType>(type)) ||
        (name == "argument" && isa<StringType>(type)) ||
        (name == "entries" && isa<StringListType>(type)) ||
        ((name == "stack-index" || name == "entry-index") && isa<IntType>(type)))
      return success();
    return emitOpError("requires a typed StackPage state property");
  }
  if (((name == "current-page" || name == "current-argument") &&
       isa<StringType>(type)) ||
      ((name == "route-path" || name == "route-arguments") &&
       isa<StringListType>(type)) ||
      (name == "depth" && isa<IntType>(type)) ||
      (name == "can-go-back" && isa<BoolType>(type)))
    return success();
  return emitOpError("requires a typed StackView state property");
}

ReadOp verification::editableRowModel(RowLinkOp link) {
  auto cell = cast<ElementOp>(link->getParentOp());
  auto row = dyn_cast<ElementOp>(cell->getParentOp());
  const bool table = row && row.getItemKind() == ItemKind::TableRow;
  const bool itemDelegate = isVirtualItemDelegate(cell);
  if (itemDelegate) {
    row = cell;
  } else if (!table) {
    row = enclosingTreeRow(cell);
    if (!row || !hasStaticEditorPath(cell, row))
      return {};
  }
  auto value = recordFieldBase(link.getInput());
  auto item = value.getDefiningOp<ParamOp>();
  const auto kind = cell.getItemKind();
  const auto type = link.getInput().getType();
  const bool text =
      kind == (table ? ItemKind::TableCell : ItemKind::TreeCell) &&
      link.getName() == "text" && isa<StringType>(type);
  const bool spin = link.getName() == "value" &&
                    ((kind == ItemKind::SpinBox && isa<IntType>(type)) ||
                     (kind == ItemKind::DoubleSpinBox && isa<FloatType>(type)));
  const bool slider = (kind == ItemKind::Slider || kind == ItemKind::Dial) &&
                      link.getName() == "value" && isa<FloatType>(type);
  const bool toggle =
      (kind == ItemKind::CheckBox || kind == ItemKind::Switch) &&
      link.getName() == "checked" && isa<BoolType>(type);
  const bool checkState = kind == ItemKind::CheckBox &&
                          link.getName() == "check-state" &&
                          isa<CheckStateType>(type);
  if ((!text && !spin && !slider && !toggle && !checkState) || row.getBody().empty() || !item)
    return {};
  auto repeats = row.getBody().front().getOps<RepeatOp>();
  if (!llvm::hasSingleElement(repeats))
    return {};
  auto repeat = *repeats.begin();
  if (repeat.getItem() != item.getValue())
    return {};
  if (value != link.getInput()) {
    auto model = dyn_cast<RecordListType>(repeat.getInput().getType());
    auto itemType = dyn_cast<RecordType>(value.getType());
    if (!model || !itemType || itemType.getName() != model.getName())
      return {};
  } else if (!text || !table ||
             !isa<StringListType>(repeat.getInput().getType())) {
    return {};
  }
  return repeat.getInput().getDefiningOp<ReadOp>();
}

LogicalResult RowLinkOp::verify() {
  auto cell = cast<ElementOp>((*this)->getParentOp());
  if (!editableRowModel(*this))
    return emitOpError(
        isVirtualItemDelegate(cell)
            ? "requires a matching field of a writable list model"
        : enclosingTreeRow(cell)
            ? "requires a matching field of a writable tree model"
            : "requires the repeated string item or a matching "
              "field of a table model property");
  if (!cell.getId().empty())
    return emitOpError("row editors must be anonymous");
  for (Operation &op : cell.getBody().front()) {
    if (&op == getOperation() || isa<AnimateOp, ShowIfOp, EndOp>(op) ||
        isExpression(op))
      continue;
    if (isVirtualItemDelegate(cell)) {
      if (isa<RepeatOp, HandlerOp, StateSelectOp, StateSetOp, StateTimingOp>(op))
        continue;
      if (auto part = dyn_cast<ElementOp>(op);
          part && isVirtualSwitchPart(cell.getItemKind(), part))
        continue;
    }
    if (auto binding = dyn_cast<BindOp>(op);
        binding && binding.getName() != getName())
      continue;
    return emitOpError("row editors require leaf controls with one field link");
  }
  return success();
}

static LogicalResult verifyInstanceLayout(Operation *op, llvm::StringRef name, Type value) {
  if (anchorTargetProperty(name) || anchorMarginProperty(name)) {
    if (!validAnchorBinding(name, value))
      return op->emitOpError("incorrect type for instance anchor property ") << name;
    return success();
  }
  auto *context = op->getContext();
  Type expected =
      llvm::StringSwitch<Type>(name)
          .Cases({"width", "height", "x", "y", "min-width", "min-height",
                  "max-width", "max-height", "preferred-width",
                  "preferred-height", "transform-origin-x", "transform-origin-y"},
                 LengthType::get(context))
          .Cases({"horizontal-stretch", "vertical-stretch", "z", "opacity",
                  "transform-rotation", "transform-scale", "transform-scale-x", "transform-scale-y"},
                 FloatType::get(context))
          .Case("transform", Transform2DType::get(context))
          .Cases({"visible", "cache-rendering-hint"}, BoolType::get(context))
          .Case("layout-direction", LayoutDirectionType::get(context))
          .Cases({"layout-order", "row", "col", "rowspan", "colspan"},
                 IntType::get(context))
          .Case("cross-axis-self-alignment",
                CrossAxisAlignmentType::get(context))
          .Default({});
  if (!expected)
    return op->emitOpError("unknown instance layout property ") << name;
  const bool relative = name != "x" && name != "y" &&
                        isa<LengthType>(expected) &&
                        isa<PercentType>(value);
  if (value != expected && !relative)
    return op->emitOpError("incorrect type for instance layout property ") << name;
  return success();
}

LogicalResult LayoutBindOp::verify() {
  return verifyInstanceLayout(*this, getName(), getInput().getType());
}
} // namespace xrack::dialect
