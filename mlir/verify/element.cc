#include "llvm/ADT/DenseSet.h"
#include "llvm/ADT/STLExtras.h"
#include "llvm/ADT/StringSet.h"
#include "llvm/ADT/StringSwitch.h"
#include "llvm/ADT/Twine.h"
#include "llvm/Support/JSON.h"
#include "mlir/IR/Builders.h"
#include "mlir/IR/OpImplementation.h"
#include "mlir/verify/controls.h"
#include "mlir/verify/element.h"
#include "mlir/xrack_dialect.h"
#include <initializer_list>
#include <optional>
#include <utility>

namespace xrack::dialect {
using namespace ::mlir;
using namespace verification;

bool verification::isNavigationGroup(ItemKind kind) {
  return kind == ItemKind::TabBar || kind == ItemKind::TabWidget ||
         kind == ItemKind::SwipeView || kind == ItemKind::StackLayout;
}

bool verification::hasNavigationValue(ElementOp element) {
  return element && isNavigationGroup(element.getItemKind()) &&
         !element.getBody().empty() &&
         llvm::any_of(element.getBody().front(), [](Operation &child) {
           auto name = child.getAttrOfType<StringAttr>("name");
           return isa<BindOp, ControlLinkOp>(child) && name && name.getValue() == "current-value";
         });
}

ElementOp verification::enclosingVisualTemplate(Operation *op) {
  for (auto element = op->getParentOfType<ElementOp>(); element;
       element = element->getParentOfType<ElementOp>())
    if (element.getItemKind() == ItemKind::DayCell ||
        element.getItemKind() == ItemKind::SplitHandle ||
        element.getItemKind() == ItemKind::TreeDisclosure ||
        element.getItemKind() == ItemKind::SectionHeader ||
        element.getItemKind() == ItemKind::ComboOption ||
        element.getItemKind() == ItemKind::TumblerOption ||
        element.getItemKind() == ItemKind::PathViewOption)
      return element;
  return {};
}

bool verification::isVirtualItemDelegate(ElementOp element) {
  auto view = dyn_cast<ElementOp>(element->getParentOp());
  return element.getDelegate() && view &&
         (view.getItemKind() == ItemKind::ListView ||
          view.getItemKind() == ItemKind::GridView) &&
         !element.getBody().front().getOps<RepeatOp>().empty();
}

bool verification::isVirtualSwitchPart(ItemKind owner, ElementOp part) {
  if (owner != ItemKind::Switch ||
      (part.getItemKind() != ItemKind::ToggleIndicator &&
       part.getItemKind() != ItemKind::SwitchThumb))
    return false;
  auto &body = part.getBody().front();
  return part.getId().empty() && body.getOps<ElementOp>().empty() &&
         body.getOps<InstanceOp>().empty() && body.getOps<PropertyOp>().empty() &&
         body.getOps<CallbackOp>().empty() && body.getOps<HandlerOp>().empty() &&
         body.getOps<ControlLinkOp>().empty() && body.getOps<RowLinkOp>().empty();
}

static bool isTypedRowEditor(ItemKind kind) {
  return kind == ItemKind::SpinBox || kind == ItemKind::DoubleSpinBox ||
         kind == ItemKind::Slider || kind == ItemKind::Dial ||
         kind == ItemKind::CheckBox || kind == ItemKind::Switch;
}

ElementOp verification::enclosingTreeRow(ElementOp element) {
  for (auto parent = dyn_cast<ElementOp>(element->getParentOp()); parent;
       parent = dyn_cast<ElementOp>(parent->getParentOp()))
    if (parent.getItemKind() == ItemKind::TreeRow)
      return parent;
  return {};
}

bool verification::hasStaticEditorPath(ElementOp element, ElementOp row) {
  for (; element != row; element = cast<ElementOp>(element->getParentOp())) {
    if (element.getItemKind() == ItemKind::Tooltip ||
        element.getBody().empty() ||
        !element.getBody().front().getOps<RepeatOp>().empty())
      return false;
  }
  return true;
}

Value verification::recordFieldBase(Value value) {
  while (auto field = value.getDefiningOp<GetFieldOp>())
    value = field.getInput();
  return value;
}

static bool validTreeRoles(ElementOp row) {
  auto &body = row.getBody().front();
  auto repeats = body.getOps<RepeatOp>();
  if (!llvm::hasSingleElement(repeats) || !body.getOps<ShowIfOp>().empty())
    return false;
  auto repeat = *repeats.begin();
  auto model = dyn_cast<RecordListType>(repeat.getInput().getType());
  if (!model)
    return false;
  for (auto name : {"key", "parent-key"}) {
    unsigned count = 0;
    for (auto binding : body.getOps<BindOp>()) {
      if (binding.getName() != name)
        continue;
      ++count;
      auto input = binding.getInput();
      auto base = recordFieldBase(input);
      if (base == input || !isa<IntType>(input.getType()))
        return false;
      auto param = base.getDefiningOp<ParamOp>();
      auto record = dyn_cast<RecordType>(base.getType());
      if (!param || !record || record.getName() != model.getName() ||
          param.getValue() != repeat.getItem())
        return false;
    }
    if (count != 1)
      return false;
  }
  return true;
}

bool verification::forbiddenInTooltip(ItemKind kind) {
  return isVirtualView(kind) || kind == ItemKind::Tooltip ||
         isWindowOverlay(kind) || kind == ItemKind::Menu ||
         kind == ItemKind::MenuBar;
}

LogicalResult ComponentOp::verify() {
  if (getExported() != "true" && getExported() != "false")
    return emitOpError("exported must be true or false");
  if (getGlobal() && *getGlobal() != "true")
    return emitOpError("global must be true when present");
  unsigned roots = 0;
  for (Operation &child : getBody().front()) {
    if (auto root = dyn_cast<ElementOp>(child)) {
      if (getGlobal() && (root.getItemKind() != ItemKind::Rectangle ||
                          !llvm::hasSingleElement(root.getBody()) ||
                          !llvm::hasSingleElement(root.getBody().front()) ||
                          !isa<EndOp>(root.getBody().front().front())))
        return child.emitOpError("global requires an empty Rectangle root");
      ++roots;
    } else if (!isa<PropertyOp, CallbackOp, EndOp>(child) && !isExpression(child))
      return child.emitOpError("is not valid in a component body");
  }
  if (roots != 1)
    return emitOpError("requires exactly one root xr.element");
  return success();
}

bool verification::validCompositionBinding(ItemKind kind, llvm::StringRef name,
                                    Type type) {
  if (name != "z" && name != "opacity" && name != "cache-rendering-hint")
    return true;
  return (name == "cache-rendering-hint" ? isa<BoolType>(type)
                                         : isa<FloatType>(type)) &&
         !llvm::is_contained(
             std::initializer_list<ItemKind>{
                 ItemKind::Action, ItemKind::ActionGroup, ItemKind::ButtonGroup,
                 ItemKind::Timer, ItemKind::FrameAnimation, ItemKind::GameClock,
                 ItemKind::SoundEffect, ItemKind::FileDialog,
                 ItemKind::MessageDialog, ItemKind::SecondaryWindow,
                 ItemKind::SystemTrayIcon, ItemKind::Shortcut,
                 ItemKind::MenuItem, ItemKind::MenuSeparator,
                 ItemKind::TableColumn},
             kind);
}

bool verification::validTransformBinding(ItemKind kind, llvm::StringRef name,
                                  Type type) {
  if (name != "transform" && !name.starts_with("transform-"))
    return true;
  if (llvm::is_contained(std::initializer_list<ItemKind>{ItemKind::Action,
                                               ItemKind::Timer,
                                               ItemKind::FrameAnimation,
                                               ItemKind::GameClock,
                                               ItemKind::FileDialog,
                                               ItemKind::MessageDialog,
                                               ItemKind::Shortcut,
                                               ItemKind::Window,
                                               ItemKind::ApplicationWindow,
                                               ItemKind::Dialog,
                                               ItemKind::Drawer,
                                               ItemKind::PopupWindow,
                                               ItemKind::SecondaryWindow,
                                               ItemKind::TimePickerPopup,
                                               ItemKind::DatePickerPopup,
                                               ItemKind::ColorPickerPopup,
                                               ItemKind::FontPickerPopup,
                                               ItemKind::Menu,
                                               ItemKind::MenuItem,
                                               ItemKind::MenuSeparator,
                                               ItemKind::Tooltip,
                                               ItemKind::Tab,
                                               ItemKind::TabButton,
                                               ItemKind::TableColumn},
                         kind))
    return false;
  if (name == "transform")
    return isa<Transform2DType>(type);
  if (name == "transform-origin-x" || name == "transform-origin-y")
    return isa<LengthType, PercentType>(type);
  return (name == "transform-rotation" || name == "transform-scale" ||
          name == "transform-scale-x" || name == "transform-scale-y") &&
      isa<FloatType>(type);
}

bool verification::anchorTargetProperty(llvm::StringRef name) {
  return llvm::StringSwitch<bool>(name)
      .Cases({"anchor-fill", "anchor-center-in", "anchor-left", "anchor-right", "anchor-top",
              "anchor-bottom", "anchor-horizontal-center", "anchor-vertical-center", "anchor-baseline"}, true)
      .Default(false);
}

bool verification::anchorMarginProperty(llvm::StringRef name) {
  return llvm::StringSwitch<bool>(name)
      .Cases({"anchor-margin", "anchor-left-margin", "anchor-right-margin",
              "anchor-top-margin", "anchor-bottom-margin"}, true)
      .Default(false);
}

bool verification::validAnchorBinding(llvm::StringRef name, Type type) {
  if (anchorTargetProperty(name))
    return isa<StringType>(type);
  return !anchorMarginProperty(name) || isa<LengthType>(type);
}

bool verification::validBoxShadowBinding(ItemKind kind, llvm::StringRef name,
                                  Type type) {
  if (name == "drop-shadow-color" || name == "inner-shadow-color")
    return kind == ItemKind::Rectangle && isa<ColorType>(type);
  if (llvm::StringSwitch<bool>(name)
          .Cases({"drop-shadow-blur", "drop-shadow-offset-x", "drop-shadow-offset-y",
                  "drop-shadow-spread", "inner-shadow-blur", "inner-shadow-offset-x",
                  "inner-shadow-offset-y", "inner-shadow-spread"}, true)
          .Default(false))
    return kind == ItemKind::Rectangle && isa<LengthType>(type);
  return true;
}

bool verification::validImageBinding(ItemKind kind, llvm::StringRef name, Type type) {
  const bool sprite = kind == ItemKind::Sprite2D;
  const bool map = kind == ItemKind::TileMap2D;
  const bool image = kind == ItemKind::Image || kind == ItemKind::AnimatedImage || sprite || map;
  if (map && (name == "tile-width" || name == "tile-height"))
    return isa<LengthType>(type);
  if (map && name == "map-columns")
    return isa<IntType>(type);
  if (map && name == "tiles")
    return isa<IntListType>(type);
  if (sprite && (name == "flip-x" || name == "flip-y"))
    return isa<BoolType>(type);
  if ((sprite || map) && (name == "frame-index" || name == "frame-columns" ||
                 name == "frame-rows" || name == "frame-spacing-x" ||
                 name == "frame-spacing-y"))
    return isa<IntType>(type);
  if (sprite && name == "texture-input")
    return false;
  if (name == "horizontal-tile-mode" || name == "vertical-tile-mode")
    return image && !sprite && isa<ImageTileModeType>(type);
  if (name == "image-rendering")
    return image && isa<ImageRenderingType>(type);
  if (name == "colorize")
    return image && isa<BrushType>(type);
  if (name == "source-clip-x" || name == "source-clip-y" ||
      name == "source-clip-width" || name == "source-clip-height")
    return image && isa<IntType>(type);
  if (!image)
    return true;
  return (name != "source" || isa<ImageType>(type)) &&
      (name != "image-fit" || isa<ImageFitType>(type)) &&
      (name != "horizontal-alignment" || isa<ImageHorizontalAlignmentType>(type)) &&
      (name != "vertical-alignment" || isa<ImageVerticalAlignmentType>(type));
}

bool verification::nonExclusiveGroup(ElementOp element) {
  if (!element)
    return false;
  for (auto bind : element.getBody().front().getOps<BindOp>())
    if (bind.getName() == "exclusive")
      if (auto literal = bind.getInput().getDefiningOp<LiteralOp>())
        return isa<BoolType>(literal.getResult().getType()) && literal.getValue() == "false";
  return false;
}

bool verification::nonExclusiveButtonGroup(ElementOp element) {
  return element && element.getItemKind() == ItemKind::ButtonGroup &&
         nonExclusiveGroup(element);
}

ItemKind ElementOp::getItemKind() {
  auto attr = getKindAttr();
  if (auto typed = dyn_cast_or_null<ItemKindAttr>(attr))
    return typed.getValue();
  if (auto legacy = dyn_cast_or_null<StringAttr>(attr))
    return symbolizeItemKind(legacy.getValue()).value_or(ItemKind::Invalid);
  return ItemKind::Invalid;
}

LogicalResult ElementOp::verify() {
  const bool root = isa<ComponentOp>((*this)->getParentOp());
  if (!root && !isa<ElementOp>((*this)->getParentOp()))
    return emitOpError("requires an xr.component or xr.element parent");
  const auto kind = getItemKind();
  if (kind == ItemKind::Invalid) {
    if (auto legacy = dyn_cast_or_null<StringAttr>(getKindAttr())) {
      auto diagnostic = emitOpError("unknown element kind `");
      diagnostic << legacy.getValue() << "`";
      if (auto location = dyn_cast<FileLineColLoc>(getLoc()))
        diagnostic << " at " << location.getFilename().getValue() << ":"
                   << location.getLine() << ":" << location.getColumn();
      return failure();
    }
    return emitOpError("requires a recognized built-in item kind");
  }
  if (auto storage = getToggleStorage();
      storage && (!isPushButton(kind) || *storage != "true"))
    return emitOpError("toggle storage must be true on a push button");
  auto parent = dyn_cast<ElementOp>((*this)->getParentOp());
  auto parentKind = parent ? parent.getItemKind() : ItemKind::Invalid;
  if ((kind == ItemKind::RigidBody3D || kind == ItemKind::PhysicsJoint3D ||
       kind == ItemKind::CharacterController3D ||
       kind == ItemKind::Trigger3D) &&
      parentKind != ItemKind::SceneView3D)
    return emitOpError(
        "declarative bodies and joints require a SceneView3D parent");
  if (kind == ItemKind::CollisionShape3D && parentKind != ItemKind::Node3D &&
      parentKind != ItemKind::Model3D && parentKind != ItemKind::RigidBody3D &&
      parentKind != ItemKind::Trigger3D)
    return emitOpError("CollisionShape3D requires a Node3D, Model3D, "
                       "RigidBody3D or Trigger3D parent");
  if ((kind == ItemKind::ParticleEmitter3D ||
       kind == ItemKind::ParticleAffector3D) &&
      parent && parentKind != ItemKind::ParticleSystem3D)
    return emitOpError(
        "particle emitters and affectors require a ParticleSystem3D parent");
  return ElementVerifier(*this, parent, parentKind, root).verify();
}

static llvm::StringRef partParents(ItemKind part) {
  switch (part) {
  case ItemKind::ButtonContent:
    return "Button, ToolButton, RoundButton, DelayButton or TabButton";
  case ItemKind::EmptyState:
    return "virtual view";
  case ItemKind::SliderHandle:
    return "Slider";
  case ItemKind::RangeLowerHandle:
  case ItemKind::RangeUpperHandle:
    return "RangeSlider";
  case ItemKind::ProgressTrack:
  case ItemKind::ProgressFill:
    return "ProgressIndicator";
  case ItemKind::ScrollTrack:
  case ItemKind::ScrollThumb:
    return "ScrollBar or ScrollIndicator";
  case ItemKind::ToggleIndicator:
    return "CheckBox or RadioButton or Switch";
  case ItemKind::SwitchThumb:
    return "Switch";
  case ItemKind::SpinUpIndicator:
  case ItemKind::SpinDownIndicator:
    return "SpinBox or DoubleSpinBox";
  case ItemKind::ComboContent:
  case ItemKind::ComboIndicator:
  case ItemKind::ComboOption:
  case ItemKind::ComboPopup:
    return "ComboBox";
  case ItemKind::TumblerOption:
    return "Tumbler";
  case ItemKind::PathViewOption:
    return "PathView";
  case ItemKind::TreeDisclosure:
    return "TreeRow";
  case ItemKind::SectionHeader:
    return "ListView or StandardListView";
  case ItemKind::SelectionStartHandle:
  case ItemKind::SelectionEndHandle:
    return "TableView or StandardTableView";
  default:
    return "";
  }
}
static bool acceptsPart(ItemKind control, ItemKind part) {
  if (part == ItemKind::EmptyState)
    return isVirtualView(control);
  switch (control) {
  case ItemKind::Button:
  case ItemKind::ToolButton:
  case ItemKind::RoundButton:
  case ItemKind::DelayButton:
  case ItemKind::TabButton:
    return part == ItemKind::ButtonContent;
  case ItemKind::Slider:
    return part == ItemKind::SliderHandle;
  case ItemKind::RangeSlider:
    return part == ItemKind::RangeLowerHandle ||
           part == ItemKind::RangeUpperHandle;
  case ItemKind::ProgressIndicator:
    return part == ItemKind::ProgressTrack || part == ItemKind::ProgressFill;
  case ItemKind::ScrollBar:
  case ItemKind::ScrollIndicator:
    return part == ItemKind::ScrollTrack || part == ItemKind::ScrollThumb;
  case ItemKind::CheckBox:
  case ItemKind::RadioButton:
    return part == ItemKind::ToggleIndicator;
  case ItemKind::Switch:
    return part == ItemKind::ToggleIndicator || part == ItemKind::SwitchThumb;
  case ItemKind::SpinBox:
  case ItemKind::DoubleSpinBox:
    return part == ItemKind::SpinUpIndicator ||
           part == ItemKind::SpinDownIndicator;
  case ItemKind::ComboBox:
    return part == ItemKind::ComboContent || part == ItemKind::ComboIndicator ||
           part == ItemKind::ComboOption || part == ItemKind::ComboPopup;
  case ItemKind::Tumbler:
    return part == ItemKind::TumblerOption;
  case ItemKind::PathView:
    return part == ItemKind::PathViewOption;
  case ItemKind::TreeRow:
    return part == ItemKind::TreeDisclosure;
  case ItemKind::ListView:
  case ItemKind::StandardListView:
    return part == ItemKind::SectionHeader;
  case ItemKind::TableView:
  case ItemKind::StandardTableView:
    return part == ItemKind::SelectionStartHandle ||
           part == ItemKind::SelectionEndHandle;
  default:
    return false;
  }
}

LogicalResult ElementVerifier::verify() {
  if (failed(verifyParts()))
    return failure();
  if (failed(verifyTemplates()))
    return failure();
  if (kind == ItemKind::ActionGroup)
    return verifyActionGroup();
  if (kind == ItemKind::ButtonGroup)
    return verifyButtonGroup();
  if ((kind == ItemKind::AnimatedImage || kind == ItemKind::MediaPlayer) &&
      !isStaticViewport(ownerOp))
    return ownerOp.emitOpError()
           << kind << " in a repetition requires a component delegate";
  if (kind == ItemKind::SecondaryWindow)
    return verifySecondaryWindow();
  if (kind == ItemKind::Loader3D && ownerOp.getId().empty())
    return ownerOp.emitOpError("Loader3D requires a named declaration");
  if (kind == ItemKind::Repeater3D) {
    auto instances = body.getOps<InstanceOp>();
    if (!llvm::hasSingleElement(instances) || ownerOp.getId().empty())
      return ownerOp.emitOpError(
          "Repeater3D requires a named element with one delegate");
    auto delegate = *instances.begin();
    if (delegate.getBody().front().getOps<RepeatOp>().empty())
      return delegate.emitOpError("Repeater3D requires a for clause");
    auto handle = (llvm::Twine(delegate.getComponent()) + "Handle").str();
    bool modelAccess = false;
    for (auto property : body.getOps<PropertyOp>()) {
      if (property.getName() == "delegate-model-access" &&
          (std::exchange(modelAccess, true) ||
           !isa<StringType>(property.getInitial().getType()) ||
           property.getVisibility() != "out"))
        return property.emitOpError(
            "delegate-model-access requires one string binding");
    }
    llvm::StringSet<> events;
    for (auto handler : body.getOps<HandlerOp>()) {
      auto name = handler.getName();
      if (name != "object-added" && name != "object-removed")
        return handler.emitOpError("unknown Repeater3D event");
      if (!events.insert(name).second)
        return handler.emitOpError("duplicate Repeater3D event handler");
      auto parsed = llvm::json::parse(handler.getParameters());
      if (!parsed) {
        llvm::consumeError(parsed.takeError());
        return handler.emitOpError("invalid Repeater3D event signature");
      }
      auto *args = parsed->getAsArray();
      auto *index =
          args && args->size() == 2 ? (*args)[0].getAsObject() : nullptr;
      auto *item =
          args && args->size() == 2 ? (*args)[1].getAsObject() : nullptr;
      if (!index || index->getString("ty") != "int" || !item ||
          item->getString("ty") != handle)
        return handler.emitOpError(
            "expected the index and typed delegate handle");
    }
  }
  if (kind == ItemKind::MeshLoader3D)
    return verifyMeshLoader();
  if (isNativeDialog(kind))
    return verifyNativeDialog();
  if (kind == ItemKind::SoundEffect)
    return verifySoundEffect();
  if (kind == ItemKind::Timer || kind == ItemKind::FrameAnimation ||
      kind == ItemKind::GameClock)
    return verifyClock();
  if (kind == ItemKind::Action)
    return verifyAction();
  if (failed(verifyRelations()))
    return failure();
  if (failed(verifyMembers()))
    return failure();
  return verifyCounts();
}

LogicalResult ElementVerifier::verifyParts() {
  if (kind == ItemKind::StackLayout && !isStaticViewport(ownerOp))
    return ownerOp.emitOpError(
        "StackLayout in a repeated scope requires a component delegate");
  if (auto required = partParents(kind);
      !required.empty() &&
      (!acceptsPart(parentKind, kind) || !body.getOps<RepeatOp>().empty() ||
       !body.getOps<ShowIfOp>().empty()))
    return ownerOp.emitOpError() << "requires a static child of " << required;
  if (kind == ItemKind::SelectionStartHandle ||
      kind == ItemKind::SelectionEndHandle) {
    for (auto &child : body) {
      auto name = child.getAttrOfType<StringAttr>("name");
      if (name && isa<BindOp, StateSetOp, AnimateOp>(child) &&
          (name.getValue() == "x" || name.getValue() == "y"))
        return child.emitOpError(
            "selection handle position is assigned by its table");
    }
  }
  if (kind == ItemKind::ScrollTrack || kind == ItemKind::ScrollThumb) {
    for (auto &child : body) {
      auto name = child.getAttrOfType<StringAttr>("name");
      if (name && isa<BindOp, StateSetOp, AnimateOp>(child) &&
          llvm::StringSwitch<bool>(name.getValue())
              .Cases({"x", "y", "width", "height", "min-width", "min-height",
                      "preferred-width", "preferred-height", "max-width",
                      "max-height"},
                     true)
              .Default(false))
        return child.emitOpError(
            "scroll part bounds are assigned by its parent");
    }
  }
  if ((kind == ItemKind::ComboOption || kind == ItemKind::TumblerOption ||
       kind == ItemKind::PathViewOption) &&
      !staticPropertyOwner(ownerOp.getOperation()))
    return ownerOp.emitOpError()
           << kind << " in a repeated control requires a component delegate";
  if (kind == ItemKind::ComboPopup) {
    for (auto &child : body) {
      if (auto bind = dyn_cast<BindOp>(child)) {
        auto name = bind.getName();
        auto type = bind.getInput().getType();
        bool valid = llvm::StringSwitch<bool>(name)
                         .Cases({"width", "max-height"},
                                isa<LengthType, PercentType>(type))
                         .Cases({"row-height", "padding", "border-width",
                                 "border-radius"},
                                isa<LengthType>(type))
                         .Cases({"background", "border-color"},
                                isa<BrushType, ColorType>(type))
                         .Case("scroll-indicator", isa<BoolType>(type))
                         .Default(false);
        if (!valid)
          return bind.emitOpError("invalid ComboPopup property or type");
      } else if (!isa<EndOp>(child) && !isExpression(child)) {
        return child.emitOpError(
            "ComboPopup accepts only one-way property bindings");
      }
    }
  }
  llvm::DenseSet<ItemKind> parts;
  for (auto child : body.getOps<ElementOp>()) {
    auto part = child.getItemKind();
    if (!partParents(part).empty() && !parts.insert(part).second)
      return ownerOp.emitOpError() << "accepts at most one " << part;
  }
  if (kind == ItemKind::MonthGrid &&
      llvm::count_if(body.getOps<ElementOp>(), [](ElementOp child) {
        return child.getItemKind() == ItemKind::DayCell;
      }) > 1)
    return ownerOp.emitOpError("MonthGrid accepts only one DayCell");
  if (kind == ItemKind::SplitView &&
      llvm::count_if(body.getOps<ElementOp>(), [](ElementOp child) {
        return child.getItemKind() == ItemKind::SplitHandle;
      }) > 1)
    return ownerOp.emitOpError("SplitView accepts only one SplitHandle");
  if (kind == ItemKind::SectionHeader &&
      !llvm::any_of(parent.getBody().front().getOps<BindOp>(), [](BindOp bind) {
        return bind.getName() == "section-field";
      }))
    return ownerOp.emitOpError(
        "SectionHeader requires a list with section-field");

  return success();
}

LogicalResult ElementVerifier::verifyTemplates() {
  bool templateRoot =
      kind == ItemKind::DayCell || kind == ItemKind::SplitHandle ||
      kind == ItemKind::TreeDisclosure || kind == ItemKind::SectionHeader ||
      kind == ItemKind::ComboOption || kind == ItemKind::TumblerOption ||
      kind == ItemKind::PathViewOption;
  auto enclosing = enclosingVisualTemplate(ownerOp);
  auto visualTemplate = templateRoot ? kind
                        : enclosing  ? enclosing.getItemKind()
                                     : ItemKind::Invalid;
  if (visualTemplate != ItemKind::Invalid) {
    if ((kind == ItemKind::DayCell && parentKind != ItemKind::MonthGrid) ||
        (kind == ItemKind::SplitHandle && parentKind != ItemKind::SplitView))
      return ownerOp.emitOpError()
             << kind << " requires a "
             << (kind == ItemKind::DayCell ? "MonthGrid" : "SplitView")
             << " parent";
    if (!ownerOp.getId().empty())
      return ownerOp.emitOpError()
             << visualTemplate << " templates are anonymous";
    for (auto &child : body) {
      if (auto element = dyn_cast<ElementOp>(child)) {
        if (llvm::is_contained(
                std::initializer_list<ItemKind>{
                    ItemKind::Rectangle, ItemKind::Text, ItemKind::Label,
                    ItemKind::Image, ItemKind::Sprite2D, ItemKind::Path,
                    ItemKind::StyledText, ItemKind::GridLayout, ItemKind::Row,
                    ItemKind::FlowLayout, ItemKind::FlexboxLayout,
                    ItemKind::VerticalBox, ItemKind::HorizontalBox,
                    ItemKind::VerticalLayout, ItemKind::HorizontalLayout},
                element.getItemKind()))
          continue;
      }
      if (!isa<BindOp, ShowIfOp, EndOp>(child) && !isExpression(child))
        return child.emitOpError()
               << visualTemplate
               << " accepts visual elements and read-only bindings";
      if (templateRoot && isa<ShowIfOp>(child))
        return child.emitOpError() << kind << " cannot be conditional";
      if (templateRoot)
        if (auto bind = dyn_cast<BindOp>(child)) {
          auto type = bind.getInput().getType();
          auto name = bind.getName();
          if (!((name == "background" || name == "border-color") &&
                isa<BrushType, ColorType>(type)) &&
              !((name == "border-width" || name == "border-radius") &&
                isa<LengthType>(type)) &&
              !(name == "opacity" && isa<FloatType>(type)) &&
              !(name == "visible" && isa<BoolType>(type)) &&
              !(kind == ItemKind::DayCell && name == "accessible-description" &&
                isa<StringType>(type)) &&
              !(kind == ItemKind::SectionHeader && name == "accessible-name" &&
                isa<StringType>(type)))
            return child.emitOpError() << "invalid " << kind << " binding";
        }
    }
  }
  if (auto delegate = ownerOp.getDelegate()) {
    auto base = llvm::StringSwitch<ItemKind>(*delegate)
                    .Case("ItemDelegate", ItemKind::Button)
                    .Case("CheckDelegate", ItemKind::CheckBox)
                    .Case("RadioDelegate", ItemKind::RadioButton)
                    .Case("SwitchDelegate", ItemKind::Switch)
                    .Default(ItemKind::Invalid);
    if (base != kind)
      return ownerOp.emitOpError("invalid item delegate kind");
  }
  virtualDelegate = isVirtualItemDelegate(ownerOp);
  if (virtualDelegate) {
    auto invalidPart = [&](ElementOp part) {
      return !isVirtualSwitchPart(kind, part);
    };
    if (!ownerOp.getId().empty() ||
        llvm::any_of(body.getOps<ElementOp>(), invalidPart) ||
        !body.getOps<InstanceOp>().empty() ||
        !body.getOps<PropertyOp>().empty() ||
        !body.getOps<CallbackOp>().empty())
      return ownerOp.emitOpError("virtual item delegates require an anonymous "
                                 "template with only supported visual parts");
  }
  if (virtualDelegate &&
      (kind == ItemKind::CheckBox || kind == ItemKind::Switch) &&
      !llvm::hasSingleElement(body.getOps<RowLinkOp>()))
    return ownerOp.emitOpError(
        "virtual toggle delegates require one writable row field");

  return success();
}

LogicalResult ElementVerifier::verifyActionGroup() {

  if (!parent || !isa<ComponentOp>(parent->getParentOp()) ||
      ownerOp.getId().empty())
    return ownerOp.emitOpError(
        "ActionGroup requires a named declaration at the component root");
  llvm::StringSet<> bindings;
  bool handled = false;
  for (auto &child : body) {
    if (isa<BindOp, ControlLinkOp>(child)) {
      auto name = child.getAttrOfType<StringAttr>("name").getValue();
      auto input = child.getOperand(0);
      if (!bindings.insert(name).second)
        return child.emitOpError("duplicate ActionGroup binding");
      if (name == "current-value" && isa<StringType>(input.getType()) &&
          !nonExclusiveGroup(ownerOp))
        continue;
      if (isa<BindOp>(child) && isa<BoolType>(input.getType()) &&
          (name == "enabled" ||
           (name == "exclusive" && input.getDefiningOp<LiteralOp>())))
        continue;
      return child.emitOpError("invalid ActionGroup property or type");
    }
    if (auto action = dyn_cast<ElementOp>(child);
        action && action.getItemKind() == ItemKind::Action)
      continue;
    if (auto handler = dyn_cast<HandlerOp>(child);
        handler && handler.getName() == "activated" && !handled) {
      handled = true;
      continue;
    }
    if (!isa<EndOp>(child) && !isExpression(child))
      return child.emitOpError(
          "ActionGroup only accepts bindings, Actions and activated(value)");
  }
  return success();
}

LogicalResult ElementVerifier::verifyButtonGroup() {

  if (!parent || !isa<ComponentOp>(parent->getParentOp()) ||
      ownerOp.getId().empty())
    return ownerOp.emitOpError(
        "ButtonGroup requires a named declaration at the component root");
  llvm::StringSet<> bindings;
  const bool nonExclusive = nonExclusiveButtonGroup(ownerOp);
  for (Operation &child : body) {
    if (isa<BindOp, ControlLinkOp>(child)) {
      auto name = child.getAttrOfType<StringAttr>("name").getValue();
      auto type = child.getOperand(0).getType();
      if (!bindings.insert(name).second ||
          !((name == "current-index" && isa<IntType>(type)) ||
            ((name == "current-value" || name == "accessible-name") &&
             isa<StringType>(type)) ||
            ((name == "enabled" || name == "exclusive") &&
             isa<BoolType>(type))))
        return child.emitOpError("incorrect ButtonGroup property or type");
      if (name == "exclusive" &&
          (!isa<BindOp>(child) ||
           !child.getOperand(0).getDefiningOp<LiteralOp>()))
        return child.emitOpError(
            "ButtonGroup exclusive requires a literal bool");
      if (nonExclusive && (name == "current-index" || name == "current-value"))
        return child.emitOpError(
            "selection properties require an exclusive ButtonGroup");
    } else if (nonExclusive && isa<HandlerOp>(child)) {
      return child.emitOpError("selected requires an exclusive ButtonGroup");
    } else if (!isa<HandlerOp, EndOp>(child) && !isExpression(child)) {
      return child.emitOpError(
          "ButtonGroup only accepts property bindings and selected(value)");
    }
  }
  if (bindings.contains("current-index") && bindings.contains("current-value"))
    return ownerOp.emitOpError(
        "ButtonGroup accepts either current-index or current-value");
  return success();
}

LogicalResult ElementVerifier::verifySecondaryWindow() {

  if (!isWindow(parentKind) || !isa<ComponentOp>(parent->getParentOp()) ||
      ownerOp.getId().empty())
    return ownerOp.emitOpError(
        "SecondaryWindow requires a named declaration at the root Window");
  if (!llvm::hasSingleElement(body.getOps<InstanceOp>()))
    return ownerOp.emitOpError(
        "SecondaryWindow requires one Window component instance");
  bool visible = false;
  for (Operation &child : body) {
    if (auto bind = dyn_cast<BindOp>(child)) {
      if (std::exchange(visible, true) || bind.getName() != "visible" ||
          !isa<BoolType>(bind.getInput().getType()))
        return child.emitOpError(
            "SecondaryWindow requires a single boolean visibility binding");
    } else if (auto link = dyn_cast<ControlLinkOp>(child)) {
      if (std::exchange(visible, true) || link.getName() != "visible")
        return child.emitOpError(
            "SecondaryWindow requires a single visibility link");
    } else if (!isa<InstanceOp, EndOp>(child) && !isExpression(child)) {
      return child.emitOpError(
          "SecondaryWindow only accepts visibility and a Window instance");
    }
  }
  return success();
}

LogicalResult ElementVerifier::verifyMeshLoader() {

  if (!parent || !isa<ComponentOp>(parent->getParentOp()) ||
      ownerOp.getId().empty())
    return ownerOp.emitOpError("MeshLoader3D requires a named static "
                               "declaration at the component root");
  llvm::StringSet<> properties;
  for (Operation &child : body) {
    if (auto bind = dyn_cast<BindOp>(child)) {
      auto name = bind.getName();
      auto type = bind.getInput().getType();
      if (!((name == "source" && isa<StringType>(type)) ||
            (name == "revision" && isa<IntType>(type)) ||
            (name == "instance-table" && isa<InstanceTable3DType>(type)) ||
            ((name == "active" || name == "auto-lod" ||
              name == "lightmap-uv") &&
             isa<BoolType>(type))))
        return child.emitOpError("incorrect MeshLoader3D property or type");
      if (!properties.insert(name).second)
        return child.emitOpError("duplicate MeshLoader3D binding");
    } else if (auto property = dyn_cast<PropertyOp>(child)) {
      auto name = property.getName();
      auto type = sceneMountPropertyType(name, ownerOp.getContext());
      if (!type || type != property.getInitial().getType() ||
          property.getVisibility() != "out" || !properties.insert(name).second)
        return child.emitOpError(
            "MeshLoader3D placement requires one binding of the declared type");
    } else if (!isa<EndOp>(child) && !isExpression(child)) {
      return child.emitOpError("MeshLoader3D only accepts one-way bindings");
    }
  }
  return success();
}

LogicalResult ElementVerifier::verifyNativeDialog() {

  if (!parent || !isa<ComponentOp>(parent->getParentOp()) ||
      ownerOp.getId().empty())
    return ownerOp.emitOpError()
           << kind
           << " requires a named static declaration at the component root";
  llvm::StringSet<> properties;
  llvm::StringSet<> handlers;
  for (Operation &child : body) {
    if (auto bind = dyn_cast<BindOp>(child)) {
      auto name = bind.getName();
      auto type = bind.getInput().getType();
      bool common = (name == "title" && isa<StringType>(type)) ||
                    (name == "enabled" && isa<BoolType>(type));
      bool specific =
          kind == ItemKind::FileDialog
              ? (name == "mode" && isa<FileDialogModeType>(type)) ||
                    ((name == "directory" || name == "file-name" ||
                      name == "export-source") &&
                     isa<StringType>(type)) ||
                    (name == "name-filters" && isa<StringListType>(type))
              : (name == "buttons" && isa<MessageButtonsType>(type)) ||
                    (name == "level" && isa<MessageLevelType>(type)) ||
                    ((name == "text" || name == "informative-text") &&
                     isa<StringType>(type));
      if (!common && !specific)
        return child.emitOpError()
               << "incorrect " << kind << " property or type";
      if (!properties.insert(name).second)
        return child.emitOpError() << "duplicate " << kind << " binding";
    } else if (auto handler = dyn_cast<HandlerOp>(child)) {
      if (!handlers.insert(handler.getName()).second)
        return child.emitOpError() << "duplicate " << kind << " result handler";
    } else if (!isa<EndOp>(child) && !isExpression(child)) {
      return child.emitOpError()
             << kind << " only accepts bindings and result handlers";
    }
  }
  return success();
}

LogicalResult ElementVerifier::verifySoundEffect() {

  if (!parent || !isa<ComponentOp>(parent->getParentOp()) ||
      ownerOp.getId().empty())
    return ownerOp.emitOpError("SoundEffect requires a named static "
                               "declaration at the component root");
  llvm::StringSet<> properties;
  for (Operation &child : body) {
    if (auto bind = dyn_cast<BindOp>(child)) {
      auto name = bind.getName();
      auto type = bind.getInput().getType();
      if (!(((name == "source" || name == "distance-model" ||
              name == "spatial-mode") &&
             isa<StringType>(type)) ||
            ((name == "position-2d" || name == "listener-position-2d") &&
             isa<Point2DType>(type)) ||
            ((name == "listener-right-2d" || name == "emitter-forward-2d") &&
             isa<Vector2DType>(type)) ||
            ((name == "reference-distance-2d" ||
              name == "distance-cutoff-2d") &&
             isa<LengthType>(type)) ||
            ((name == "volume" || name == "reference-distance" ||
              name == "distance-cutoff" || name == "manual-attenuation" ||
              name == "directivity" || name == "directivity-order" ||
              name == "occlusion-attenuation" || name == "low-pass-cutoff") &&
             isa<FloatType>(type)) ||
            ((name == "muted" || name == "spatial") && isa<BoolType>(type)) ||
            (name == "loops" && isa<IntType>(type)) ||
            ((name == "position" || name == "listener-position") &&
             isa<Point3DType>(type)) ||
            ((name == "listener-right" || name == "emitter-forward") &&
             isa<Vector3DType>(type))))
        return child.emitOpError("incorrect SoundEffect property or type");
      if (!properties.insert(name).second)
        return child.emitOpError("duplicate SoundEffect property");
    } else if (!isa<EndOp>(child) && !isExpression(child)) {
      return child.emitOpError(
          "SoundEffect only accepts one-way property bindings");
    }
  }
  return success();
}

LogicalResult ElementVerifier::verifyClock() {

  if (!parent || !isa<ComponentOp>(parent->getParentOp()) ||
      ownerOp.getId().empty())
    return ownerOp.emitOpError()
           << kind
           << " requires a named static declaration at the component root";
  llvm::StringSet<> properties;
  bool handled = false;
  for (Operation &child : body) {
    if (auto bind = dyn_cast<BindOp>(child)) {
      auto name = bind.getName();
      auto type = bind.getInput().getType();
      const bool common = name == "running" && isa<BoolType>(type);
      const bool timed = kind == ItemKind::Timer &&
                         ((name == "interval" && isa<IntType>(type)) ||
                          ((name == "repeat" || name == "triggered-on-start") &&
                           isa<BoolType>(type)));
      const bool offscreen = kind == ItemKind::FrameAnimation &&
                             name == "canvas-offscreen" && isa<BoolType>(type);
      const bool fixed =
          kind == ItemKind::GameClock &&
          (((name == "steps-per-second" || name == "max-steps-per-frame" ||
             name == "initial-tick") &&
            isa<IntType>(type)) ||
           (name == "time-scale" && isa<FloatType>(type)));
      if (!common && !timed && !offscreen && !fixed)
        return child.emitOpError("incorrect property type or name for ")
               << kind;
      if (!properties.insert(name).second)
        return child.emitOpError("duplicate property for ") << kind;
    } else if (auto link = dyn_cast<ControlLinkOp>(child)) {
      if (link.getName() != "running" || !properties.insert("running").second)
        return child.emitOpError()
               << kind << " requires a single running binding";
    } else if (auto handler = dyn_cast<HandlerOp>(child)) {
      const llvm::StringRef event =
          kind == ItemKind::GameClock ? "step" : "triggered";
      if (handler.getName() != event || handled)
        return child.emitOpError()
               << kind << " accepts one " << event << " handler";
      handled = true;
    } else if (!isa<EndOp>(child) && !isExpression(child)) {
      return child.emitOpError()
             << kind
             << " only accepts property bindings and triggered handlers";
    }
  }
  return success();
}

LogicalResult ElementVerifier::verifyAction() {

  const bool inlineAction = parentKind == ItemKind::ActionGroup;
  if (!parent || (!inlineAction && !isa<ComponentOp>(parent->getParentOp())) ||
      ownerOp.getId().empty())
    return ownerOp.emitOpError("Action requires a named declaration at the "
                               "component root or in an ActionGroup");
  auto groupRefs = body.getOps<ActionGroupRefOp>();
  if ((!groupRefs.empty() && !llvm::hasSingleElement(groupRefs)) ||
      (inlineAction &&
       (groupRefs.empty() || (*groupRefs.begin()).getGroup() !=
                                 parent.getKey().value_or(parent.getId()))))
    return ownerOp.emitOpError(
        "Action requires a single ActionGroup membership");
  llvm::StringSet<> properties;
  bool handled = false;
  for (Operation &child : body) {
    if (auto bind = dyn_cast<BindOp>(child)) {
      auto name = bind.getName();
      auto type = bind.getInput().getType();
      if (!((name == "text" || name == "shortcut") && isa<StringType>(type)) &&
          !(name == "icon" && isa<ImageType>(type)) &&
          !((name == "enabled" || name == "checked" || name == "checkable") &&
            isa<BoolType>(type)))
        return child.emitOpError("invalid Action property or type");
      if (!properties.insert(name).second)
        return child.emitOpError("duplicate Action property");
    } else if (auto link = dyn_cast<ControlLinkOp>(child)) {
      if (!properties.insert(link.getName()).second)
        return child.emitOpError("duplicate Action property");
    } else if (isa<HandlerOp>(child)) {
      if (handled)
        return child.emitOpError("duplicate Action handler");
      handled = true;
    } else if (!isa<ActionGroupRefOp, EndOp>(child) && !isExpression(child)) {
      return child.emitOpError(
          "Action only accepts property bindings and activated()");
    }
  }
  return success();
}

LogicalResult ElementVerifier::verifyRelations() {
  auto refs = body.getOps<ActionRefOp>();
  linkedAction = !refs.empty();
  if (linkedAction && ((!isPushButton(kind) && kind != ItemKind::MenuItem &&
                        kind != ItemKind::Shortcut) ||
                       !llvm::hasSingleElement(refs)))
    return ownerOp.emitOpError(
        "requires one Action reference on a push button, MenuItem or Shortcut");
  if (linkedAction && !virtualDelegate)
    for (auto ancestor = ownerOp; ancestor;
         ancestor = ancestor->getParentOfType<ElementOp>())
      if (!ancestor.getBody().empty() &&
          !ancestor.getBody().front().getOps<RepeatOp>().empty())
        return ownerOp.emitOpError(
            "Action presentations require a stable element path");

  if (kind == ItemKind::Shortcut) {
    llvm::StringSet<> bindings;
    for (Operation &child : body) {
      if (auto bind = dyn_cast<BindOp>(child)) {
        auto name = bind.getName();
        auto type = bind.getInput().getType();
        if (!((name == "sequence" && isa<StringType>(type)) ||
              (name == "sequences" && isa<StringListType>(type)) ||
              ((name == "enabled" || name == "visible" ||
                name == "auto-repeat" || name == "focus-within") &&
               isa<BoolType>(type))))
          return child.emitOpError("incorrect Shortcut property or type");
        if (!bindings.insert(name).second)
          return child.emitOpError("duplicate Shortcut binding");
      } else if (!isa<HandlerOp, ActionRefOp, ShowIfOp, EndOp>(child) &&
                 !isExpression(child)) {
        return child.emitOpError(
            "Shortcut only accepts bindings and activation handlers");
      }
    }
    if (bindings.contains("sequence") && bindings.contains("sequences"))
      return ownerOp.emitOpError("Shortcut requires sequence or sequences");
  }
  if (kind == ItemKind::Tooltip && (root || parentKind == ItemKind::Tooltip))
    return ownerOp.emitOpError("Tooltip requires a visual owner");
  if (kind == ItemKind::PopupWindow && root)
    return ownerOp.emitOpError("PopupWindow requires a visual owner");
  if (kind == ItemKind::SystemTrayIcon && !root)
    return ownerOp.emitOpError("SystemTrayIcon requires a top-level component");
  if (kind == ItemKind::ApplicationWindow && !root)
    return ownerOp.emitOpError("ApplicationWindow requires a component root");
  if (pageSlot && (root || (parentKind != ItemKind::Page &&
                            parentKind != ItemKind::ApplicationWindow)))
    return ownerOp.emitOpError()
           << kind
           << " requires a direct Page parent or ApplicationWindow parent";
  if (isSwipeSlot(kind) && parentKind != ItemKind::SwipeDelegate)
    return ownerOp.emitOpError(
        "swipe slots require a direct SwipeDelegate parent");
  if (forbiddenInTooltip(kind))
    for (auto ancestor = parent; ancestor;
         ancestor = ancestor->getParentOfType<ElementOp>())
      if (ancestor.getItemKind() == ItemKind::Tooltip)
        return ownerOp.emitOpError(
            "Tooltip content cannot be a popup or virtual view");
  if ((kind == ItemKind::Menu && parentKind != ItemKind::MenuBar &&
       parentKind != ItemKind::Menu &&
       parentKind != ItemKind::ContextMenuArea &&
       parentKind != ItemKind::SystemTrayIcon) ||
      ((kind == ItemKind::MenuItem || kind == ItemKind::MenuSeparator) &&
       parentKind != ItemKind::Menu))
    return ownerOp.emitOpError("requires a menu container");
  if (kind == ItemKind::TreeRow &&
      (parentKind != ItemKind::TreeView || !validTreeRoles(ownerOp)))
    return ownerOp.emitOpError(
        "TreeRow requires integer key and parent-key fields of "
        "a repeated record model");
  if ((kind == ItemKind::TableRow && parentKind != ItemKind::TableView) ||
      (kind == ItemKind::TableColumn && !isTableView(parentKind)))
    return ownerOp.emitOpError("requires a TableView parent");
  if (kind == ItemKind::TableCell && parentKind != ItemKind::TableRow)
    return ownerOp.emitOpError("requires a TableRow parent");
  if (kind == ItemKind::TreeCell || isTypedRowEditor(kind)) {
    auto row = enclosingTreeRow(ownerOp);
    if ((kind == ItemKind::TreeCell && !row) ||
        (row && !hasStaticEditorPath(ownerOp, row)))
      return ownerOp.emitOpError(
          "requires a stable child path within a TreeRow");
    if (isTypedRowEditor(kind) && (parentKind == ItemKind::TableRow || row) &&
        !llvm::hasSingleElement(ownerOp.getBody().front().getOps<RowLinkOp>()))
      return ownerOp.emitOpError(
          row ? "tree editors require exactly one writable field link"
              : "table editors require exactly one writable field link");
  }
  if (isVirtualView(kind) || kind == ItemKind::SwipeView ||
      kind == ItemKind::StackView) {
    for (auto ancestor = parent; ancestor;
         ancestor = ancestor->getParentOfType<ElementOp>()) {
      if (!ancestor.getBody().empty() &&
          !ancestor.getBody().front().getOps<RepeatOp>().empty())
        return ownerOp.emitOpError()
               << (isVirtualView(kind) ? llvm::StringRef("virtual views")
                                       : stringifyItemKind(kind))
               << " cannot be inside a repeated template";
    }
  }
  auto groupRefs = body.getOps<RadioGroupRefOp>();
  auto checkRefs = body.getOps<CheckGroupRefOp>();
  hasCheckRefs = !checkRefs.empty();
  auto scrollTargets = body.getOps<ScrollTargetOp>();
  attachedScroll = !scrollTargets.empty();
  if (attachedScroll &&
      (!scrollControl || !llvm::hasSingleElement(scrollTargets)))
    return ownerOp.emitOpError(
        "a scroll control accepts a single target viewport");
  if (!checkRefs.empty() && ((!pushButton && kind != ItemKind::CheckBox &&
                              kind != ItemKind::Switch) ||
                             !llvm::hasSingleElement(checkRefs)))
    return ownerOp.emitOpError(
        "requires a single non-exclusive ButtonGroup on a toggle");
  attachedRadio = !groupRefs.empty();
  if (attachedRadio &&
      ((!pushButton && kind != ItemKind::RadioButton) ||
       parentKind == ItemKind::RadioGroup ||
       !llvm::hasSingleElement(groupRefs) || !checkRefs.empty()))
    return ownerOp.emitOpError(
        "requires a single exclusive ButtonGroup outside RadioGroup");
  if (linkedAction && (attachedRadio || !checkRefs.empty()))
    return ownerOp.emitOpError(
        "an Action presentation cannot also join a ButtonGroup");
  if ((kind == ItemKind::RadioButton && !attachedRadio && !virtualDelegate &&
       parentKind != ItemKind::RadioGroup) ||
      (kind == ItemKind::Tab &&
       (!parent || parent.getItemKind() != ItemKind::TabWidget)) ||
      (kind == ItemKind::TabButton &&
       (!parent || parent.getItemKind() != ItemKind::TabBar)) ||
      (kind == ItemKind::SwipePage &&
       (!parent || parent.getItemKind() != ItemKind::SwipeView)) ||
      (kind == ItemKind::StackPage &&
       (!parent || parent.getItemKind() != ItemKind::StackView)) ||
      (kind == ItemKind::StackItem &&
       (!parent || parent.getItemKind() != ItemKind::StackLayout)))
    return ownerOp.emitOpError("requires a matching selection container");
  if (hasNavigationValue(ownerOp)) {
    if (!staticPropertyOwner(ownerOp.getOperation()))
      return ownerOp.emitOpError(
          "navigation by value requires a statically addressed group");
    for (Operation &child : body) {
      if (isa<BindOp, ControlLinkOp>(child) &&
          child.getAttrOfType<StringAttr>("name").getValue() == "current-index")
        return child.emitOpError(
            "selection accepts either current-index or current-value");
      if (auto item = dyn_cast<ElementOp>(child);
          item &&
          (item.getItemKind() == childKind ||
           (kind == ItemKind::StackLayout &&
            item.getItemKind() == ItemKind::StackItem)) &&
          !llvm::any_of(item.getBody().front().getOps<BindOp>(),
                        [](BindOp bind) { return bind.getName() == "value"; }))
        return child.emitOpError("requires value when the navigation group "
                                 "selects by current-value");
    }
  }
  if ((kind == ItemKind::TabBar || kind == ItemKind::TabWidget) &&
      llvm::any_of(
          body.getOps<BindOp>(),
          [](BindOp bind) { return bind.getName() == "reorderable"; }) &&
      !writableNavigationModelRead(ownerOp))
    return ownerOp.emitOpError()
           << "reorderable " << kind
           << " requires a repeated tab over a writable list property";

  return success();
}

LogicalResult ElementVerifier::verifyChildrenAndLinks(Operation &child) {
  if (isa<ElementOp, InstanceOp>(child)) {
    if (kind == ItemKind::StandardListView)
      return child.emitOpError(
          "StandardListView cannot contain child elements");
    if (kind == ItemKind::SplitView && !child.getRegion(0).empty() &&
        !child.getRegion(0).front().getOps<RepeatOp>().empty())
      return child.emitOpError(
          "SplitView panes require stable child positions");
    auto element = dyn_cast<ElementOp>(child);
    auto childType = element ? element.getItemKind() : ItemKind::Invalid;
    if (kind == ItemKind::SwipeDelegate) {
      if (!isSwipeSlot(childType) ||
          !element.getBody().front().getOps<RepeatOp>().empty() ||
          !element.getBody().front().getOps<ShowIfOp>().empty())
        return child.emitOpError("SwipeDelegate requires static swipe slots");
      if (!swipeSlots.insert(childType).second)
        return child.emitOpError() << "duplicate " << childType << " slot";
    }
    if (kind == ItemKind::DialogButtonBox &&
        ((childType != ItemKind::Button &&
          childType != ItemKind::DialogButton &&
          childType != ItemKind::StandardButton) ||
         !element.getBody().front().getOps<RepeatOp>().empty()))
      return child.emitOpError(
          "DialogButtonBox requires direct button children without repetition");
    if (kind == ItemKind::TimePicker || isPickerPopup(kind))
      return child.emitOpError() << kind << " uses built-in picker children";
    if (childType == ItemKind::PageHeader ||
        childType == ItemKind::PageFooter ||
        (kind == ItemKind::ApplicationWindow &&
         childType == ItemKind::MenuBar)) {
      if (!pageSlots.insert(childType).second)
        return child.emitOpError() << kind << " accepts only one " << childType;
      if (!element.getBody().front().getOps<RepeatOp>().empty())
        return child.emitOpError("window and page bands cannot repeat");
    }
    if (childType == ItemKind::Tooltip)
      ++tooltips;
    if (tree) {
      if (childType != ItemKind::TreeRow)
        return child.emitOpError("TreeView requires a repeated TreeRow");
      ++listChildren;
    }
    if (kind == ItemKind::Tooltip)
      ++tooltipChildren;
    if (table) {
      if (childType == ItemKind::TableColumn) {
        auto &columnBody = element.getBody().front();
        if (standardTable && (!columnBody.getOps<RepeatOp>().empty() ||
                              !columnBody.getOps<ShowIfOp>().empty()))
          return child.emitOpError("StandardTableView requires static columns");
        ++columns;
      } else if (!standardTable && childType == ItemKind::TableRow && !cells &&
                 !element.getBody().empty()) {
        auto &body = element.getBody().front();
        cells = llvm::count_if(
            body, [](Operation &op) { return isa<ElementOp, InstanceOp>(op); });
        if (!llvm::hasSingleElement(body.getOps<RepeatOp>()) ||
            !body.getOps<ShowIfOp>().empty())
          return child.emitOpError(
              "TableRow requires one repeat and no condition");
      } else {
        if (standardTable)
          return child.emitOpError(
              "StandardTableView accepts static TableColumn children");
        return child.emitOpError("TableView requires static TableColumn "
                                 "children and one repeated TableRow");
      }
    }
    if (kind == ItemKind::TableRow && !child.getRegion(0).empty() &&
        !child.getRegion(0).front().getOps<RepeatOp>().empty())
      return child.emitOpError("table cells cannot be repeated");
    if (kind == ItemKind::TableRow) {
      unsigned parsers = 0;
      child.walk([&](ClipboardPasteOp) { ++parsers; });
      if (parsers > 1)
        return child.emitOpError(
            "each table column accepts only one clipboard-paste handler");
    }
    if (kind == ItemKind::MenuItem || kind == ItemKind::MenuSeparator ||
        (kind == ItemKind::MenuBar && childType != ItemKind::Menu) ||
        (kind == ItemKind::Menu && childType != ItemKind::Menu &&
         childType != ItemKind::MenuItem &&
         childType != ItemKind::MenuSeparator))
      return child.emitOpError("invalid menu child");
    if (childType == ItemKind::Menu)
      ++contextMenus;
    if (kind == ItemKind::ToolSeparator)
      return child.emitOpError("ToolSeparator cannot contain child elements");
    if ((interval || kind == ItemKind::Dial ||
         kind == ItemKind::PageIndicator || kind == ItemKind::Calendar ||
         kind == ItemKind::MonthGrid || kind == ItemKind::DayOfWeekRow ||
         kind == ItemKind::WeekNumberColumn || kind == ItemKind::Tumbler ||
         kind == ItemKind::PathView || kind == ItemKind::Spinner ||
         kind == ItemKind::BusyIndicator) &&
        childType != ItemKind::Tooltip && !acceptsPart(kind, childType) &&
        !(kind == ItemKind::MonthGrid && childType == ItemKind::DayCell)) {
      if (interval)
        return child.emitOpError(
            "RangeSlider only accepts handle parts and Tooltip children");
      return child.emitOpError() << kind << " only accepts Tooltip children";
    }
  }
  if (interval) {
    if (auto binding = dyn_cast<BindOp>(child)) {
      auto name = binding.getName();
      auto type = binding.getInput().getType();
      if (((name == "lower-value" || name == "upper-value" ||
            name == "minimum" || name == "maximum" || name == "step") &&
           !isa<FloatType>(type)) ||
          (name == "orientation" && !isa<OrientationType>(type)) ||
          (name == "enabled" && !isa<BoolType>(type)))
        return child.emitOpError("incorrect RangeSlider property type");
      if ((name == "lower-value" || name == "upper-value") &&
          !intervalEndpoints.insert(name).second)
        return child.emitOpError("duplicate RangeSlider endpoint");
    }
    if (auto link = dyn_cast<ControlLinkOp>(child)) {
      if (!intervalEndpoints.insert(link.getName()).second)
        return child.emitOpError("duplicate RangeSlider endpoint");
      if (auto read = link.getInput().getDefiningOp<ReadOp>()) {
        if (intervalTarget && intervalTarget.getValue() == read.getValue() &&
            intervalTarget.getOwner().value_or("root") ==
                read.getOwner().value_or("root"))
          return child.emitOpError(
              "RangeSlider endpoints require distinct writable properties");
        intervalTarget = read;
      }
    }
  }
  if (auto link = dyn_cast<ControlLinkOp>(child);
      link && isViewportOffset(kind, link.getName())) {
    if (!viewportOffsets.insert(link.getName()).second)
      return child.emitOpError("duplicate viewport offset");
    if (auto read = link.getInput().getDefiningOp<ReadOp>()) {
      if (viewportTarget && viewportTarget.getValue() == read.getValue() &&
          viewportTarget.getOwner().value_or("root") ==
              read.getOwner().value_or("root"))
        return child.emitOpError(
            "viewport axes require distinct writable properties");
      viewportTarget = read;
    }
  }
  if (kind == ItemKind::Calendar || kind == ItemKind::MonthGrid)
    if (auto link = dyn_cast<ControlLinkOp>(child))
      if (auto read = link.getInput().getDefiningOp<ReadOp>()) {
        if (calendarTarget && calendarTarget.getValue() == read.getValue() &&
            calendarTarget.getOwner().value_or("root") ==
                read.getOwner().value_or("root"))
          return child.emitOpError("Calendar date and display-month require "
                                   "distinct writable properties");
        calendarTarget = read;
      }
  if (kind == ItemKind::TextEdit || kind == ItemKind::TextArea)
    if (auto bind = dyn_cast<BindOp>(child);
        bind && bind.getName() == "wrap" &&
        !isa<TextWrapType>(bind.getInput().getType()))
      return child.emitOpError("wrap requires a TextWrap value");

  return success();
}

LogicalResult ElementVerifier::verifyMemberRules(Operation &child) {
  if (textCell) {
    if (!isa<BindOp, RowLinkOp, AnimateOp, StateSelectOp, StateSetOp,
             StateTimingOp, ShowIfOp, EndOp>(child) &&
        !isExpression(child))
      return child.emitOpError("invalid cell member");
    if (isa<RowLinkOp>(child))
      ++cellTextBindings;
  }
  if (kind == ItemKind::TableColumn && !isa<BindOp, EndOp>(child) &&
      !isExpression(child))
    return child.emitOpError("TableColumn only supports property bindings");
  if (kind == ItemKind::SplitView && isa<RepeatOp>(child))
    return child.emitOpError("SplitView cannot be a repeated template");
  if (kind == ItemKind::Tooltip && isa<RepeatOp>(child))
    return child.emitOpError("Tooltip cannot be a repeated child");
  if (kind == ItemKind::PopupWindow && isa<RepeatOp>(child))
    return child.emitOpError("PopupWindow cannot be a repeated template");
  if (pageSlot && isa<RepeatOp>(child))
    return child.emitOpError() << kind << " cannot be repeated";
  if (isVirtualView(kind) && isa<RepeatOp>(child))
    return child.emitOpError("virtual views cannot be repeated templates");
  if (kind == ItemKind::SwipeView && isa<RepeatOp>(child))
    return child.emitOpError("SwipeView cannot be a repeated template");
  if (kind == ItemKind::SwipeDelegate && isa<RepeatOp>(child))
    return child.emitOpError("SwipeDelegate cannot be a repeated template");
  if (kind == ItemKind::StackView && isa<RepeatOp>(child))
    return child.emitOpError("StackView cannot be a repeated template");
  if (usesListTemplate(kind) && isa<ElementOp, InstanceOp>(child)) {
    auto &body = child.getRegion(0);
    if (body.empty() || body.front().getOps<RepeatOp>().empty())
      return child.emitOpError() << kind << " requires a repeated element";
    ++listChildren;
  }
  if ((kind == ItemKind::Loader || kind == ItemKind::Loader3D) &&
      isa<ElementOp, InstanceOp>(child)) {
    auto instance = dyn_cast<InstanceOp>(child);
    if (!instance || instance.getBody().empty() ||
        instance.getBody().front().getOps<RepeatOp>().empty())
      return child.emitOpError(
          "Loader requires a repeated component candidate");
  }
  if (kind == ItemKind::StackLayout && isa<ElementOp, InstanceOp>(child)) {
    auto item = dyn_cast<ElementOp>(child);
    auto repeatedItem = !child.getRegion(0).front().getOps<RepeatOp>().empty();
    if ((hasNavigationValue(ownerOp) || repeatedItem) &&
        (!item || item.getItemKind() != ItemKind::StackItem))
      return child.emitOpError("StackLayout requires StackItem children for "
                               "repetition or current-value");
    ++options;
    repeated |= repeatedItem;
  }
  if (childKind != ItemKind::Invalid && isa<ElementOp, InstanceOp>(child)) {
    auto element = dyn_cast<ElementOp>(child);
    if (!element || element.getItemKind() != childKind)
      return child.emitOpError("requires a ") << childKind << " child";
    if (kind == ItemKind::StackView && element.getId().empty())
      return child.emitOpError("StackPage requires a route ID");
    ++options;
    if (!element.getBody().empty() &&
        !element.getBody().front().getOps<RepeatOp>().empty())
      repeated = true;
  }
  if ((kind == ItemKind::StackPage && isa<ShowIfOp, RepeatOp>(child)) ||
      ((kind == ItemKind::SwipePage || kind == ItemKind::Tab) &&
       isa<ShowIfOp>(child)) ||
      (((kind == ItemKind::RadioButton && !attachedRadio &&
         parentKind != ItemKind::RadioGroup) ||
        kind == ItemKind::TabButton) &&
       isa<ShowIfOp>(child)))
    return child.emitOpError("selection options must be static");
  if ((kind == ItemKind::RadioButton || kind == ItemKind::TabButton) &&
      isa<ElementOp, InstanceOp>(child)) {
    auto element = dyn_cast<ElementOp>(child);
    if (!element || !acceptsPart(kind, element.getItemKind()))
      return child.emitOpError() << kind << " cannot contain child elements";
  }
  if (isa<PropertyOp, CallbackOp>(child) &&
      (root || ownerOp.getKey().value_or(ownerOp.getId()).empty()))
    return child.emitOpError("requires a keyed non-root element");
  if (kind == ItemKind::HoverHandler && isa<RepeatOp>(child))
    return child.emitOpError(
        "repeated hover handlers require a component delegate");
  if (kind == ItemKind::ScaleRotateGestureHandler ||
      kind == ItemKind::SwipeGestureHandler) {
    if (isa<RepeatOp>(child))
      return child.emitOpError(
          "repeated gesture handlers require a component delegate");
    if (auto bind = dyn_cast<BindOp>(child)) {
      auto name = bind.getName();
      if (kind == ItemKind::SwipeGestureHandler
              ? swipeType(ownerOp.getContext(), name)
              : scaleRotateType(ownerOp.getContext(), name))
        return bind.emitOpError("gesture metrics are read-only");
      if ((name == "enabled" || name.starts_with("handle-swipe-")) &&
          !isa<BoolType>(bind.getInput().getType()))
        return bind.emitOpError("gesture options require a boolean");
    }
  }
  if (scrollControl) {
    if (auto bind = dyn_cast<BindOp>(child)) {
      auto type = bind.getInput().getType();
      auto name = bind.getName();
      if (isScrollThumbMetric(name) || isScrollStateMetric(kind, name))
        return bind.emitOpError("scroll control metrics are read-only");
      const bool standaloneProperty = name == "position" || name == "size";
      if (name == "target" || (attachedScroll && standaloneProperty))
        return bind.emitOpError("invalid property for the scroll control mode");
      if ((name == "orientation" && !isa<OrientationType>(type)) ||
          (name == "policy" && !isa<ScrollBarPolicyType>(type)) ||
          ((standaloneProperty || name == "minimum-size") &&
           !isa<FloatType>(type)) ||
          (name == "interactive" &&
           (kind != ItemKind::ScrollBar || !isa<BoolType>(type))) ||
          (name == "step-size" &&
           (kind != ItemKind::ScrollBar || !isa<FloatType>(type))) ||
          (name == "snap-mode" &&
           (kind != ItemKind::ScrollBar || !isa<ScrollSnapModeType>(type))))
        return bind.emitOpError("has an invalid scroll control property type");
    }
    auto part = dyn_cast<ElementOp>(child);
    if ((part && !acceptsPart(kind, part.getItemKind())) ||
        isa<InstanceOp, RepeatOp>(child) ||
        ((attachedScroll || kind == ItemKind::ScrollIndicator) &&
         isa<HandlerOp, ControlLinkOp>(child)))
      return child.emitOpError("is invalid on a scroll control");
  }
  if (!isa<BindOp, ActionRefOp, RadioGroupRefOp, CheckGroupRefOp,
           ScrollTargetOp, SplitFillOp, AnimateOp, ShowIfOp, RepeatOp,
           ControlLinkOp, RowLinkOp, HandlerOp, CallbackOp, ElementOp,
           InstanceOp, PropertyOp, StateSelectOp, StateSetOp, StateTimingOp,
           FocusTargetOp, EndOp>(child) &&
      !isExpression(child))
    return child.emitOpError("is not valid in an element body");
  if (auto name = child.getAttrOfType<StringAttr>("name")) {
    if (isa<BindOp, ControlLinkOp, RowLinkOp>(child) &&
        !visualBindings.insert(name.getValue()).second)
      return child.emitOpError("duplicate visual binding ") << name.getValue();
    if (isa<HandlerOp>(child) && !eventHandlers.insert(name.getValue()).second)
      return child.emitOpError("duplicate event handler ") << name.getValue();
  }

  return success();
}

LogicalResult ElementVerifier::verifyMembers() {
  for (Operation &child : body) {
    if (kind == ItemKind::SystemTrayIcon) {
      if (isa<ElementOp, InstanceOp>(child)) {
        auto element = dyn_cast<ElementOp>(child);
        if (!element || (element.getItemKind() != ItemKind::Menu &&
                         element.getItemKind() != ItemKind::Action))
          return child.emitOpError("SystemTrayIcon accepts one optional static "
                                   "Menu and named Actions");
        if (element.getItemKind() == ItemKind::Menu &&
            !element.getBody().empty() &&
            (!element.getBody().front().getOps<ShowIfOp>().empty() ||
             !element.getBody().front().getOps<RepeatOp>().empty()))
          return child.emitOpError("SystemTrayIcon requires a static Menu");
      }
      if (auto bind = dyn_cast<BindOp>(child)) {
        auto name = bind.getName();
        auto type = bind.getInput().getType();
        if (!((name == "icon" && isa<ImageType>(type)) ||
              ((name == "title" || name == "tooltip") &&
               isa<StringType>(type)) ||
              ((name == "visible" || name == "icon-template") &&
               isa<BoolType>(type))))
          return child.emitOpError("invalid SystemTrayIcon property or type");
      }
    }
    if (auto animation = dyn_cast<AnimateOp>(child)) {
      if (root && isWindow(kind))
        return child.emitOpError(
            "animate a visual child instead of the Window");
      if (animation.getName().empty() ||
          !animations.insert(animation.getName()).second)
        return child.emitOpError(
            "animation requires a nonempty, unique property name");
    }
    if (kind == ItemKind::CheckBox &&
        isa<BindOp, ControlLinkOp, RowLinkOp>(child))
      if (auto attr = child.getAttrOfType<StringAttr>("name")) {
        auto name = attr.getValue();
        checkboxBoolean |= name == "checked";
        checkboxState |= name == "check-state" || name == "tristate";
        if (checkboxBoolean && checkboxState)
          return child.emitOpError(
              "CheckBox accepts checked or check-state/tristate");
      }
    if (auto element = dyn_cast<ElementOp>(child);
        element && (element.getItemKind() == ItemKind::Action ||
                    element.getItemKind() == ItemKind::ActionGroup ||
                    element.getItemKind() == ItemKind::ButtonGroup ||
                    element.getItemKind() == ItemKind::Timer ||
                    element.getItemKind() == ItemKind::FrameAnimation ||
                    element.getItemKind() == ItemKind::GameClock ||
                    element.getItemKind() == ItemKind::SoundEffect ||
                    isNativeDialog(element.getItemKind())))
      continue;
    if (linkedAction &&
        (isa<ControlLinkOp>(child) ||
         (isa<HandlerOp>(child) &&
          !llvm::StringSwitch<bool>(cast<HandlerOp>(child).getName())
               .Cases({"press-and-hold", "double-clicked", "pressed",
                       "released", "canceled"},
                      true)
               .Default(false))))
      return child.emitOpError(
          "activation and checked state belong to the linked Action");
    if (auto slot = dyn_cast<ElementOp>(child);
        slot &&
        ((slot.getItemKind() == ItemKind::EmptyState && isVirtualView(kind)) ||
         (slot.getItemKind() == ItemKind::SectionHeader &&
          (kind == ItemKind::ListView || kind == ItemKind::StandardListView)) ||
         (isTableView(kind) &&
          (slot.getItemKind() == ItemKind::SelectionStartHandle ||
           slot.getItemKind() == ItemKind::SelectionEndHandle))))
      continue;
    if (failed(verifyChildrenAndLinks(child)))
      return failure();

    if (auto bind = dyn_cast<BindOp>(child)) {
      if (failed(verifySpatialInput(bind)))
        return failure();
      if (failed(verifySceneNodes(bind)))
        return failure();
      if (failed(verifySceneView(bind)))
        return failure();
      if (failed(verifyEditors(bind)))
        return failure();
      if (failed(verifyIndicatorsAndText(bind)))
        return failure();
      if (failed(verifyLayoutAndControls(bind)))
        return failure();
      if (failed(verifyActionsAndViews(bind)))
        return failure();
      if (failed(verifyListAndStack(bind)))
        return failure();
      if (failed(verifyCalendarAndRange(bind)))
        return failure();
      if (failed(verifyPanelsAndTables(bind)))
        return failure();
    }
    if (kind == ItemKind::ComboBox)
      if (auto link = dyn_cast<ControlLinkOp>(child);
          link &&
          (link.getName() == "edit-text" || link.getName() == "current-value"))
        if (auto read = link.getInput().getDefiningOp<ReadOp>()) {
          if (comboTextTarget &&
              comboTextTarget.getValue() == read.getValue() &&
              comboTextTarget.getOwner().value_or("root") ==
                  read.getOwner().value_or("root"))
            return child.emitOpError("ComboBox edit-text and current-value "
                                     "require distinct writable properties");
          comboTextTarget = read;
        }
    if (failed(verifyMemberRules(child)))
      return failure();
  }

  return success();
}

LogicalResult ElementVerifier::verifyCounts() {
  if (repeated && options != 1 && kind != ItemKind::RadioGroup)
    return ownerOp.emitOpError()
           << "a repeated " << childKind << " must be the only option";
  if (usesListTemplate(kind) && listChildren != 1)
    return ownerOp.emitOpError() << kind << " requires exactly one for element";
  if (isSelectionList(kind)) {
    if (visualBindings.contains("row-key-field") &&
        visualBindings.contains("current-index"))
      return ownerOp.emitOpError(
          "current-index cannot be bound when row-key-field is present");
    if (visualBindings.contains("current-key") &&
        !visualBindings.contains("row-key-field"))
      return ownerOp.emitOpError("current-key requires row-key-field");
  }
  if (tree && listChildren != 1)
    return ownerOp.emitOpError(
        "TreeView requires exactly one repeated TreeRow");
  if (kind == ItemKind::StackView && options == 0)
    return ownerOp.emitOpError(
        "StackView requires at least one named StackPage");
  if (kind == ItemKind::SwipeDelegate &&
      (swipeSlots.size() < 2 || !swipeSlots.contains(ItemKind::SwipeContent)))
    return ownerOp.emitOpError(
        "SwipeDelegate requires SwipeContent and at least one action slot");
  if (standardTable && (columns == 0 || tableModels != 1))
    return ownerOp.emitOpError("StandardTableView requires one record model "
                               "and at least one TableColumn");
  if (kind == ItemKind::TableColumn &&
      parentKind == ItemKind::StandardTableView && columnFields != 1)
    return ownerOp.emitOpError(
        "StandardTableView column requires exactly one field");
  if (kind == ItemKind::TableView && (columns == 0 || cells != columns))
    return ownerOp.emitOpError(
        "TableView requires columns and one cell per column in "
        "the repeated TableRow");
  if (kind == ItemKind::ContextMenuArea && contextMenus != 1)
    return ownerOp.emitOpError("ContextMenuArea requires one direct Menu");
  if (kind == ItemKind::SystemTrayIcon && contextMenus > 1)
    return ownerOp.emitOpError("SystemTrayIcon accepts at most one Menu");
  if (tooltips > 1)
    return ownerOp.emitOpError("an element can contain at most one Tooltip");
  if (tooltipChildren > 1 || (tooltipChildren == 1 && tooltipText))
    return ownerOp.emitOpError(
        "Tooltip requires text or a single content child");
  if (cellTextBindings > 1)
    return ownerOp.emitOpError("requires a single cell text binding");
  return success();
}
} // namespace xrack::dialect
