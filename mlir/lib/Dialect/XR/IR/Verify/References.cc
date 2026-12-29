#include "Controls.h"
#include "Module.h"
#include "mlir/IR/Builders.h"
#include "mlir/IR/OpImplementation.h"
#include "xrack/Dialect/XR/IR/XrackDialect.h"
#include "llvm/ADT/DenseSet.h"
#include "llvm/ADT/STLExtras.h"
#include "llvm/ADT/SmallVector.h"
#include "llvm/ADT/StringExtras.h"
#include "llvm/ADT/StringMap.h"
#include "llvm/ADT/StringSet.h"
#include "llvm/ADT/StringSwitch.h"
#include "llvm/ADT/Twine.h"
#include "llvm/Support/JSON.h"
#include "llvm/Support/raw_ostream.h"
#include <initializer_list>
#include <optional>
#include <utility>

namespace xrack::dialect {
using namespace ::mlir;
using namespace verification;

using Owners = llvm::StringMap<Operation *>;

llvm::StringRef scopedOwnerKey(Operation *op) {
  if (auto element = dyn_cast<ElementOp>(op)) {
    if (!isa_and_nonnull<ComponentOp>(op->getParentOp()))
      return element.getKey().value_or(element.getId());
  } else if (auto instance = dyn_cast<InstanceOp>(op)) {
    return instance.getKey();
  }
  return {};
}

bool verification::staticPropertyOwner(Operation *op) {
  for (; op && !isa<ComponentOp>(op); op = op->getParentOp())
    if (isa<ElementOp, InstanceOp>(op) &&
        !op->getRegion(0).front().getOps<RepeatOp>().empty())
      return false;
  return true;
}

static bool controlStateAvailable(ElementOp target, Operation *use) {
  for (auto owner = target; owner; owner = owner->getParentOfType<ElementOp>()) {
    auto repeats = owner.getBody().front().getOps<RepeatOp>();
    if (repeats.empty())
      continue;
    auto repeat = *repeats.begin();
    auto *scope = owner.getOperation();
    for (auto *site = use; site; site = site->getParentOp())
      if (site->getParentOp() == scope)
        return repeat->isBeforeInBlock(site);
    return false;
  }
  return true;
}

static bool overlayGeometryDomain(Operation *op) {
  for (; op; op = op->getParentOp())
    if (auto element = dyn_cast<ElementOp>(op);
        element && (element.getItemKind() == ItemKind::PopupWindow ||
                    element.getItemKind() == ItemKind::Tooltip))
      return true;
  return false;
}

static LogicalResult verifyDirectGeometryFlow(Operation *op, const Owners &owners) {
  auto dimension = [](llvm::StringRef name) {
    return llvm::StringSwitch<bool>(name)
        .Cases({"x", "y", "width", "height", "min-width", "min-height",
                "preferred-width", "preferred-height", "max-width", "max-height",
                "visible", "spacing", "layout-order", "layout-direction", "row", "col", "orientation",
                "content-width", "content-height", "viewport-height", "content-x", "content-y",
                "reserve-scroll-bar-space", "vertical-scroll-bar-policy", "horizontal-scroll-bar-policy",
                "texture-width", "texture-height", "fixed-texture-size",
                "render-scale"}, true)
        .Default(false) || name.starts_with("padding-") ||
        name.starts_with("transform-") || name == "padding" ||
        anchorTargetProperty(name) || anchorMarginProperty(name);
  };
  llvm::SmallVector<Value> values;
  if (auto bind = dyn_cast<BindOp>(op); bind && dimension(bind.getName()))
    values.push_back(bind.getInput());
  else if (auto bind = dyn_cast<LayoutBindOp>(op); bind && dimension(bind.getName()))
    values.push_back(bind.getInput());
  else if (auto link = dyn_cast<ControlLinkOp>(op); link && dimension(link.getName()))
    values.push_back(link.getInput());
  else if (auto state = dyn_cast<StateSetOp>(op); state && dimension(state.getName()))
    llvm::append_range(values, state->getOperands());
  else if (auto condition = dyn_cast<ShowIfOp>(op))
    values.push_back(condition.getInput());
  else if (auto repeat = dyn_cast<RepeatOp>(op))
    values.push_back(repeat.getInput());

  llvm::DenseSet<Operation *> seen;
  while (!values.empty()) {
    auto *definition = values.pop_back_val().getDefiningOp();
    if (!definition || !seen.insert(definition).second)
      continue;
    Operation *geometrySource = nullptr;
    if (auto read = dyn_cast<GeometryReadOp>(definition)) {
      geometrySource = owners.lookup(read.getOwner());
    } else if (auto query = dyn_cast<SpatialPoseQueryOp>(definition)) {
      geometrySource = owners.lookup(query.getOwner());
    } else if (auto query = dyn_cast<SceneViewQueryOp>(definition);
               query && query.getValue() != "render-stats") {
      geometrySource = owners.lookup(query.getOwner());
    } else if (auto read = dyn_cast<ViewportReadOp>(definition); read && isScrollBarExtent(read.getValue())) {
      geometrySource = owners.lookup(read.getOwner());
    } else if (auto read = dyn_cast<ScrollControlReadOp>(definition)) {
      if (auto bar = dyn_cast_or_null<ElementOp>(owners.lookup(read.getOwner()));
          bar && !bar.getBody().empty()) {
        auto targets = bar.getBody().front().getOps<ScrollTargetOp>();
        if (isScrollThumbMetric(read.getValue()) ||
            isScrollStateMetric(bar.getItemKind(), read.getValue()))
          geometrySource = bar;
        else if (llvm::hasSingleElement(targets))
          geometrySource = owners.lookup((*targets.begin()).getTarget());
      }
    }
    if (geometrySource && (!overlayGeometryDomain(op) || overlayGeometryDomain(geometrySource)))
      return op->emitOpError("layout feedback from a geometry read");
    llvm::append_range(values, definition->getOperands());
  }
  return success();
}

static bool validNumericControlValue(ItemKind kind, llvm::StringRef name,
                                     Type type) {
  if (name == "value")
    return (kind == ItemKind::SpinBox && isa<IntType>(type)) ||
           ((kind == ItemKind::Slider || kind == ItemKind::Dial ||
             kind == ItemKind::DoubleSpinBox) &&
            isa<FloatType>(type));
  return kind == ItemKind::RangeSlider && isa<FloatType>(type) &&
         (name == "lower-value" || name == "upper-value");
}

static bool hasWritableStyledContent(ElementOp element) {
  return element &&
         llvm::any_of(element.getBody().front().getOps<ControlLinkOp>(),
                      [](ControlLinkOp link) {
                        return link.getName() == "styled-content";
                      });
}

static bool validControlAlias(ElementOp element, llvm::StringRef name, Type type) {
  if (!element || !staticPropertyOwner(element))
    return false;
  auto kind = element.getItemKind();
  if (name == "text" && hasWritableStyledContent(element))
    return false;
  if (name == "text" && isa<StringType>(type))
    return llvm::is_contained(
        std::initializer_list<ItemKind>{ItemKind::TextInput, ItemKind::LineEdit,
                              ItemKind::SearchField, ItemKind::TextEdit,
                              ItemKind::TextArea},
        kind);
  if (name == "checked" && isa<BoolType>(type)) {
    if (kind == ItemKind::Switch)
      return true;
    return kind == ItemKind::CheckBox &&
           llvm::none_of(element.getBody().front(), [](Operation &op) {
             auto name = op.getAttrOfType<StringAttr>("name");
             return isa<BindOp, ControlLinkOp>(op) && name &&
                    (name.getValue() == "tristate" ||
                     name.getValue() == "check-state");
           });
  }
  return validNumericControlValue(kind, name, type);
}

static bool writableFromParent(llvm::StringRef visibility) {
  return visibility == "in" || visibility == "in-out";
}

static LogicalResult verifyReference(Operation *op, const Owners &owners,
                                     const Components &components,
                                     llvm::StringRef owner,
                                     llvm::StringRef name, Type type,
                                     bool write, bool requireInOut = false) {
  Operation *scope = owners.lookup(owner);
  if (!scope)
    return op->emitOpError("unknown property owner ") << owner;
  auto instance = dyn_cast<InstanceOp>(scope);
  if (instance)
    scope = components.lookup(instance.getComponent());
  for (auto property : scope->getRegion(0).front().getOps<PropertyOp>()) {
    if (property.getName() != name)
      continue;
    auto visibility = property.getVisibility();
    if (requireInOut && visibility != "in-out")
      return op->emitOpError("requires an in-out component property ") << name;
    bool external = instance || owner.starts_with("__global_");
    if (external && visibility == "private")
      return op->emitOpError("cannot access private property ") << name;
    if (write &&
        (property.getMode().value_or("") == "formula" ||
         (external ? !writableFromParent(visibility) : visibility == "in")))
      return op->emitOpError("cannot write read-only property ") << name;
    if (property.getInitial().getType() != type)
      return op->emitOpError("property type mismatch for ")
             << owner << "." << name;
    return success();
  }
  return op->emitOpError("unknown property ") << owner << "." << name;
}

static LogicalResult verifyPropertyLinkCycles(const Owners &owners) {
  llvm::StringMap<llvm::StringMap<Operation *>> links;
  for (const auto &entry : owners) {
    auto index = [&](Block &block) {
      for (auto &op : block) {
        auto alias = dyn_cast<PropertyOp>(op);
        if (isa<InstanceLinkOp, ControlLinkOp>(op) ||
            (alias && alias.getAlias().value_or("") == "true"))
          links[entry.getKey()].try_emplace(
              op.getAttrOfType<StringAttr>("name").getValue(), &op);
      }
    };
    auto &body = entry.getValue()->getRegion(0).front();
    index(body);
    if (isa<ComponentOp>(entry.getValue()))
      for (auto root : body.getOps<ElementOp>())
        index(root.getBody().front());
  }
  llvm::DenseSet<Operation *> checked;
  for (const auto &entry : links)
    for (const auto &start : entry.getValue()) {
      llvm::DenseSet<Operation *> chain;
      for (Operation *link = start.getValue(); link && !checked.contains(link);) {
        if (!chain.insert(link).second)
          return link->emitOpError(isa<InstanceLinkOp>(link)
                                       ? "cyclic instance property link"
                                       : "cyclic property alias");
        auto *reference = link->getOperand(0).getDefiningOp();
        if (!isa_and_nonnull<ReadOp, ControlReadOp>(reference))
          break;
        auto target = reference->getAttrOfType<StringAttr>("owner");
        auto owner = links.find(target ? target.getValue() : "root");
        link = owner == links.end() ? nullptr : owner->getValue().lookup(
            reference->getAttrOfType<StringAttr>("value").getValue());
      }
      for (auto *link : chain)
        checked.insert(link);
    }
  return success();
}

bool verification::matchesDeclaredType(Type type, llvm::StringRef declared) {
  if (auto record = dyn_cast<RecordType>(type))
    return record.getName() == declared;
  if (auto list = dyn_cast<RecordListType>(type))
    return declared.consume_front("[") && declared.consume_back("]") &&
           list.getName() == declared;
  std::string printed;
  llvm::raw_string_ostream stream(printed);
  type.print(stream);
  auto spelling = llvm::StringRef(stream.str());
  if (declared == "[string]")
    declared = "stringlist";
  else if (declared == "[int]")
    declared = "intlist";
  else if (declared == "[Date]")
    declared = "datelist";
  else if (declared == "[hit3d]" || declared == "[Hit3D]")
    declared = "hit3dlist";
  else if (declared == "[physicscontact3d]" || declared == "[PhysicsContact3D]")
    declared = "physicscontact3dlist";
  else if (declared == "[physicshit3d]" || declared == "[PhysicsHit3D]")
    declared = "physicshit3dlist";
  else if (declared == "styled-text")
    declared = "styledtext";
  return spelling.consume_front("!xr.") && spelling == declared.lower();
}

static Type repeatedItemType(Type model) {
  auto *context = model.getContext();
  if (auto list = dyn_cast<RecordListType>(model))
    return RecordType::get(context, list.getName());
  if (isa<StringListType>(model))
    return StringType::get(context);
  if (isa<IntListType>(model))
    return IntType::get(context);
  if (isa<DateListType>(model))
    return DateType::get(context);
  if (isa<Hit3DListType>(model))
    return Hit3DType::get(context);
  if (isa<PhysicsContact3DListType>(model))
    return PhysicsContact3DType::get(context);
  if (isa<PhysicsHit3DListType>(model))
    return PhysicsHit3DType::get(context);
  if (isa<TouchPointsType>(model))
    return TouchPointType::get(context);
  if (isa<InstanceTable3DType>(model))
    return Instance3DType::get(context);
  return model;
}

LogicalResult ModelEditOp::verify() {
  bool local = bool(getModel().getDefiningOp<VariableOp>());
  if (auto callback = (*this)->getParentOfType<CallbackOp>();
      !local && callback && callback.getPure().value_or("false") == "true")
    return emitOpError("model edits are not allowed in a pure callback");
  if (!local && !getModel().getDefiningOp<ReadOp>())
    return emitOpError("model edits require a writable model property");
  auto args = getArgs();
  auto row = repeatedItemType(getModel().getType());
  auto method = getMethod();
  if ((method == "append" && args.size() == 1 && args[0].getType() == row) ||
      ((method == "insert" || method == "set") && args.size() == 2 &&
       isa<IntType>(args[0].getType()) && args[1].getType() == row) ||
      (method == "remove" && args.size() == 1 && isa<IntType>(args[0].getType())) ||
      (method == "move" && args.size() == 2 && isa<IntType>(args[0].getType()) &&
       isa<IntType>(args[1].getType())) ||
      (method == "clear" && args.empty()))
    return success();
  return emitOpError("invalid model edit method or argument types");
}

LogicalResult ModelLambdaOp::verify() {
  if (getBody().empty() || getBody().front().empty() || getItem().empty())
    return emitOpError("requires a named item and expression body");
  auto &block = getBody().front();
  auto yield = dyn_cast_or_null<ModelYieldOp>(block.back().getPrevNode());
  if (!yield)
    return emitOpError("requires a final xr.model_yield");
  for (Operation &child : block)
    if (&child != yield.getOperation() && !isa<EndOp>(child) && !isExpression(child))
      return child.emitOpError("expected a model lambda expression");
  auto result = getResult().getType();
  auto body = yield.getInput().getType();
  auto method = getValue();
  if (getFallback() && getFallback().getType() != result)
    return emitOpError("fallback does not match result");
  if (method == "sum" && getFallback() && body == result &&
      isa<IntType, FloatType, LengthType>(body))
    return success();
  if (!isa<BoolType>(body))
    return emitOpError("predicate must return bool");
  if (method == "find" && getFallback() && result == repeatedItemType(getModel().getType()))
    return success();
  if (!getFallback() &&
      ((method == "filter" && result == getModel().getType()) ||
       (method == "find-index" && isa<IntType>(result)) ||
       ((method == "all" || method == "any") && isa<BoolType>(result))))
    return success();
  return emitOpError("invalid model lambda result");
}

LogicalResult ModelItemOp::verify() {
  for (auto *op = (*this)->getParentOp(); op; op = op->getParentOp()) {
    auto query = dyn_cast<ModelLambdaOp>(op);
    if (query && query.getItem() == getValue()) {
      if (repeatedItemType(query.getModel().getType()) != getResult().getType())
        return emitOpError("model item type mismatch");
      return success();
    }
  }
  return emitOpError("unknown model item");
}

LogicalResult ModelFindOp::verify() {
  if (getResult().getType() != repeatedItemType(getModel().getType()))
    return emitOpError("model row type must match the fallback and result");
  return success();
}

LogicalResult ModelAtOp::verify() {
  if (getResult().getType() != repeatedItemType(getModel().getType()))
    return emitOpError("model row type must match the fallback and result");
  return success();
}


LogicalResult EnumMatchOp::verify() {
  if (getBody().empty())
    return emitOpError("requires an enum match body");
  uint64_t ordinal = 0;
  llvm::StringSet<> names;
  for (Operation &child : getBody().front()) {
    if (isa<EndOp>(child))
      continue;
    auto arm = dyn_cast<EnumCaseOp>(child);
    if (!arm || arm.getOrdinal() != ordinal++ || arm.getName().empty() ||
        !llvm::all_of(arm.getName(), [](char c) { return llvm::isAlnum(c) || c == '_'; }) ||
        !names.insert(arm.getName()).second)
      return child.emitOpError("expected a unique enum match case in declaration order");
  }
  if (ordinal == 0)
    return emitOpError("requires at least one enum case");
  return success();
}

LogicalResult EnumCaseOp::verify() {
  auto parent = (*this)->getParentOfType<EnumMatchOp>();
  if (!parent || getBody().empty() || getBody().front().empty())
    return emitOpError("requires a body in an enum match");
  auto yield = dyn_cast_or_null<EnumResultOp>(getBody().front().back().getPrevNode());
  if (!yield || yield.getInput().getType() != parent.getResult().getType())
    return emitOpError("requires a final xr.enum_result of the match result type");
  for (Operation &child : getBody().front()) {
    if (&child != yield.getOperation() && !isa<EndOp>(child) && !isExpression(child))
      return child.emitOpError("expected an enum arm expression");
  }
  return success();
}

LogicalResult MatchEnumOp::verify() {
  if (getArms().empty())
    return emitOpError("requires at least one arm");
  for (Value arm : getArms()) {
    if (arm.getType() != getResult().getType())
      return emitOpError("each arm must match the result type");
  }
  return success();
}

LogicalResult LoopParamOp::verify() {
  auto name = getValue();
  for (auto *scope = (*this)->getParentOp(); scope; scope = scope->getParentOp()) {
    if (auto loop = dyn_cast<ForOp>(scope)) {
      Type expected;
      if (name == loop.getItem())
        expected = repeatedItemType(loop.getModel().getType());
      else if (!name.empty() && name == loop.getIndex())
        expected = IntType::get(getContext());
      if (expected) {
        if (getResult().getType() != expected)
          return emitOpError("loop binding type mismatch for ") << name;
        return success();
      }
    }
  }
  return emitOpError("unknown loop binding ") << name;
}

static LogicalResult verifyParameter(ParamOp param) {
  auto name = param.getValue();
  auto type = param.getResult().getType();
  auto checkType = [&](Type expected) -> LogicalResult {
    if (type != expected)
      return param.emitOpError("parameter type mismatch for ") << name;
    return success();
  };
  auto *scope = param->getParentOp();
  while (isa<IfOp, ForOp, EnumMatchOp, EnumCaseOp, ModelLambdaOp>(scope))
    scope = scope->getParentOp();
  bool allowsRow = true;
  if (isa<CallbackOp, HandlerOp>(scope)) {
    auto parsed = llvm::json::parse(
        scope->getAttrOfType<StringAttr>("parameters").getValue());
    if (!parsed) {
      llvm::consumeError(parsed.takeError());
      return param.emitOpError("invalid parameter declaration");
    }
    auto *parameters = parsed->getAsArray();
    if (!parameters)
      return param.emitOpError("invalid parameter declaration");
    for (auto &parameter : *parameters) {
      auto *object = parameter.getAsObject();
      if (!object || object->getString("name") != name)
        continue;
      auto declared = object->getString("ty");
      if (!declared || !matchesDeclaredType(type, *declared))
        return param.emitOpError("parameter type mismatch for ") << name;
      return success();
    }
    auto *owner = scope->getParentOp();
    allowsRow = isa<InstanceOp>(owner);
    if (auto element = dyn_cast<ElementOp>(owner)) {
      auto handler = dyn_cast<HandlerOp>(scope);
      allowsRow = handler && (isVirtualItemDelegate(element) ||
                              (element.getItemKind() == ItemKind::StyledText &&
                               (handler.getName() == "link-activated" ||
                                handler.getName() == "link-hovered")) ||
                              (isPushButton(element.getItemKind()) &&
                               (handler.getName() == "clicked" ||
                                handler.getName() == "toggled")));
    }
  } else if (auto parser = dyn_cast<ClipboardPasteOp>(scope)) {
    if (name == parser.getTextParameter())
      return checkType(StringType::get(param.getContext()));
  }

  if (allowsRow) {
    for (auto *owner = scope; owner && !isa<ComponentOp>(owner);
         owner = owner->getParentOp()) {
      if (!isa<ElementOp, InstanceOp>(owner))
        continue;
      for (auto repeat : owner->getRegion(0).front().getOps<RepeatOp>()) {
        // The model expression is evaluated in the enclosing row, before this
        // repeat introduces its item and index.
        if (owner == scope && param->isBeforeInBlock(repeat.getOperation()))
          continue;
        if (name == repeat.getItem())
          return checkType(repeatedItemType(repeat.getInput().getType()));
        if (!name.empty() && name == repeat.getIndex())
          return checkType(IntType::get(param.getContext()));
      }
    }
  }

  auto visualTemplate = enclosingVisualTemplate(param);
  auto templateKind =
      visualTemplate ? visualTemplate.getItemKind() : ItemKind::Invalid;
  auto *context = param.getContext();
  Type expected;
  if (templateKind == ItemKind::SplitHandle) {
    if (name == "handle-index")
      expected = IntType::get(context);
    else if (name == "handle-orientation")
      expected = OrientationType::get(context);
    else if (name == "handle-hovered" || name == "handle-pressed")
      expected = BoolType::get(context);
  } else if (templateKind == ItemKind::SectionHeader) {
    if (name == "section-label")
      expected = StringType::get(context);
    else if (name == "section-first-index" || name == "section-count")
      expected = IntType::get(context);
    else if (name == "section-pinned")
      expected = BoolType::get(context);
  } else if (templateKind == ItemKind::ComboOption ||
             templateKind == ItemKind::TumblerOption ||
             templateKind == ItemKind::PathViewOption) {
    const bool tumbler = templateKind != ItemKind::ComboOption;
    if (name == "option-data") {
      expected = tumbler ? Type(IntType::get(context)) : Type(StringType::get(context));
      if (auto combo = dyn_cast<ElementOp>(visualTemplate->getParentOp())) {
        for (auto binding : combo.getBody().front().getOps<BindOp>()) {
          if (binding.getName() == "model") {
            expected = repeatedItemType(binding.getInput().getType());
            break;
          }
        }
      }
    } else if (name == "option-text")
      expected = StringType::get(context);
    else if (name == "option-index")
      expected = IntType::get(context);
    else if (name == "option-enabled" || name == "option-selected" ||
             (!tumbler && name == "option-highlighted"))
      expected = BoolType::get(context);
    else if ((tumbler && name == "option-displacement") ||
             (templateKind == ItemKind::PathViewOption &&
              name == "option-progress"))
      expected = FloatType::get(context);
  } else if (templateKind == ItemKind::DayCell) {
    if (name == "cell-date")
      expected = DateType::get(context);
    else if (name == "cell-index" || name == "cell-weekday" || name == "cell-week" ||
             name == "cell-week-year")
      expected = IntType::get(context);
    else if (name == "cell-selected" || name == "cell-today" || name == "cell-in-month" ||
             name == "cell-enabled" || name == "cell-in-range" ||
             name == "cell-range-start" || name == "cell-range-end")
      expected = BoolType::get(context);
  }
  if (templateKind != ItemKind::Invalid) {
    if (type != expected)
      return param.emitOpError("invalid ") << templateKind << " parameter or type";
    return success();
  }
  return param.emitOpError("unknown parameter ") << name;
}

static LogicalResult verifyCall(Operation *op, const Owners &owners,
                                const Components &components,
                                llvm::StringRef owner, llvm::StringRef name,
                                Type result) {
  Operation *target = owners.lookup(owner);
  if (auto instance = dyn_cast_or_null<InstanceOp>(target))
    target = components.lookup(instance.getComponent());
  if (!isa_and_nonnull<ComponentOp, ElementOp>(target))
    return op->emitOpError("unknown callback owner ") << owner;

  for (auto callback : target->getRegion(0).front().getOps<CallbackOp>()) {
    if (callback.getName() != name)
      continue;
    if (callback->hasAttr("xr.signal") != isa<EmitOp>(op))
      return op->emitOpError("signal and invocation kind disagree for ") << name;
    if (isa<EmitOp>(op)) {
      bool root = owner == "root" && target == op->getParentOfType<ComponentOp>().getOperation();
      bool composed = isa<ElementOp>(target) && target->isAncestor(op) &&
                      callback.getComposedBody().value_or("") == "true";
      if (!root && !composed)
        return op->emitOpError("only the declaring component can emit a signal");
    }
    if (callback->hasAttr("xr.private") && isa<ComponentOp>(target) &&
        target != op->getParentOfType<ComponentOp>().getOperation())
      return op->emitOpError("private function called from another component: ") << name;
    if (!callback.getPure() && op->getParentOfType<ModelLambdaOp>())
      return op->emitOpError("impure callback in a model lambda: ") << name;
    auto enclosing = op->getParentOfType<CallbackOp>();
    if (!callback.getPure() && !op->getParentOfType<HandlerOp>() &&
        (!enclosing || enclosing.getPure()))
      return op->emitOpError("impure callback in a pure context: ") << name;

    auto parsed = llvm::json::parse(callback.getParameters());
    if (!parsed) {
      llvm::consumeError(parsed.takeError());
      return op->emitOpError("invalid callback signature for ") << name;
    }
    auto *parameters = parsed->getAsArray();
    if (!parameters || parameters->size() != op->getNumOperands())
      return op->emitOpError("incorrect argument count for callback ") << name;
    for (unsigned index = 0; index < parameters->size(); ++index) {
      auto *param = (*parameters)[index].getAsObject();
      auto declared = param ? param->getString("ty") : std::nullopt;
      if (!declared ||
          !matchesDeclaredType(op->getOperand(index).getType(), *declared))
        return op->emitOpError("incorrect argument type for callback ")
               << name << " at argument " << (index + 1);
    }
    if (result) {
      auto returned = dyn_cast_or_null<ReturnOp>(
          callback.getBody().front().getTerminator()->getPrevNode());
      if (!returned || returned.getInput().getType() != result)
        return op->emitOpError("incorrect result type for callback ") << name;
    }
    return success();
  }
  return op->emitOpError("unknown callback ") << owner << "." << name;
}

static CallbackOp lookupCallback(const Owners &owners, const Components &components,
                                 llvm::StringRef owner, llvm::StringRef name) {
  auto *scope = owners.lookup(owner);
  if (auto instance = dyn_cast_or_null<InstanceOp>(scope))
    scope = components.lookup(instance.getComponent());
  if (scope)
    for (auto callback : scope->getRegion(0).front().getOps<CallbackOp>())
      if (callback.getName() == name)
        return callback;
  return {};
}

static Type callbackResult(CallbackOp callback) {
  auto returned = dyn_cast_or_null<ReturnOp>(callback.getBody().front().getTerminator()->getPrevNode());
  return returned ? returned.getInput().getType() : Type{};
}

static LogicalResult verifyCallbackSignature(CallbackOp callback, CallbackOp target) {
  if (!target)
    return callback.emitOpError("unknown callback target");
  if (callback->hasAttr("xr.signal") != target->hasAttr("xr.signal"))
    return callback.emitOpError("signals require signal handlers and cannot be aliased");
  if (callback.getPure() != target.getPure())
    return callback.emitOpError("callback purity must match its target");
  if (target->hasAttr("xr.method") || target->hasAttr("xr.private"))
    return callback.emitOpError("a fixed or private method cannot be overridden");
  auto parse = [](CallbackOp op) -> std::optional<llvm::json::Value> {
    auto json = llvm::json::parse(op.getParameters());
    if (!json) {
      llvm::consumeError(json.takeError());
      return std::nullopt;
    }
    return std::move(*json);
  };
  auto left = parse(callback);
  auto right = parse(target);
  auto *a = left ? left->getAsArray() : nullptr;
  auto *b = right ? right->getAsArray() : nullptr;
  if (!a || !b || a->size() != b->size() || callbackResult(callback) != callbackResult(target))
    return callback.emitOpError("callback signature must match its target");
  for (auto [value, expected] : llvm::zip(*a, *b))
    if (!value.getAsObject() || !expected.getAsObject() ||
        value.getAsObject()->getString("ty") != expected.getAsObject()->getString("ty"))
      return callback.emitOpError("callback parameter type must match its target");
  return success();
}

static LogicalResult verifyCallbackAliasCycles(ComponentOp component, const Owners &owners,
                                               const Components &components) {
  llvm::DenseSet<Operation *> checked;
  for (const auto &entry : owners)
    for (auto start : entry.getValue()->getRegion(0).front().getOps<CallbackOp>()) {
      llvm::DenseSet<Operation *> chain;
      for (auto alias = start; alias && alias.getAliasOwner() &&
           alias->getParentOfType<ComponentOp>() == component &&
           !checked.contains(alias.getOperation());) {
        if (!chain.insert(alias.getOperation()).second)
          return alias.emitOpError("cyclic callback alias");
        alias = lookupCallback(owners, components, *alias.getAliasOwner(),
                               alias.getAliasName().value_or(""));
      }
      for (auto *callback : chain)
        checked.insert(callback);
    }
  return success();
}

static LogicalResult indexReferenceOwners(ComponentOp component,
                                          const Components &components,
                                          Owners &owners) {
  owners.try_emplace("root", component.getOperation());
  auto indexed = component.walk([&](Operation *op) -> WalkResult {
    if (auto instance = dyn_cast<InstanceOp>(op)) {
      if (auto target = components.lookup(instance.getComponent()); !target || target.getGlobal()) {
        op->emitOpError("unknown component ") << instance.getComponent();
        return WalkResult::interrupt();
      } else if (instance->getAttr("xr.object") != target->getAttr("xr.object")) {
        op->emitOpError("Object instance must match its component declaration");
        return WalkResult::interrupt();
      }
    }
    llvm::StringRef key = scopedOwnerKey(op);
    if (!key.empty() && !owners.try_emplace(key, op).second) {
      op->emitOpError("duplicate property owner ") << key;
      return WalkResult::interrupt();
    }
    return WalkResult::advance();
  });
  if (indexed.wasInterrupted())
    return failure();

  llvm::SmallVector<std::string> globalKeys;
  for (const auto &entry : components) {
    auto target = entry.getValue();
    if (target.getGlobal() && target != component)
      globalKeys.push_back(("__global_" + entry.getKey()).str());
  }
  for (const auto &key : globalKeys)
    owners.try_emplace(key, components.lookup(llvm::StringRef(key).drop_front(9)));
  return success();
}

static LogicalResult verifyOwnerMembers(const Owners &owners) {
  for (const auto &entry : owners) {
    llvm::StringMap<PropertyOp> properties;
    for (auto property :
         entry.getValue()->getRegion(0).front().getOps<PropertyOp>()) {
      if (!properties.try_emplace(property.getName(), property).second)
        return property.emitOpError("duplicate property ")
               << property.getName();
      auto visibility = property.getVisibility();
      if (visibility != "out" && visibility != "private" &&
          !writableFromParent(visibility))
        return property.emitOpError("invalid property visibility ")
               << visibility;
    }
    llvm::StringSet<> callbacks;
    for (auto callback : entry.getValue()->getRegion(0).front().getOps<CallbackOp>()) {
      // An instance can subscribe more than once. The declaration itself
      // must still be unique and every listener must match its target.
      bool listener = isa<InstanceOp>(entry.getValue()) && callback->hasAttr("xr.signal");
      if (properties.count(callback.getName()) ||
          (!callbacks.insert(callback.getName()).second && !listener))
        return callback.emitOpError("duplicate or conflicting callback ") << callback.getName();
    }
  }
  return success();
}

using CheckGroupLinks = llvm::StringMap<llvm::SmallVector<llvm::StringRef>>;

static LogicalResult verifyCheckGroupCycles(ComponentOp component,
                                            const CheckGroupLinks &checkGroupLinks) {
  llvm::StringSet<> activeGroups, checkedGroups;
  auto acyclic = [&](auto &&self, llvm::StringRef group) -> bool {
    if (checkedGroups.contains(group))
      return true;
    if (!activeGroups.insert(group).second)
      return false;
    auto next = checkGroupLinks.find(group);
    if (next != checkGroupLinks.end())
      for (auto target : next->second)
        if (!self(self, target))
          return false;
    activeGroups.erase(group);
    checkedGroups.insert(group);
    return true;
  };
  for (const auto &entry : checkGroupLinks)
    if (!acyclic(acyclic, entry.getKey()))
      return component.emitOpError("cyclic check group links");
  return success();
}

LogicalResult verification::verifyReferences(ComponentOp component,
                                              const Components &components,
                                              const ComboValueTypes &comboValues) {
  Owners owners;
  if (failed(indexReferenceOwners(component, components, owners)) ||
      failed(verifyOwnerMembers(owners)))
    return failure();

  auto elementOwner = [&](llvm::StringRef name) -> ElementOp {
    auto *target = owners.lookup(name);
    auto view = dyn_cast_or_null<ElementOp>(target);
    if (target == component.getOperation()) {
      auto roots = component.getBody().front().getOps<ElementOp>();
      if (!roots.empty())
        view = *roots.begin();
    }
    return view;
  };
  auto stackOwner = [&](llvm::StringRef name) -> ElementOp {
    auto view = elementOwner(name);
    return view && view.getItemKind() == ItemKind::StackView ? view
                                                             : ElementOp{};
  };
  auto verifyViewport = [&](Operation *op, llvm::StringRef name,
                            bool indexed) -> LogicalResult {
    auto target = elementOwner(name);
    if (!target || !(indexed ? isVirtualView(target.getItemKind())
                             : isViewport(target.getItemKind())))
      return op->emitOpError("requires a scrollable element supporting the operation");
    if (!isStaticViewport(target))
      return op->emitOpError("requires a statically addressed viewport");
    return success();
  };
  CheckGroupLinks checkGroupLinks;
  llvm::StringMap<llvm::StringSet<>> actionGroupValues;
  auto references = component.walk([&](Operation *op) -> WalkResult {
    if (failed(verifyDirectGeometryFlow(op, owners)))
      return WalkResult::interrupt();
    LogicalResult result = success();
    if (auto property = dyn_cast<PropertyOp>(op);
        property && property.getAlias().value_or("") == "true") {
      if (!staticPropertyOwner(op->getParentOp()))
        result = op->emitOpError("property aliases require statically addressed endpoints");
      else if (auto read = property.getInitial().getDefiningOp<ReadOp>()) {
        auto owner = read.getOwner().value_or("root");
        result = verifyReference(op, owners, components, owner, read.getValue(),
                                 read.getResult().getType(), true);
        if (succeeded(result) && !staticPropertyOwner(owners.lookup(owner)))
          result = op->emitOpError("property aliases require statically addressed endpoints");
      }
    } else if (auto binding = dyn_cast<BindOp>(op); binding && binding.getName() == "reorderable") {
      auto group = dyn_cast<ElementOp>(op->getParentOp());
      if (!group || (group.getItemKind() != ItemKind::TabBar &&
                     group.getItemKind() != ItemKind::TabWidget))
        result = op->emitOpError("reorderable requires a TabBar or TabWidget");
      else if (auto read = writableNavigationModelRead(group))
        result = verifyReference(op, owners, components, read.getOwner().value_or("root"),
                                 read.getValue(), read.getResult().getType(), true);
    } else if (auto param = dyn_cast<ParamOp>(op)) {
      result = verifyParameter(param);
    } else if (auto control = dyn_cast<ControlReadOp>(op)) {
      if (!validControlAlias(elementOwner(control.getOwner()), control.getValue(), control.getResult().getType()))
        result = op->emitOpError("requires a supported writable control property of matching type");
    } else if (auto read = dyn_cast<ReadOp>(op)) {
      auto owner = read.getOwner().value_or("root");
      if (op->getParentOfType<ClipboardPasteOp>() && !staticPropertyOwner(owners.lookup(owner)))
        result = op->emitOpError("clipboard-paste cannot read a row component instance");
      else
        result = verifyReference(
          op, owners, components, read.getOwner().value_or("root"),
          read.getValue(), read.getResult().getType(), false);
    } else if (isa<DynamicActionOp, DynamicReadOp>(op)) {
      auto target = elementOwner(op->getAttrOfType<StringAttr>("owner").getValue());
      if (!target || !staticPropertyOwner(target) ||
          (target.getItemKind() != ItemKind::DynamicContainer &&
           target.getItemKind() != ItemKind::Repeater3D &&
           target.getItemKind() != ItemKind::Loader3D)) {
        result = op->emitOpError("requires a statically addressed DynamicContainer, Repeater3D, or Loader3D owner");
      } else if (target.getItemKind() == ItemKind::Loader3D) {
        auto [verb, rest] = op->getAttrOfType<StringAttr>("value").getValue().split(':');
        auto [component, member] = rest.split(':');
        auto candidates = target.getBody().front().getOps<InstanceOp>();
        const auto handle = (llvm::Twine(component) + "Handle").str();
        const auto isHandle = [&](Type type) {
          auto record = dyn_cast<RecordType>(type);
          return record && record.getName() == handle;
        };
        const auto count = op->getNumOperands();
        const bool declared = !component.empty() &&
            llvm::any_of(candidates, [&](InstanceOp candidate) {
              return candidate.getComponent() == component;
            });
        if (!declared || count == 0 || !isa<IntType>(op->getOperand(count - 1).getType())) {
          result = op->emitOpError("Loader3D access requires a declared candidate type and selected index");
        } else if (verb == "item") {
          if (!isa<DynamicReadOp>(op) || count != 1 || !member.empty() ||
              !isHandle(op->getResult(0).getType()))
            result = op->emitOpError("Loader3D item requires a matching component handle result");
        } else if (count < 2 || !isHandle(op->getOperand(0).getType())) {
          result = op->emitOpError("Loader3D access requires a matching component handle");
        } else if (isa<DynamicReadOp>(op)) {
          if (verb == "is-mounted") {
            if (count != 2 || !member.empty() || !isa<BoolType>(op->getResult(0).getType()))
              result = op->emitOpError("invalid Loader3D is-mounted query");
          } else if (verb != "get" || count != 3 || member.empty() ||
                     op->getResult(0).getType() != op->getOperand(1).getType()) {
            result = op->emitOpError("unsupported Loader3D read");
          }
        } else if (member.empty() ||
                   (verb == "set" && count != 3) ||
                   (verb == "call-value" &&
                    (count < 3 || op->getResult(0).getType() != op->getOperand(1).getType())) ||
                   (verb != "set" && verb != "call" && verb != "call-value")) {
          result = op->emitOpError("unsupported Loader3D command");
        } else if (verb != "call-value" && !isa<BoolType>(op->getResult(0).getType())) {
          result = op->emitOpError("Loader3D command requires a boolean result");
        }
      } else if (target.getItemKind() == ItemKind::Repeater3D) {
        auto verb = op->getAttrOfType<StringAttr>("value").getValue().split(':').first;
        if (isa<DynamicReadOp>(op)) {
          if (verb == "count") {
            if (op->getNumOperands() != 0 || !isa<IntType>(op->getResult(0).getType()))
              result = op->emitOpError("Repeater3D count requires an integer result");
          } else if (verb == "object-at") {
            if (op->getNumOperands() != 1 || !isa<IntType>(op->getOperand(0).getType()) ||
                !isa<RecordType>(op->getResult(0).getType()))
              result = op->emitOpError("Repeater3D object-at requires an index and a component handle result");
          } else if (verb != "is-mounted" && verb != "get") {
            result = op->emitOpError("unsupported Repeater3D read");
          }
        } else if (verb != "set" && verb != "call" && verb != "call-value") {
          result = op->emitOpError("unsupported Repeater3D command");
        }
      }
      if (isa<DynamicActionOp>(op)) {
        auto callback = op->getParentOfType<CallbackOp>();
        if (!op->getParentOfType<HandlerOp>() && (!callback || callback.getPure()))
          result = op->emitOpError("dynamic component mutations require an effectful callback");
      }
    } else if (isa<Loader3DSceneOp, Loader3DExternalSceneOp, Loader3DProgressOp>(op)) {
      auto loader = elementOwner(op->getAttrOfType<StringAttr>("owner").getValue());
      if (!loader || loader.getItemKind() != ItemKind::Loader3D || !staticPropertyOwner(loader))
        result = op->emitOpError("requires a statically addressed Loader3D owner");
      else if (!isa<Loader3DProgressOp>(op) && op->getNumOperands() != 5 &&
               (op->getNumOperands() != 7 ||
                !isa<FloatType>(op->getOperand(5).getType()) ||
                !isa<BoolType>(op->getOperand(6).getType())))
        result = op->emitOpError("Loader3D appearance requires an opacity float and a visibility bool");
    } else if (isa<LoaderExternalStatusOp, LoaderMountedOp, LoaderSceneOp, LoaderExternalSceneOp>(op)) {
      auto loader = elementOwner(op->getAttrOfType<StringAttr>("owner").getValue());
      if (!loader || (loader.getItemKind() != ItemKind::Loader && loader.getItemKind() != ItemKind::Loader3D) ||
          !staticPropertyOwner(loader))
        result = op->emitOpError("requires a statically addressed Loader owner");
    } else if (auto read = dyn_cast<Repeater3DSceneOp>(op)) {
      auto repeater = elementOwner(read.getOwner());
      if (!repeater || repeater.getItemKind() != ItemKind::Repeater3D ||
          !staticPropertyOwner(repeater))
        result = op->emitOpError("requires a statically addressed Repeater3D owner");
      else if (op->getNumOperands() != 0 && !validSceneMountPlacement(op))
        result = op->emitOpError("Repeater3D placement requires position, orientation, scale, pivot, opacity and visibility");
    } else if (auto read = dyn_cast<StackReadOp>(op)) {
      auto view = stackOwner(read.getOwner());
      if (!view)
        result = op->emitOpError("requires a StackView owner");
      else if (auto route = read.getRoute())
        result = verifyStackRoute(op, view, route);
    } else if (isa<TextAcceptsOp, TextValidityOp>(op)) {
      auto target = elementOwner(op->getAttrOfType<StringAttr>("owner").getValue());
      auto property = isa<TextValidityOp>(op) ? "input-validity" : "acceptable-input";
      if (!target || !staticPropertyOwner(target) ||
          op->getAttrOfType<StringAttr>("value").getValue() != property ||
          !llvm::is_contained(
              std::initializer_list<ItemKind>{ItemKind::TextInput, ItemKind::LineEdit,
                                    ItemKind::TextEdit, ItemKind::TextArea,
                                    ItemKind::ComboBox},
              target.getItemKind()))
        result = op->emitOpError() << property << " requires a statically addressed text editor";
    } else if (auto read = dyn_cast<MediaReadOp>(op)) {
      auto target = elementOwner(read.getOwner());
      auto name = read.getValue();
      if (!target ||
          !((target.getItemKind() == ItemKind::MediaPlayer &&
             name != "loops-remaining") ||
            (target.getItemKind() == ItemKind::SoundEffect &&
             (name == "ready" || name == "playing" || name == "status" ||
              name == "error" || name == "loops-remaining"))))
        result = op->emitOpError("requires a media owner exposing this state property");
    } else if (auto read = dyn_cast<ImagePlaybackReadOp>(op)) {
      auto target = elementOwner(read.getOwner());
      if (!target || target.getItemKind() != ItemKind::AnimatedImage)
        result = op->emitOpError("requires an AnimatedImage owner");
    } else if (isa<SceneTouchOp, SceneHitTouchOp>(op)) {
      auto target = op->getAttrOfType<StringAttr>("owner");
      auto owner = target ? elementOwner(target.getValue()) : ElementOp{};
      if (!owner || owner.getItemKind() != ItemKind::SceneView3D ||
          !staticPropertyOwner(owner))
        result = op->emitOpError("requires a statically addressed SceneView3D");
    } else if (auto query = dyn_cast<SceneViewQueryOp>(op)) {
      auto owner = elementOwner(query.getOwner());
      if (!owner || owner.getItemKind() != ItemKind::SceneView3D ||
          !staticPropertyOwner(owner))
        result = op->emitOpError("requires a statically addressed SceneView3D");
    } else if (isa<GeometryReadOp, TextQueryOp, SpatialPoseQueryOp, Camera2DQueryOp, Trigger3DReadOp>(op)) {
      auto ownerName = op->getAttrOfType<StringAttr>("owner").getValue();
      auto value = op->getAttrOfType<StringAttr>("value").getValue();
      auto *owner = owners.lookup(ownerName);
      auto element = elementOwner(ownerName);
      if (auto instance = dyn_cast_or_null<InstanceOp>(owner)) {
        auto roots = components.lookup(instance.getComponent()).getBody().front().getOps<ElementOp>();
        if (llvm::hasSingleElement(roots))
          element = *roots.begin();
      }
      if (!element || !staticPropertyOwner(owner) ||
          element.getItemKind() == ItemKind::Action ||
          element.getItemKind() == ItemKind::ActionGroup ||
          element.getItemKind() == ItemKind::ButtonGroup ||
          element.getItemKind() == ItemKind::Timer ||
          element.getItemKind() == ItemKind::FrameAnimation ||
          element.getItemKind() == ItemKind::GameClock ||
          element.getItemKind() == ItemKind::SoundEffect ||
          element.getItemKind() == ItemKind::SecondaryWindow ||
          element.getItemKind() == ItemKind::SystemTrayIcon ||
          element.getItemKind() == ItemKind::TableColumn ||
          element.getItemKind() == ItemKind::ComboPopup ||
          isNativeDialog(element.getItemKind()))
        result = op->emitOpError("layout geometry requires a statically addressed visual target");
      else if (isa<TextQueryOp>(op) && !supportsTextQuery(element.getItemKind(), value))
        result = op->emitOpError("text query requires a compatible text item");
      else if ((value == "available-width" || value == "available-height") &&
               !isPane(element.getItemKind()) &&
               element.getItemKind() != ItemKind::ApplicationWindow)
        result = op->emitOpError("available size requires a Pane or ControlFrame or ApplicationWindow");
      else if (isSceneTextureSize(value) && element.getItemKind() != ItemKind::SceneView3D)
        result = op->emitOpError("effective texture size requires a SceneView3D");
      else if (isa<GeometryReadOp>(op) && value == "bounds" &&
               element.getItemKind() != ItemKind::Model3D)
        result = op->emitOpError("local bounds require a Model3D");
      else if ((isa<Camera2DQueryOp>(op) || value == "screen-center") &&
               element.getItemKind() != ItemKind::Camera2D)
        result = op->emitOpError("requires a statically addressed Camera2D");
      else if (isa<SpatialPoseQueryOp>(op) &&
               (value == "map-to-viewport" || value == "map-from-viewport") &&
               element.getItemKind() != ItemKind::Camera3D)
        result = op->emitOpError("viewport coordinate conversion requires a Camera3D");
      else if (isa<GeometryReadOp>(op) && characterStateType(value, op->getContext()) &&
               element.getItemKind() != ItemKind::CharacterController3D)
        result = op->emitOpError("character state requires a CharacterController3D");
      else if (isa<Trigger3DReadOp>(op) && element.getItemKind() != ItemKind::Trigger3D)
        result = op->emitOpError("trigger occupancy requires a Trigger3D owner");
      else if ((isa<SpatialPoseQueryOp>(op) || spatialPoseType(value, op->getContext())) &&
               !spatialPoseOwner(element.getItemKind()))
        result = op->emitOpError("world pose requires a spatial node");
    } else if (auto read = dyn_cast<ViewportReadOp>(op)) {
      auto target = elementOwner(read.getOwner());
      if (isScrollBarExtent(read.getValue()) &&
          (!target || target.getItemKind() != ItemKind::ScrollView))
        result = op->emitOpError("requires ScrollView for effective scrollbar dimensions");
      else
        result = verifyViewport(op, read.getOwner(), false);
    } else if (auto read = dyn_cast<FlickMotionReadOp>(op)) {
      auto target = elementOwner(read.getOwner());
      auto metric = read.getValue();
      auto type = read.getResult().getType();
      const bool valid = ((metric == "dragging" || metric == "flicking" || metric == "moving" || metric == "rebounding") && isa<BoolType>(type)) ||
                         ((metric == "horizontal-overshoot" || metric == "vertical-overshoot") && isa<LengthType>(type));
      const bool tumbler =
          target && (target.getItemKind() == ItemKind::Tumbler ||
                     target.getItemKind() == ItemKind::PathView);
      if (tumbler) {
        if (!staticPropertyOwner(target) ||
            !(metric == "dragging" || metric == "flicking" || metric == "moving") ||
            !isa<BoolType>(type))
          result = op->emitOpError(
                       "requires a motion property on a statically addressed ")
                   << target.getItemKind();
      } else if (!target || target.getItemKind() != ItemKind::Flickable ||
                 !isStaticViewport(target) || !valid) {
        result = op->emitOpError("requires a motion property on Flickable");
      }
    } else if (auto command = dyn_cast<CancelFlickOp>(op)) {
      auto target = elementOwner(command.getOwner());
      if (!target || target.getItemKind() != ItemKind::Flickable ||
          !isStaticViewport(target))
        result = op->emitOpError("requires a statically addressed Flickable");
    } else if (auto command = dyn_cast<ReturnToBoundsOp>(op)) {
      auto target = elementOwner(command.getOwner());
      if (!target || target.getItemKind() != ItemKind::Flickable ||
          !isStaticViewport(target))
        result = op->emitOpError("requires a statically addressed Flickable");
    } else if (auto read = dyn_cast<ScrollControlReadOp>(op)) {
      auto target = elementOwner(read.getOwner());
      auto metric = read.getValue();
      auto type = read.getResult().getType();
      if (!target || !isScrollControl(target.getItemKind()) ||
          !isStaticViewport(target) ||
          !((isa<FloatType>(type) &&
             (metric == "position" || metric == "size" ||
              isScrollThumbMetric(metric))) ||
            (isa<BoolType>(type) &&
             isScrollStateMetric(target.getItemKind(), metric))))
        result = op->emitOpError("requires a supported typed metric on a scroll control");
    } else if (auto read = dyn_cast<ScaleRotateReadOp>(op)) {
      auto target = elementOwner(read.getOwner());
      if (!target ||
          target.getItemKind() != ItemKind::ScaleRotateGestureHandler ||
          !isStaticViewport(target) ||
          scaleRotateType(op->getContext(), read.getValue()) !=
              read.getResult().getType())
        result = op->emitOpError("requires a typed metric on a statically addressed gesture handler");
    } else if (auto read = dyn_cast<SwipeReadOp>(op)) {
      auto target = elementOwner(read.getOwner());
      if (!target || target.getItemKind() != ItemKind::SwipeGestureHandler ||
          !isStaticViewport(target) ||
          swipeType(op->getContext(), read.getValue()) !=
              read.getResult().getType())
        result = op->emitOpError("requires a typed metric on a statically addressed swipe handler");
    } else if (auto read = dyn_cast<HoverReadOp>(op)) {
      auto target = elementOwner(read.getOwner());
      if (!target || target.getItemKind() != ItemKind::HoverHandler ||
          !isStaticViewport(target))
        result = op->emitOpError("requires a statically addressed HoverHandler");
    } else if (auto read = dyn_cast<TouchAreaReadOp>(op)) {
      auto target = elementOwner(read.getOwner());
      if (!target || target.getItemKind() != ItemKind::TouchArea ||
          !isStaticViewport(target))
        result = op->emitOpError("requires a statically addressed TouchArea");
    } else if (auto command = dyn_cast<SwipeCancelOp>(op)) {
      auto target = elementOwner(command.getOwner());
      if (!target || target.getItemKind() != ItemKind::SwipeGestureHandler ||
          !isStaticViewport(target))
        result = op->emitOpError("requires a statically addressed swipe handler");
    } else if (auto selected = dyn_cast<ListSelectionReadOp>(op)) {
      auto target = elementOwner(selected.getOwner());
      if (!target ||
          !isSelectedIndexProperty(target.getItemKind(), selected.getValue()) ||
          !isStaticViewport(target))
        result = op->emitOpError("requires selected-view-index on a statically addressed list or grid");
    } else if (auto selected = dyn_cast<ListRowSelectedOp>(op)) {
      auto target = elementOwner(selected.getOwner());
      if (!target || !isSelectionList(target.getItemKind()) ||
          !isStaticViewport(target))
        result = op->emitOpError("requires a statically addressed list or grid");
    } else if (auto selected = dyn_cast<ListSelectionKeysOp>(op)) {
      auto target = elementOwner(selected.getOwner());
      if (!isKeyedRowView(target) || !isStaticViewport(target))
        result = op->emitOpError("selected-keys requires a statically addressed view with row-key-field");
    } else if (auto count = dyn_cast<ViewCountOp>(op)) {
      auto target = elementOwner(count.getOwner());
      if (!target ||
          !isViewCountProperty(target.getItemKind(), count.getValue()))
        result = op->emitOpError("requires a row count property on a virtual view");
      else
        result = verifyViewport(op, count.getOwner(), true);
    } else if (auto lookup = dyn_cast<ViewIndexOp>(op)) {
      if (lookup.getValue() == "view-index-for-key" &&
          !isKeyedRowView(elementOwner(lookup.getOwner())))
        result = op->emitOpError("view-index-for-key requires row-key-field");
      else
        result = verifyViewport(op, lookup.getOwner(), true);
    } else if (auto selection = dyn_cast<SourceSelectionOp>(op)) {
      if (selection.getMethod() == "select-keys" || selection.getMethod() == "select-key") {
        auto target = elementOwner(selection.getOwner());
        if (!target ||
            (target.getItemKind() != ItemKind::TreeView &&
             !isKeyedRowView(target)) ||
            !isStaticViewport(target))
          result = op->emitOpError() << selection.getMethod()
              << " requires a statically addressed TreeView or a view with row-key-field";
      } else if (selection.getMethod() == "select-source-cell") {
        auto target = elementOwner(selection.getOwner());
        if (!target || !isTableView(target.getItemKind()) ||
            !isStaticViewport(target))
          result = op->emitOpError("requires a statically addressed table");
      } else {
        result = verifyViewport(op, selection.getOwner(), true);
      }
    } else if (auto command = dyn_cast<PositionChildOp>(op)) {
      auto view = elementOwner(command.getOwner());
      auto *target = owners.lookup(command.getTarget());
      if (!view || !isContentViewport(view.getItemKind()) ||
          !isStaticViewport(view) || !target || !staticPropertyOwner(target) ||
          target == view.getOperation()) {
        result = op->emitOpError("requires a static content viewport and a named descendant");
      } else {
        auto *parent = target;
        for (; parent != view.getOperation(); parent = parent->getParentOp()) {
          if (!isa_and_nonnull<ElementOp, InstanceOp>(parent))
            break;
          if (auto element = dyn_cast<ElementOp>(parent);
              element && (isWindowOverlay(element.getItemKind()) ||
                          element.getItemKind() == ItemKind::Menu ||
                          element.getItemKind() == ItemKind::Tooltip ||
                          element.getItemKind() == ItemKind::Shortcut))
            break;
        }
        if (parent != view.getOperation())
          result = op->emitOpError("requires a descendant in the viewport content");
      }
    } else if (auto command = dyn_cast<ScrollCommandOp>(op)) {
      auto method = command.getMethod();
      if (method == "increase" || method == "decrease") {
        auto target = elementOwner(command.getOwner());
        if (!target || target.getItemKind() != ItemKind::ScrollBar ||
            !isStaticViewport(target))
          result = op->emitOpError("requires a statically addressed ScrollBar");
      } else if (method == "position-view-at-key") {
        auto target = elementOwner(command.getOwner());
        if (!isKeyedRowView(target) || !isStaticViewport(target))
          result = op->emitOpError("position-view-at-key requires a statically addressed view with row-key-field");
      } else if (method == "position-view-at-row" || method == "position-view-at-column" ||
          method == "position-view-at-cell" || method == "position-view-at-source-cell") {
        auto target = elementOwner(command.getOwner());
        if (!target || !isTableView(target.getItemKind()) ||
            !isStaticViewport(target))
          result = op->emitOpError("requires a statically addressed table");
      } else {
        result = verifyViewport(op, command.getOwner(),
                                method == "position-view-at-index" || method == "position-view-at-source-index");
      }
    } else if (isa<TableSortCommandOp, TableSortReadOp, TableSelectionCommandOp, TableSelectionReadOp,
                   TableHistoryCommandOp, TableHistoryReadOp>(op)) {
      auto target = elementOwner(op->getAttrOfType<StringAttr>("owner").getValue());
      bool valid = target && isTableView(target.getItemKind());
      if (auto read = dyn_cast<TableSelectionReadOp>(op); target && read)
        valid |= isRowSelectionView(target.getItemKind()) &&
                 (read.getValue() == "selection-count" ||
                  read.getValue() == "has-selection");
      if (auto command = dyn_cast<TableSelectionCommandOp>(op); target && command) {
        auto name = command.getMethod();
        valid = (valid && name != "toggle-row") ||
                (isRowSelectionView(target.getItemKind()) &&
                 (name == "select-all" || name == "clear-selection" ||
                  name == "select-row" || name == "toggle-row"));
      }
      if (!valid || !isStaticViewport(target))
        result = op->emitOpError("requires a statically addressed table or a list, grid, or tree supporting the requested selection operation");
    } else if (isa<SplitRestoreOp, SplitStateReadOp, SplitResizingOp>(op)) {
      auto target = elementOwner(op->getAttrOfType<StringAttr>("owner").getValue());
      if (!target || target.getItemKind() != ItemKind::SplitView ||
          !isStaticViewport(target))
        result = op->emitOpError("requires a statically addressed SplitView");
      else if (auto read = dyn_cast<SplitResizingOp>(op); read && read.getValue() != "resizing")
        result = op->emitOpError("requires the resizing property");
    } else if (isa<TreeCommandOp, TreeQueryOp, TreeSelectionKeysOp>(op)) {
      auto target = elementOwner(op->getAttrOfType<StringAttr>("owner").getValue());
      if (!target || target.getItemKind() != ItemKind::TreeView ||
          !isStaticViewport(target))
        result = op->emitOpError("requires a statically addressed TreeView");
    } else if (auto edit = dyn_cast<ModelEditOp>(op)) {
      if (auto read = edit.getModel().getDefiningOp<ReadOp>())
        result = verifyReference(op, owners, components, read.getOwner().value_or("root"),
                                 read.getValue(), read.getResult().getType(), true);
    } else if (auto move = dyn_cast<MoveNavigationItemOp>(op)) {
      auto target = elementOwner(move.getOwner());
      auto read = target && isStaticViewport(target) ? writableNavigationModelRead(target) : ReadOp{};
      if (!read)
        result = op->emitOpError("move-item requires a statically addressed navigation control with a writable list model");
      else
        result = verifyReference(op, owners, components, read.getOwner().value_or("root"),
                                 read.getValue(), read.getResult().getType(), true);
    } else if (isa<MoveColumnOp, MoveRowOp, SetRowHeightOp>(op)) {
      auto target = elementOwner(op->getAttrOfType<StringAttr>("owner").getValue());
      if (!target || !isTableView(target.getItemKind()) ||
          !isStaticViewport(target))
        result = op->emitOpError("requires a statically addressed table");
    } else if (auto command = dyn_cast<TextCommandAvailableOp>(op)) {
      auto target = elementOwner(command.getOwner());
      if (!target || !staticPropertyOwner(target) ||
          !isTextCommandProperty(target.getItemKind(), command.getValue()))
        result = op->emitOpError("requires a text command property on a statically addressed editor");
    } else if (auto selection = dyn_cast<TextSelectionReadOp>(op)) {
      auto target = elementOwner(selection.getOwner());
      auto name = selection.getValue();
      auto type = selection.getResult().getType();
      if (!target || !staticPropertyOwner(target) ||
          !isTextSelectionProperty(target.getItemKind(), name) ||
          (name == "selected-text" ? !isa<StringType>(type)
                                   : !isa<IntType>(type)))
        result = op->emitOpError("requires a text selection property on a statically addressed editor with matching type");
    } else if (auto pressed = dyn_cast<ButtonPressedOp>(op)) {
      auto target = elementOwner(pressed.getOwner());
      if (!target || !isPushButton(target.getItemKind()) ||
          !staticPropertyOwner(target) || pressed.getValue() != "pressed")
        result = op->emitOpError("requires pressed on a statically addressed push button");
    } else if (auto checked = dyn_cast<ButtonCheckedOp>(op)) {
      auto target = elementOwner(checked.getOwner());
      if (!target || checked.getValue() != "checked" ||
          !(isPushButton(target.getItemKind()) ||
            (target.getItemKind() == ItemKind::RadioButton &&
             !target.getBody().front().getOps<RadioGroupRefOp>().empty())))
        result = op->emitOpError("requires checked on a button or a ButtonGroup radio option");
      else if (!controlStateAvailable(target, op))
        result = op->emitOpError("requires the repeated button's row scope");
    } else if (auto read = dyn_cast<RadioCheckedOp>(op)) {
      auto target = elementOwner(read.getOwner());
      auto choice = elementOwner(read.getValue());
      if (!target || !choice || target.getItemKind() != ItemKind::RadioButton ||
          target->getParentOp() != choice.getOperation() ||
          !(choice.getItemKind() == ItemKind::RadioGroup ||
            ((choice.getItemKind() == ItemKind::ListView ||
              choice.getItemKind() == ItemKind::GridView) &&
             isVirtualItemDelegate(target))))
        result = op->emitOpError("requires a radio option and its owning selection control");
      else if (!controlStateAvailable(target, op))
        result = op->emitOpError("requires the repeated radio option's row scope");
    } else if (auto read = dyn_cast<NavigationCountOp>(op)) {
      auto target = elementOwner(read.getOwner());
      if (!target || !isNavigationGroup(target.getItemKind()) ||
          !staticPropertyOwner(target) || read.getValue() != "count")
        result = op->emitOpError("requires count on a statically addressed navigation group");
    } else if (auto read = dyn_cast<NavigationIndexOp>(op)) {
      auto target = elementOwner(read.getOwner());
      bool activeIndex = target &&
                         target.getItemKind() == ItemKind::StackLayout &&
                         read.getValue() == "active-index";
      bool valueIndex = read.getValue() == "current-index" && hasNavigationValue(target);
      if (!target || (!activeIndex && !valueIndex) || !staticPropertyOwner(target))
        result = op->emitOpError("requires current-index on a navigation group using current-value or active-index on StackLayout");
    } else if (auto read = dyn_cast<NavigationActiveOp>(op)) {
      auto target = elementOwner(read.getOwner());
      auto choice = elementOwner(read.getValue());
      if (!target || !choice ||
          target->getParentOp() != choice.getOperation() ||
          !((target.getItemKind() == ItemKind::TabButton &&
             choice.getItemKind() == ItemKind::TabBar) ||
            (target.getItemKind() == ItemKind::Tab &&
             choice.getItemKind() == ItemKind::TabWidget) ||
            (target.getItemKind() == ItemKind::SwipePage &&
             choice.getItemKind() == ItemKind::SwipeView) ||
            (target.getItemKind() == ItemKind::StackItem &&
             choice.getItemKind() == ItemKind::StackLayout)))
        result = op->emitOpError("requires a navigation item and its owning selection control");
      else if (!controlStateAvailable(target, op))
        result = op->emitOpError("requires the repeated navigation item's row scope");
    } else if (auto read = dyn_cast<ToggleStateReadOp>(op)) {
      auto target = elementOwner(read.getOwner());
      auto name = read.getValue();
      auto type = read.getResult().getType();
      if (!target || !((name == "checked" && isa<BoolType>(type) &&
                        (target.getItemKind() == ItemKind::CheckBox ||
                         target.getItemKind() == ItemKind::Switch)) ||
                       (name == "check-state" && isa<CheckStateType>(type) &&
                        target.getItemKind() == ItemKind::CheckBox)))
        result = op->emitOpError("requires a supported checkbox or switch state property");
      else if (!controlStateAvailable(target, op))
        result = op->emitOpError("requires the repeated control's row scope");
    } else if (auto read = dyn_cast<NumericValueReadOp>(op)) {
      auto target = elementOwner(read.getOwner());
      if (!target ||
          !validNumericControlValue(target.getItemKind(), read.getValue(),
                                    read.getResult().getType()))
        result = op->emitOpError("requires a supported numeric control value of matching type");
      else if (!controlStateAvailable(target, op))
        result = op->emitOpError("requires the repeated control's row scope");
    } else if (auto read = dyn_cast<ComboPopupReadOp>(op)) {
      auto target = elementOwner(read.getOwner());
      auto name = read.getValue();
      auto type = read.getResult().getType();
      if (!target || target.getItemKind() != ItemKind::ComboBox ||
          !staticPropertyOwner(target) ||
          !((name == "popup-open" && isa<BoolType>(type)) ||
            (name == "highlighted-index" && isa<IntType>(type))))
        result = op->emitOpError("requires a ComboBox popup state property of matching type");
    } else if (auto read = dyn_cast<ComboStateReadOp>(op)) {
      auto target = elementOwner(read.getOwner());
      auto name = read.getValue();
      auto type = read.getResult().getType();
      auto valueType = target ? comboValues.find(target.getOperation()) : comboValues.end();
      if (!target || !staticPropertyOwner(target) ||
          valueType == comboValues.end() ||
          !(((name == "count" || name == "current-index") &&
             isa<IntType>(type)) ||
            ((name == "current-text" ||
              (name == "edit-text" &&
               target.getItemKind() == ItemKind::ComboBox)) &&
             isa<StringType>(type)) ||
            (name == "current-value" &&
             comboValueTypeName(type) == valueType->second)))
        result = op->emitOpError(
            target && target.getItemKind() == ItemKind::PathView
                ? "requires a record PathView state property of matching type"
            : target && target.getItemKind() == ItemKind::Tumbler
                ? "requires a record Tumbler state property of matching type"
                : "requires a ComboBox state property of matching type");
    } else if (auto read = dyn_cast<RangePositionReadOp>(op)) {
      auto target = elementOwner(read.getOwner());
      auto kind = target ? target.getItemKind() : ItemKind::Invalid;
      auto name = read.getValue();
      if (!(((kind == ItemKind::Slider || kind == ItemKind::Dial ||
              kind == ItemKind::ProgressIndicator) &&
             name == "position") ||
            ((kind == ItemKind::Slider ||
              kind == ItemKind::ProgressIndicator) &&
             name == "visual-position") ||
            (kind == ItemKind::RangeSlider &&
             (name == "lower-position" || name == "upper-position" ||
              name == "lower-visual-position" ||
              name == "upper-visual-position"))))
        result = op->emitOpError("requires a supported range position");
      else if (!staticPropertyOwner(target))
        result = op->emitOpError("range positions on repeated controls require a component delegate");
    } else if (auto query = dyn_cast<GameActionReadOp>(op)) {
      auto target = elementOwner(query.getOwner());
      if (!target || target.getItemKind() != ItemKind::FocusScope || !staticPropertyOwner(target))
        result = op->emitOpError("requires a statically addressed FocusScope for game actions");
    } else if (auto clock = dyn_cast<GameClockReadOp>(op)) {
      auto target = elementOwner(clock.getOwner());
      if (!target || target.getItemKind() != ItemKind::GameClock || !staticPropertyOwner(target))
        result = op->emitOpError("requires a statically addressed GameClock");
    } else if (auto area = dyn_cast<Area2DReadOp>(op)) {
      auto target = elementOwner(area.getOwner());
      if (!target || target.getItemKind() != ItemKind::Area2D || !staticPropertyOwner(target))
        result = op->emitOpError("requires a statically addressed Area2D for occupancy");
    } else if (auto focus = dyn_cast<FocusReadOp>(op)) {
      auto target = elementOwner(focus.getOwner());
      const bool within = focus.getValue() == "focus-within";
      if (!target || !focusTargetKind(target.getItemKind()) ||
          (within && target.getItemKind() != ItemKind::FocusScope &&
           target.getItemKind() != ItemKind::RadioGroup) ||
          (focus.getValue() == "has-focus" && target.getItemKind() == ItemKind::RadioGroup) ||
          (focus.getValue() == "visual-focus" && target.getItemKind() == ItemKind::Loader) ||
          (focus.getValue() == "input-method-composing" && !isTextEditor(target.getItemKind()))) {
        result = op->emitOpError("requires a focus state property on its owning element");
      } else {
        for (auto current = target; current; current = current->getParentOfType<ElementOp>())
          if (!current.getBody().front().getOps<RepeatOp>().empty()) {
            result = op->emitOpError("focus bindings on repeated elements require a component delegate");
            break;
          }
      }
    } else if (auto label = dyn_cast<AccessibleLabelOp>(op)) {
      auto target = elementOwner(label.getTarget());
      auto parent = cast<ElementOp>(op->getParentOp());
      auto labels = parent.getBody().front().getOps<AccessibleLabelOp>();
      if (!isTextEditor(parent.getItemKind()) || !llvm::hasSingleElement(labels) ||
          !target || !isStaticViewport(target) ||
          (target.getItemKind() != ItemKind::Text &&
           target.getItemKind() != ItemKind::Label &&
           target.getItemKind() != ItemKind::StyledText))
        result = op->emitOpError(
            "requires one statically addressed text label on a text editor");
    } else if (auto focus = dyn_cast<FocusTargetOp>(op)) {
      auto target = elementOwner(focus.getTarget());
      auto parent = cast<ElementOp>(op->getParentOp());
      if (!target || !focusTargetKind(target.getItemKind()) ||
          target == parent) {
        result = op->emitOpError("requires a focusable descendant");
      } else {
        while (target && target != parent &&
               target.getBody().front().getOps<RepeatOp>().empty())
          target = target->getParentOfType<ElementOp>();
        if (target != parent)
          result = op->emitOpError("requires a descendant in the same repetition");
      }
    } else if (auto command = dyn_cast<TextCommandOp>(op)) {
      auto target = elementOwner(command.getOwner());
      auto method = command.getMethod();
      bool tableEdit = method == "edit-cell" || method == "cancel-edit";
      bool richEdit = llvm::StringSwitch<bool>(method)
          .Cases({"toggle-bold", "toggle-italic", "toggle-underline",
                  "toggle-strikethrough", "toggle-monospace", "set-text-color",
                  "reset-text-color", "set-text-background",
                  "reset-text-background", "clear-formatting",
                  "set-font-size", "reset-font-size", "set-font-family",
                  "reset-font-family", "toggle-superscript", "toggle-subscript",
                  "set-paragraph-alignment", "reset-paragraph-alignment",
                  "set-paragraph-direction", "reset-paragraph-direction",
                  "set-paragraph-margin-left",
                  "set-paragraph-margin-right",
                  "set-first-line-indent",
                  "set-paragraph-line-height",
                  "set-paragraph-line-height-factor",
                  "reset-paragraph-line-height",
                  "set-quote-depth",
                  "set-paragraph-background",
                  "reset-paragraph-background",
                  "insert-horizontal-rule",
                  "merge-cell-right",
                  "merge-cell-down",
                  "split-cell",
                  "set-table-width",
                  "set-table-width-percent",
                  "reset-table-width",
                  "set-column-width",
                  "set-column-width-percent",
                  "reset-column-width",
                  "set-cell-padding",
                  "reset-cell-padding",
                  "set-cell-spacing",
                  "set-table-border-width",
                  "set-table-border-color",
                  "reset-table-border-color",
                  "set-font-weight",
                  "reset-font-weight",
                  "set-letter-spacing",
                  "reset-letter-spacing",
                  "set-word-spacing",
                  "reset-word-spacing",
                  "set-font-features",
                  "reset-font-features",
                  "set-font-variations",
                  "reset-font-variations",
                  "set-paragraph-space-before", "set-paragraph-space-after",
                  "set-heading-level",
                  "set-bulleted-list", "set-numbered-list", "set-task-list",
                  "toggle-task", "indent-list", "outdent-list", "clear-list",
                  "insert-table-row", "remove-table-row", "insert-table-column",
                  "remove-table-column", "toggle-table-header", "remove-table",
                  "select-previous-cell", "select-next-cell",
                  "set-link", "remove-link", "duplicate-selection",
                  "insert-formatted-text"}, true)
          .Default(false);
      if (richEdit && !hasWritableStyledContent(target)) {
        result = op->emitOpError(
            "formatting requires a two-way styled-content binding");
      } else if (tableEdit) {
        if (!target || !isTableView(target.getItemKind()) ||
            !isStaticViewport(target))
          result = op->emitOpError("requires a statically addressed table view");
      } else if (!target || !isStaticViewport(target) ||
                 !(isTextEditor(target.getItemKind()) ||
                   (target.getItemKind() == ItemKind::StyledText &&
                    llvm::StringSwitch<bool>(method)
                        .Cases({"select-all", "select-word", "clear-selection",
                                "set-selection-offsets", "copy"},
                               true)
                        .Default(false)))) {
        result = op->emitOpError("requires a statically addressed editor supporting the requested command");
      }
    } else if (auto click = dyn_cast<ButtonClickOp>(op)) {
      auto target = elementOwner(click.getOwner());
      if (!target || !isPushButton(target.getItemKind()) ||
          !staticPropertyOwner(target))
        result = op->emitOpError("requires a statically addressed push button");
    } else if (auto toggle = dyn_cast<ButtonToggleOp>(op)) {
      auto target = elementOwner(toggle.getOwner());
      if (!target || !isPushButton(target.getItemKind()) ||
          target.getToggleStorage().value_or("") != "true")
        result = op->emitOpError("requires a push button with toggle storage");
      else if (!controlStateAvailable(target, op))
        result = op->emitOpError("requires the repeated button's row scope");
    } else if (auto focus = dyn_cast<FocusCommandOp>(op)) {
      auto target = elementOwner(focus.getTarget());
      auto action = focus.getAction();
      if (!target || !focusTargetKind(target.getItemKind())) {
        result = op->emitOpError("requires a focusable target");
      } else if ((action == "open-popup" || action == "close-popup") &&
                 target.getItemKind() != ItemKind::ComboBox) {
        result = op->emitOpError("popup commands require a ComboBox target");
      } else {
        for (auto current = target; current; current = current->getParentOfType<ElementOp>())
          if (!current.getBody().front().getOps<RepeatOp>().empty()) {
            result = op->emitOpError("requires a statically addressed focus target");
            break;
          }
      }
    } else if (auto scroll = dyn_cast<ScrollTargetOp>(op)) {
      auto target = elementOwner(scroll.getTarget());
      auto control = cast<ElementOp>(op->getParentOp());
      if (!target || !isViewport(target.getItemKind()) ||
          !isStaticViewport(target) || !isStaticViewport(control))
        result = op->emitOpError("requires a static viewport and scroll control in the same component");
    } else if (auto group = dyn_cast<RadioGroupRefOp>(op)) {
      auto target = dyn_cast_or_null<ElementOp>(owners.lookup(group.getGroup()));
      if (!target || target.getItemKind() != ItemKind::ButtonGroup ||
          !staticPropertyOwner(op->getParentOp()))
        result = op->emitOpError("requires a static option and a ButtonGroup in the same component");
      else if (nonExclusiveButtonGroup(target))
        result = op->emitOpError("option requires an exclusive ButtonGroup");
    } else if (auto group = dyn_cast<CheckGroupRefOp>(op)) {
      auto member = cast<ElementOp>(op->getParentOp());
      auto target = dyn_cast_or_null<ElementOp>(owners.lookup(group.getGroup()));
      if (!nonExclusiveButtonGroup(target) || !staticPropertyOwner(member)) {
        result = op->emitOpError("requires a static toggle and a non-exclusive ButtonGroup");
      } else {
        bool triState = false;
        for (Operation &child : member.getBody().front()) {
          if (auto binding = dyn_cast<BindOp>(child)) {
            if (binding.getName() == "check-state") {
              op->emitOpError("ButtonGroup members require writable check-state");
              return WalkResult::interrupt();
            }
            triState |= binding.getName() == "tristate";
          } else if (auto link = dyn_cast<ControlLinkOp>(child); link && link.getName() == "check-state") {
            triState = true;
            if (auto read = link.getInput().getDefiningOp<CheckGroupReadOp>())
              checkGroupLinks[group.getGroup()].push_back(read.getOwner());
          }
        }
        if (group.getProperty() != (triState ? "check-state" : "checked"))
          result = op->emitOpError("incorrect check group member property");
      }
    } else if (auto read = dyn_cast<CheckGroupReadOp>(op)) {
      if (read.getValue() != "check-state" || !nonExclusiveButtonGroup(dyn_cast_or_null<ElementOp>(owners.lookup(read.getOwner()))))
        result = op->emitOpError("check-state requires a non-exclusive ButtonGroup in the same component");
    } else if (auto command = dyn_cast<CheckGroupCommandOp>(op)) {
      if (!nonExclusiveButtonGroup(dyn_cast_or_null<ElementOp>(owners.lookup(command.getOwner()))))
        result = op->emitOpError("set-check-state requires a non-exclusive ButtonGroup in the same component");
    } else if (auto member = dyn_cast<ActionGroupRefOp>(op)) {
      auto group = elementOwner(member.getGroup());
      auto action = cast<ElementOp>(op->getParentOp());
      if (!group || group.getItemKind() != ItemKind::ActionGroup ||
          action.getItemKind() != ItemKind::Action || member.getValue().empty())
        result = op->emitOpError("requires an Action, a local ActionGroup and a nonempty value");
      else if (!actionGroupValues[member.getGroup()].insert(member.getValue()).second)
        result = op->emitOpError("duplicate ActionGroup value ") << member.getValue();
      else if (!nonExclusiveGroup(group))
        for (auto &child : action.getBody().front())
          if (isa<BindOp, ControlLinkOp>(child) &&
              child.getAttrOfType<StringAttr>("name").getValue() == "checked")
            result = child.emitOpError("exclusive Action checked state belongs to its ActionGroup");
    } else if (auto read = dyn_cast<MeshLoaderReadOp>(op)) {
      auto loader = elementOwner(read.getOwner());
      auto name = read.getValue();
      auto type = read.getResult().getType();
      if (!loader || loader.getItemKind() != ItemKind::MeshLoader3D ||
          !((name == "asset" && isa<MeshAsset3DType>(type)) ||
            (name == "scene-model" && isa<SceneModel3DType>(type)) ||
            ((name == "bounds" || name == "world-bounds") && isa<Bounds3DType>(type)) ||
            ((name == "status" || name == "error") && isa<StringType>(type)) ||
            (name == "request-revision" && isa<IntType>(type))))
        result = op->emitOpError("requires a typed MeshLoader3D output property");
      else if (op->getNumOperands() != 0 &&
               ((name != "scene-model" && name != "world-bounds") || !validSceneMountPlacement(op)))
        result = op->emitOpError("MeshLoader3D scene placement requires position, orientation, scale, pivot, opacity and visibility");
    } else if (auto read = dyn_cast<NativeDialogReadOp>(op)) {
      auto dialog = elementOwner(read.getOwner());
      auto name = read.getValue();
      auto type = read.getResult().getType();
      if (!dialog || !isNativeDialog(dialog.getItemKind()) ||
          !((name == "pending" && isa<BoolType>(type)) ||
            (dialog.getItemKind() == ItemKind::FileDialog &&
             ((name == "selected-file" && isa<StringType>(type)) ||
              (name == "selected-files" && isa<StringListType>(type))))))
        result = op->emitOpError("requires a typed native dialog result property");
    } else if (auto read = dyn_cast<ActionGroupReadOp>(op)) {
      auto group = elementOwner(read.getOwner());
      if (!group || group.getItemKind() != ItemKind::ActionGroup ||
          nonExclusiveGroup(group) || read.getValue() != "current-value")
        result = op->emitOpError("current-value requires an exclusive ActionGroup in the same component");
    } else if (auto action = dyn_cast<ActionRefOp>(op)) {
      auto target =
          dyn_cast_or_null<ElementOp>(owners.lookup(action.getOwner()));
      if (!target || target.getItemKind() != ItemKind::Action)
        result =
            op->emitOpError("requires an Action owner in the same component");
    } else if (auto callback = dyn_cast<CallbackOp>(op)) {
      if (auto instance = dyn_cast<InstanceOp>(op->getParentOp())) {
        result = verifyCallbackSignature(callback,
            lookupCallback(owners, components, instance.getKey(), callback.getName()));
      } else if (auto owner = callback.getAliasOwner()) {
        auto *target = owners.lookup(*owner);
        if (auto global = dyn_cast_or_null<ComponentOp>(target);
            global && global != component && global.getGlobal())
          result = op->emitOpError("global callbacks can be called but cannot be aliased");
        else if (!staticPropertyOwner(op->getParentOp()) || !staticPropertyOwner(target))
          result = op->emitOpError("callback aliases require statically addressed endpoints");
        else
          result = verifyCallbackSignature(callback,
              lookupCallback(owners, components, *owner, callback.getAliasName().value_or("")));
      }
    } else if (auto assign = dyn_cast<AssignOp>(op))
      result = verifyReference(
          op, owners, components, assign.getOwner().value_or("root"),
          assign.getName(), assign.getInput().getType(), true);
    else if (auto call = dyn_cast<CallOp>(op)) {
      if (op->getParentOfType<ClipboardPasteOp>() && !staticPropertyOwner(owners.lookup(call.getOwner())))
        result = op->emitOpError("clipboard-paste cannot call a row component instance");
      else
        result = verifyCall(op, owners, components, call.getOwner(),
                          call.getValue(), call.getResult().getType());
    } else if (auto emit = dyn_cast<EmitOp>(op))
      result = verifyCall(op, owners, components, emit.getOwner(), emit.getName(), {});
    else if (auto invoke = dyn_cast<InvokeOp>(op))
      result = verifyCall(op, owners, components, invoke.getOwner(),
                          invoke.getName(), {});
    else if (auto navigation = dyn_cast<NavigateOp>(op)) {
      auto view = stackOwner(navigation.getOwner());
      if (!view)
        result = op->emitOpError("requires a StackView owner");
      else if (!navigation.getArgs().empty()) {
        auto argument = navigation.getArgs().front();
        if (auto array = argument.getDefiningOp<ArrayOp>()) {
          if (array.getItems().empty()) {
            op->emitOpError("StackView path requires at least one route");
            return WalkResult::interrupt();
          }
          // Verify every route, but compare only statically known entry pairs.
          // Dynamic arguments are validated by the runtime on commit.
          auto args = navigation.getArgs();
          auto values =
              args.size() == 2 ? args[1].getDefiningOp<ArrayOp>() : ArrayOp{};
          llvm::StringMap<llvm::StringSet<>> entries;
          for (auto [index, item] : llvm::enumerate(array.getItems())) {
            llvm::StringSet<> *seen = nullptr;
            if (args.size() == 1)
              seen = &entries[""];
            else if (values && index < values.getItems().size()) {
              if (auto value =
                      values.getItems()[index].getDefiningOp<LiteralOp>()) {
                auto parsed = llvm::json::parse(value.getValue());
                if (!parsed) {
                  llvm::consumeError(parsed.takeError());
                  op->emitOpError("invalid StackPage argument literal");
                  return WalkResult::interrupt();
                }
                if (auto argument = parsed->getAsString())
                  seen = &entries[*argument];
              }
            }
            if (failed(verifyStackRoute(op, view, item, seen)))
              return WalkResult::interrupt();
          }
        } else if (isa<StringType>(argument.getType())) {
          result = verifyStackRoute(op, view, argument);
        }
      }
    } else if (auto command = dyn_cast<MediaCommandOp>(op)) {
      auto target = elementOwner(command.getOwner());
      auto method = command.getMethod();
      if (!target || (target.getItemKind() != ItemKind::MediaPlayer &&
                      !(target.getItemKind() == ItemKind::SoundEffect &&
                        (method == "play" || method == "stop"))))
        result = op->emitOpError("requires a media owner supporting this command");
    } else if (auto command = dyn_cast<TimerCommandOp>(op)) {
      auto timer = dyn_cast_or_null<ElementOp>(owners.lookup(command.getOwner()));
      if (!timer || (timer.getItemKind() != ItemKind::Timer &&
                     timer.getItemKind() != ItemKind::FrameAnimation &&
                     timer.getItemKind() != ItemKind::GameClock))
        result = op->emitOpError("requires a Timer, FrameAnimation, or GameClock owner in the same component");
    } else if (auto command = dyn_cast<PopupCommandOp>(op)) {
      auto popup = dyn_cast_or_null<ElementOp>(owners.lookup(command.getOwner()));
      if (!popup || popup.getItemKind() != ItemKind::PopupWindow)
        result = op->emitOpError("requires a PopupWindow owner in the same component");
    } else if (auto open = dyn_cast<FileDialogOpenOp>(op)) {
      auto dialog = dyn_cast_or_null<ElementOp>(owners.lookup(open.getOwner()));
      if (!dialog || dialog.getItemKind() != ItemKind::FileDialog)
        result = op->emitOpError("requires a FileDialog owner in the same component");
    } else if (auto open = dyn_cast<NativeDialogOpenOp>(op)) {
      auto dialog = dyn_cast_or_null<ElementOp>(owners.lookup(open.getOwner()));
      if (!dialog || !isNativeDialog(dialog.getItemKind()))
        result = op->emitOpError("requires a native dialog owner in the same component");
    } else if (auto command = dyn_cast<SecondaryWindowCommandOp>(op)) {
      auto window = dyn_cast_or_null<ElementOp>(owners.lookup(command.getOwner()));
      if (!window || window.getItemKind() != ItemKind::SecondaryWindow)
        result = op->emitOpError("requires a SecondaryWindow owner in the same component");
    } else if (auto link = dyn_cast<ControlLinkOp>(op)) {
      if (link.getInput().getDefiningOp<CheckGroupReadOp>())
        return WalkResult::advance();
      auto read = link.getInput().getDefiningOp<ReadOp>();
      if (!read)
        return WalkResult::interrupt();
      result = verifyReference(
          op, owners, components, read.getOwner().value_or("root"),
          read.getValue(), read.getResult().getType(), true);
    } else if (auto state = dyn_cast<InstanceStateOp>(op)) {
      auto instance = cast<InstanceOp>(op->getParentOp());
      result = verifyReference(op, owners, components, instance.getKey(),
                               state.getName(), state.getInput().getType(), true);
    } else if (auto link = dyn_cast<InstanceLinkOp>(op)) {
      auto instance = cast<InstanceOp>(op->getParentOp());
      result = verifyReference(op, owners, components, instance.getKey(),
                               link.getName(), link.getInput().getType(), true, true);
      if (succeeded(result)) {
        auto read = link.getInput().getDefiningOp<ReadOp>();
        if (!read)
          read = instanceRowModel(link);
        if (!read)
          return WalkResult::interrupt();
        result = verifyReference(op, owners, components, read.getOwner().value_or("root"),
                                 read.getValue(), read.getResult().getType(), true);
      }
    } else if (auto link = dyn_cast<RowLinkOp>(op)) {
      auto read = editableRowModel(link);
      if (!read)
        return WalkResult::interrupt();
      result = verifyReference(
          op, owners, components, read.getOwner().value_or("root"),
          read.getValue(), read.getResult().getType(), true);
    } else if (auto bind = dyn_cast<BindOp>(op)) {
      auto table = dyn_cast<ElementOp>(op->getParentOp());
      if (table && table.getItemKind() == ItemKind::StandardTableView &&
          bind.getName() == "model" &&
          llvm::any_of(table.getBody().front().getOps<ElementOp>(),
                       [](ElementOp column) {
                         return column.getItemKind() == ItemKind::TableColumn &&
                                llvm::any_of(
                                    column.getBody().front().getOps<BindOp>(),
                                    [](BindOp binding) {
                                      return binding.getName() == "editable";
                                    });
                       })) {
        auto read = bind.getInput().getDefiningOp<ReadOp>();
        if (!read)
          result = op->emitOpError("editable columns require a writable model property");
        else
          result = verifyReference(op, owners, components, read.getOwner().value_or("root"),
                                   read.getValue(), read.getResult().getType(), true);
      } else if (auto instance = dyn_cast<InstanceOp>(op->getParentOp());
                 instance &&
                 !(bind.getName() == "clipboard-text" &&
                   cast<ElementOp>(instance->getParentOp()).getItemKind() ==
                       ItemKind::TableRow))
        result =
            verifyReference(op, owners, components, instance.getKey(),
                            bind.getName(), bind.getInput().getType(), true);
    }
    return failed(result) ? WalkResult::interrupt() : WalkResult::advance();
  });
  if (references.wasInterrupted())
    return failure();
  if (failed(verifyCheckGroupCycles(component, checkGroupLinks)))
    return failure();
  if (failed(verifyCallbackAliasCycles(component, owners, components)))
    return failure();
  return verifyPropertyLinkCycles(owners);
}

static bool containsElement(ComponentOp component, const Components &components,
                            llvm::DenseSet<Operation *> &visited,
                            bool (*matchesKind)(ItemKind)) {
  if (!visited.insert(component.getOperation()).second)
    return false;
  return component
      .walk([&](Operation *op) {
        if (auto element = dyn_cast<ElementOp>(op);
            element && matchesKind(element.getItemKind()))
          return WalkResult::interrupt();
        if (auto instance = dyn_cast<InstanceOp>(op))
          if (auto target = components.lookup(instance.getComponent());
              target &&
              containsElement(target, components, visited, matchesKind))
            return WalkResult::interrupt();
        return WalkResult::advance();
      })
      .wasInterrupted();
}

LogicalResult verification::verifyInstanceTree(ComponentOp component,
                                        const Components &components,
                                        llvm::DenseSet<Operation *> &active,
                                        llvm::DenseSet<Operation *> &done) {
  if (done.contains(component.getOperation()))
    return success();
  if (!active.insert(component.getOperation()).second)
    return component.emitOpError("cyclic component instantiation");
  auto result = component.walk([&](InstanceOp instance) -> WalkResult {
    auto child = components.lookup(instance.getComponent());
    auto roots = child.getBody().front().getOps<ElementOp>();
    if (llvm::hasSingleElement(roots) &&
        (*roots.begin()).getItemKind() == ItemKind::SystemTrayIcon) {
      instance.emitOpError("SystemTrayIcon requires a top-level component");
      return WalkResult::interrupt();
    }
    if (cast<ElementOp>(instance->getParentOp()).getItemKind() ==
        ItemKind::SecondaryWindow) {
      if (!llvm::hasSingleElement(roots) ||
          !isWindow((*roots.begin()).getItemKind())) {
        instance.emitOpError("SecondaryWindow requires a component rooted in Window");
        return WalkResult::interrupt();
      }
    }
    for (auto ancestor = instance->getParentOfType<ElementOp>(); ancestor;
         ancestor = ancestor->getParentOfType<ElementOp>()) {
      if (ancestor.getItemKind() != ItemKind::Tooltip)
        continue;
      llvm::DenseSet<Operation *> visited;
      if (containsElement(child, components, visited, forbiddenInTooltip)) {
        instance.emitOpError(
            "Tooltip content cannot be a popup or virtual view");
        return WalkResult::interrupt();
      }
      break;
    }
    if (instanceRepeat(instance)) {
      llvm::DenseSet<Operation *> visited;
      if (containsElement(child, components, visited, [](ItemKind kind) {
            return isWindow(kind) || kind == ItemKind::SecondaryWindow;
          })) {
        instance.emitOpError("row component delegates cannot contain a window");
        return WalkResult::interrupt();
      }
    }
    return failed(verifyInstanceTree(child, components, active, done))
               ? WalkResult::interrupt()
               : WalkResult::advance();
  });
  active.erase(component.getOperation());
  done.insert(component.getOperation());
  return failure(result.wasInterrupted());
}
} // namespace xrack::dialect
