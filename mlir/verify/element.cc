#include "llvm/ADT/DenseSet.h"
#include "llvm/ADT/STLExtras.h"
#include "llvm/ADT/StringSet.h"
#include "llvm/ADT/StringSwitch.h"
#include "llvm/ADT/Twine.h"
#include "llvm/Support/JSON.h"
#include "mlir/IR/Builders.h"
#include "mlir/IR/OpImplementation.h"
#include "mlir/verify/controls.h"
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
  if (auto storage = getToggleStorage(); storage && (!isPushButton(kind) || *storage != "true"))
    return emitOpError("toggle storage must be true on a push button");
  auto parent = dyn_cast<ElementOp>((*this)->getParentOp());
  auto parentKind = parent ? parent.getItemKind() : ItemKind::Invalid;
  const bool spatialVisual =
      kind == ItemKind::Node3D || kind == ItemKind::Model3D || kind == ItemKind::Item2D ||
      kind == ItemKind::Camera3D || kind == ItemKind::Light3D ||
      kind == ItemKind::ReflectionProbe3D || kind == ItemKind::ParticleSystem3D ||
      kind == ItemKind::FogVolume3D || kind == ItemKind::SectionPlane3D ||
      kind == ItemKind::Path3D || kind == ItemKind::PathFollower3D ||
      kind == ItemKind::Decal3D || kind == ItemKind::PlanarReflection3D;
  if ((kind == ItemKind::RigidBody3D || kind == ItemKind::PhysicsJoint3D ||
       kind == ItemKind::CharacterController3D || kind == ItemKind::Trigger3D) &&
      parentKind != ItemKind::SceneView3D)
    return emitOpError("declarative bodies and joints require a SceneView3D parent");
  if (kind == ItemKind::CollisionShape3D && parentKind != ItemKind::Node3D &&
      parentKind != ItemKind::Model3D && parentKind != ItemKind::RigidBody3D &&
      parentKind != ItemKind::Trigger3D)
    return emitOpError("CollisionShape3D requires a Node3D, Model3D, RigidBody3D or Trigger3D parent");
  if ((kind == ItemKind::ParticleEmitter3D || kind == ItemKind::ParticleAffector3D) &&
      parent && parentKind != ItemKind::ParticleSystem3D)
    return emitOpError("particle emitters and affectors require a ParticleSystem3D parent");
  auto &body = getBody().front();
  if (kind == ItemKind::StackLayout && !isStaticViewport(*this))
    return emitOpError("StackLayout in a repeated scope requires a component delegate");
  auto partParents = [](ItemKind part) {
    return ([&]() -> llvm::StringRef {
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
    })();
  };
  auto acceptsPart = [](ItemKind control, ItemKind part) {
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
      return part == ItemKind::ComboContent ||
             part == ItemKind::ComboIndicator ||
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
  };
  if (auto required = partParents(kind);
      !required.empty() &&
      (!acceptsPart(parentKind, kind) || !body.getOps<RepeatOp>().empty() ||
       !body.getOps<ShowIfOp>().empty()))
    return emitOpError() << "requires a static child of " << required;
  if (kind == ItemKind::SelectionStartHandle ||
      kind == ItemKind::SelectionEndHandle) {
    for (auto &child : body) {
      auto name = child.getAttrOfType<StringAttr>("name");
      if (name && isa<BindOp, StateSetOp, AnimateOp>(child) &&
          (name.getValue() == "x" || name.getValue() == "y"))
        return child.emitOpError("selection handle position is assigned by its table");
    }
  }
  if (kind == ItemKind::ScrollTrack || kind == ItemKind::ScrollThumb) {
    for (auto &child : body) {
      auto name = child.getAttrOfType<StringAttr>("name");
      if (name && isa<BindOp, StateSetOp, AnimateOp>(child) &&
          llvm::StringSwitch<bool>(name.getValue())
              .Cases({"x", "y", "width", "height", "min-width", "min-height",
                      "preferred-width", "preferred-height", "max-width", "max-height"}, true)
              .Default(false))
        return child.emitOpError("scroll part bounds are assigned by its parent");
    }
  }
  if ((kind == ItemKind::ComboOption || kind == ItemKind::TumblerOption ||
       kind == ItemKind::PathViewOption) &&
      !staticPropertyOwner(getOperation()))
    return emitOpError() << kind << " in a repeated control requires a component delegate";
  if (kind == ItemKind::ComboPopup) {
    for (auto &child : body) {
      if (auto bind = dyn_cast<BindOp>(child)) {
        auto name = bind.getName();
        auto type = bind.getInput().getType();
        bool valid = llvm::StringSwitch<bool>(name)
            .Cases({"width", "max-height"}, isa<LengthType, PercentType>(type))
            .Cases({"row-height", "padding", "border-width", "border-radius"},
                   isa<LengthType>(type))
            .Cases({"background", "border-color"}, isa<BrushType, ColorType>(type))
            .Case("scroll-indicator", isa<BoolType>(type))
            .Default(false);
        if (!valid)
          return bind.emitOpError("invalid ComboPopup property or type");
      } else if (!isa<EndOp>(child) && !isExpression(child)) {
        return child.emitOpError("ComboPopup accepts only one-way property bindings");
      }
    }
  }
  llvm::DenseSet<ItemKind> parts;
  for (auto child : body.getOps<ElementOp>()) {
    auto part = child.getItemKind();
    if (!partParents(part).empty() && !parts.insert(part).second)
      return emitOpError() << "accepts at most one " << part;
  }
  if (kind == ItemKind::MonthGrid &&
      llvm::count_if(body.getOps<ElementOp>(), [](ElementOp child) {
        return child.getItemKind() == ItemKind::DayCell;
      }) > 1)
    return emitOpError("MonthGrid accepts only one DayCell");
  if (kind == ItemKind::SplitView &&
      llvm::count_if(body.getOps<ElementOp>(), [](ElementOp child) {
        return child.getItemKind() == ItemKind::SplitHandle;
      }) > 1)
    return emitOpError("SplitView accepts only one SplitHandle");
  if (kind == ItemKind::SectionHeader &&
      !llvm::any_of(parent.getBody().front().getOps<BindOp>(), [](BindOp bind) {
        return bind.getName() == "section-field";
      }))
    return emitOpError("SectionHeader requires a list with section-field");
  bool templateRoot =
      kind == ItemKind::DayCell || kind == ItemKind::SplitHandle ||
      kind == ItemKind::TreeDisclosure || kind == ItemKind::SectionHeader ||
      kind == ItemKind::ComboOption || kind == ItemKind::TumblerOption ||
      kind == ItemKind::PathViewOption;
  auto enclosing = enclosingVisualTemplate(*this);
  auto visualTemplate = templateRoot ? kind
                        : enclosing  ? enclosing.getItemKind()
                                     : ItemKind::Invalid;
  if (visualTemplate != ItemKind::Invalid) {
    if ((kind == ItemKind::DayCell && parentKind != ItemKind::MonthGrid) ||
        (kind == ItemKind::SplitHandle && parentKind != ItemKind::SplitView))
      return emitOpError() << kind << " requires a "
                           << (kind == ItemKind::DayCell ? "MonthGrid"
                                                         : "SplitView")
                           << " parent";
    if (!getId().empty())
      return emitOpError() << visualTemplate << " templates are anonymous";
    for (auto &child : body) {
      if (auto element = dyn_cast<ElementOp>(child)) {
        if (llvm::is_contained(
                std::initializer_list<ItemKind>{
                    ItemKind::Rectangle, ItemKind::Text, ItemKind::Label,
                    ItemKind::Image, ItemKind::Sprite2D, ItemKind::Path, ItemKind::StyledText,
                    ItemKind::GridLayout, ItemKind::Row, ItemKind::FlowLayout,
                    ItemKind::FlexboxLayout, ItemKind::VerticalBox,
                    ItemKind::HorizontalBox, ItemKind::VerticalLayout,
                    ItemKind::HorizontalLayout},
                element.getItemKind()))
          continue;
      }
      if (!isa<BindOp, ShowIfOp, EndOp>(child) && !isExpression(child))
        return child.emitOpError() << visualTemplate << " accepts visual elements and read-only bindings";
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
  if (auto delegate = getDelegate()) {
    auto base = llvm::StringSwitch<ItemKind>(*delegate)
                    .Case("ItemDelegate", ItemKind::Button)
                    .Case("CheckDelegate", ItemKind::CheckBox)
                    .Case("RadioDelegate", ItemKind::RadioButton)
                    .Case("SwitchDelegate", ItemKind::Switch)
                    .Default(ItemKind::Invalid);
    if (base != kind)
      return emitOpError("invalid item delegate kind");
  }
  const bool virtualDelegate = isVirtualItemDelegate(*this);
  if (virtualDelegate) {
    auto invalidPart = [&](ElementOp part) {
      return !isVirtualSwitchPart(kind, part);
    };
    if (!getId().empty() || llvm::any_of(body.getOps<ElementOp>(), invalidPart) ||
        !body.getOps<InstanceOp>().empty() || !body.getOps<PropertyOp>().empty() ||
        !body.getOps<CallbackOp>().empty())
      return emitOpError("virtual item delegates require an anonymous template with only supported visual parts");
  }
  if (virtualDelegate &&
      (kind == ItemKind::CheckBox || kind == ItemKind::Switch) &&
      !llvm::hasSingleElement(body.getOps<RowLinkOp>()))
    return emitOpError("virtual toggle delegates require one writable row field");
  if (kind == ItemKind::ActionGroup) {
    if (!parent || !isa<ComponentOp>(parent->getParentOp()) || getId().empty())
      return emitOpError("ActionGroup requires a named declaration at the component root");
    llvm::StringSet<> bindings;
    bool handled = false;
    for (auto &child : body) {
      if (isa<BindOp, ControlLinkOp>(child)) {
        auto name = child.getAttrOfType<StringAttr>("name").getValue();
        auto input = child.getOperand(0);
        if (!bindings.insert(name).second)
          return child.emitOpError("duplicate ActionGroup binding");
        if (name == "current-value" && isa<StringType>(input.getType()) &&
            !nonExclusiveGroup(*this))
          continue;
        if (isa<BindOp>(child) && isa<BoolType>(input.getType()) &&
            (name == "enabled" || (name == "exclusive" && input.getDefiningOp<LiteralOp>())))
          continue;
        return child.emitOpError("invalid ActionGroup property or type");
      }
      if (auto action = dyn_cast<ElementOp>(child);
          action && action.getItemKind() == ItemKind::Action)
        continue;
      if (auto handler = dyn_cast<HandlerOp>(child); handler && handler.getName() == "activated" && !handled) {
        handled = true;
        continue;
      }
      if (!isa<EndOp>(child) && !isExpression(child))
        return child.emitOpError("ActionGroup only accepts bindings, Actions and activated(value)");
    }
    return success();
  }
  if (kind == ItemKind::ButtonGroup) {
    if (!parent || !isa<ComponentOp>(parent->getParentOp()) || getId().empty())
      return emitOpError("ButtonGroup requires a named declaration at the component root");
    llvm::StringSet<> bindings;
    const bool nonExclusive = nonExclusiveButtonGroup(*this);
    for (Operation &child : body) {
      if (isa<BindOp, ControlLinkOp>(child)) {
        auto name = child.getAttrOfType<StringAttr>("name").getValue();
        auto type = child.getOperand(0).getType();
        if (!bindings.insert(name).second ||
            !((name == "current-index" && isa<IntType>(type)) ||
              ((name == "current-value" || name == "accessible-name") && isa<StringType>(type)) ||
              ((name == "enabled" || name == "exclusive") && isa<BoolType>(type))))
          return child.emitOpError("incorrect ButtonGroup property or type");
        if (name == "exclusive" && (!isa<BindOp>(child) || !child.getOperand(0).getDefiningOp<LiteralOp>()))
          return child.emitOpError("ButtonGroup exclusive requires a literal bool");
        if (nonExclusive && (name == "current-index" || name == "current-value"))
          return child.emitOpError("selection properties require an exclusive ButtonGroup");
      } else if (nonExclusive && isa<HandlerOp>(child)) {
        return child.emitOpError("selected requires an exclusive ButtonGroup");
      } else if (!isa<HandlerOp, EndOp>(child) && !isExpression(child)) {
        return child.emitOpError("ButtonGroup only accepts property bindings and selected(value)");
      }
    }
    if (bindings.contains("current-index") && bindings.contains("current-value"))
      return emitOpError("ButtonGroup accepts either current-index or current-value");
    return success();
  }
  if ((kind == ItemKind::AnimatedImage || kind == ItemKind::MediaPlayer) &&
      !isStaticViewport(*this))
    return emitOpError() << kind << " in a repetition requires a component delegate";
  if (kind == ItemKind::SecondaryWindow) {
    if (!isWindow(parentKind) || !isa<ComponentOp>(parent->getParentOp()) || getId().empty())
      return emitOpError("SecondaryWindow requires a named declaration at the root Window");
    if (!llvm::hasSingleElement(body.getOps<InstanceOp>()))
      return emitOpError("SecondaryWindow requires one Window component instance");
    bool visible = false;
    for (Operation &child : body) {
      if (auto bind = dyn_cast<BindOp>(child)) {
        if (std::exchange(visible, true) || bind.getName() != "visible" ||
            !isa<BoolType>(bind.getInput().getType()))
          return child.emitOpError("SecondaryWindow requires a single boolean visibility binding");
      } else if (auto link = dyn_cast<ControlLinkOp>(child)) {
        if (std::exchange(visible, true) || link.getName() != "visible")
          return child.emitOpError("SecondaryWindow requires a single visibility link");
      } else if (!isa<InstanceOp, EndOp>(child) && !isExpression(child)) {
        return child.emitOpError("SecondaryWindow only accepts visibility and a Window instance");
      }
    }
    return success();
  }
  if (kind == ItemKind::Loader3D && getId().empty())
    return emitOpError("Loader3D requires a named declaration");
  if (kind == ItemKind::Repeater3D) {
    auto instances = body.getOps<InstanceOp>();
    if (!llvm::hasSingleElement(instances) || getId().empty())
      return emitOpError("Repeater3D requires a named element with one delegate");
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
        return property.emitOpError("delegate-model-access requires one string binding");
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
      auto *index = args && args->size() == 2 ? (*args)[0].getAsObject() : nullptr;
      auto *item = args && args->size() == 2 ? (*args)[1].getAsObject() : nullptr;
      if (!index || index->getString("ty") != "int" ||
          !item || item->getString("ty") != handle)
        return handler.emitOpError("expected the index and typed delegate handle");
    }
  }
  if (kind == ItemKind::MeshLoader3D) {
    if (!parent || !isa<ComponentOp>(parent->getParentOp()) || getId().empty())
      return emitOpError("MeshLoader3D requires a named static declaration at the component root");
    llvm::StringSet<> properties;
    for (Operation &child : body) {
      if (auto bind = dyn_cast<BindOp>(child)) {
        auto name = bind.getName();
        auto type = bind.getInput().getType();
        if (!((name == "source" && isa<StringType>(type)) ||
              (name == "revision" && isa<IntType>(type)) ||
              (name == "instance-table" && isa<InstanceTable3DType>(type)) ||
              ((name == "active" || name == "auto-lod" || name == "lightmap-uv") &&
               isa<BoolType>(type))))
          return child.emitOpError("incorrect MeshLoader3D property or type");
        if (!properties.insert(name).second)
          return child.emitOpError("duplicate MeshLoader3D binding");
      } else if (auto property = dyn_cast<PropertyOp>(child)) {
        auto name = property.getName();
        auto type = sceneMountPropertyType(name, getContext());
        if (!type || type != property.getInitial().getType() ||
            property.getVisibility() != "out" || !properties.insert(name).second)
          return child.emitOpError("MeshLoader3D placement requires one binding of the declared type");
      } else if (!isa<EndOp>(child) && !isExpression(child)) {
        return child.emitOpError("MeshLoader3D only accepts one-way bindings");
      }
    }
    return success();
  }
  if (isNativeDialog(kind)) {
    if (!parent || !isa<ComponentOp>(parent->getParentOp()) || getId().empty())
      return emitOpError() << kind << " requires a named static declaration at the component root";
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
                      ((name == "directory" || name == "file-name" || name == "export-source") &&
                       isa<StringType>(type)) ||
                      (name == "name-filters" && isa<StringListType>(type))
                : (name == "buttons" && isa<MessageButtonsType>(type)) ||
                      (name == "level" && isa<MessageLevelType>(type)) ||
                      ((name == "text" || name == "informative-text") &&
                       isa<StringType>(type));
        if (!common && !specific)
          return child.emitOpError() << "incorrect " << kind << " property or type";
        if (!properties.insert(name).second)
          return child.emitOpError() << "duplicate " << kind << " binding";
      } else if (auto handler = dyn_cast<HandlerOp>(child)) {
        if (!handlers.insert(handler.getName()).second)
          return child.emitOpError() << "duplicate " << kind << " result handler";
      } else if (!isa<EndOp>(child) && !isExpression(child)) {
        return child.emitOpError() << kind << " only accepts bindings and result handlers";
      }
    }
    return success();
  }
  if (kind == ItemKind::SoundEffect) {
    if (!parent || !isa<ComponentOp>(parent->getParentOp()) || getId().empty())
      return emitOpError("SoundEffect requires a named static declaration at the component root");
    llvm::StringSet<> properties;
    for (Operation &child : body) {
      if (auto bind = dyn_cast<BindOp>(child)) {
        auto name = bind.getName();
        auto type = bind.getInput().getType();
        if (!(((name == "source" || name == "distance-model" ||
                 name == "spatial-mode") && isa<StringType>(type)) ||
              ((name == "position-2d" || name == "listener-position-2d") &&
               isa<Point2DType>(type)) ||
              ((name == "listener-right-2d" || name == "emitter-forward-2d") &&
               isa<Vector2DType>(type)) ||
              ((name == "reference-distance-2d" || name == "distance-cutoff-2d") &&
               isa<LengthType>(type)) ||
              ((name == "volume" || name == "reference-distance" ||
                name == "distance-cutoff" || name == "manual-attenuation" ||
                name == "directivity" || name == "directivity-order" ||
                name == "occlusion-attenuation" || name == "low-pass-cutoff") &&
               isa<FloatType>(type)) ||
              ((name == "muted" || name == "spatial") && isa<BoolType>(type)) ||
              (name == "loops" && isa<IntType>(type)) ||
              ((name == "position" || name == "listener-position") && isa<Point3DType>(type)) ||
              ((name == "listener-right" || name == "emitter-forward") && isa<Vector3DType>(type))))
          return child.emitOpError("incorrect SoundEffect property or type");
        if (!properties.insert(name).second)
          return child.emitOpError("duplicate SoundEffect property");
      } else if (!isa<EndOp>(child) && !isExpression(child)) {
        return child.emitOpError("SoundEffect only accepts one-way property bindings");
      }
    }
    return success();
  }
  if (kind == ItemKind::Timer || kind == ItemKind::FrameAnimation ||
      kind == ItemKind::GameClock) {
    if (!parent || !isa<ComponentOp>(parent->getParentOp()) || getId().empty())
      return emitOpError() << kind << " requires a named static declaration at the component root";
    llvm::StringSet<> properties;
    bool handled = false;
    for (Operation &child : body) {
      if (auto bind = dyn_cast<BindOp>(child)) {
        auto name = bind.getName();
        auto type = bind.getInput().getType();
        const bool common = name == "running" && isa<BoolType>(type);
        const bool timed =
            kind == ItemKind::Timer &&
            ((name == "interval" && isa<IntType>(type)) ||
             ((name == "repeat" || name == "triggered-on-start") &&
              isa<BoolType>(type)));
        const bool offscreen = kind == ItemKind::FrameAnimation &&
                               name == "canvas-offscreen" && isa<BoolType>(type);
        const bool fixed = kind == ItemKind::GameClock &&
                           (((name == "steps-per-second" || name == "max-steps-per-frame" || name == "initial-tick") &&
                             isa<IntType>(type)) ||
                            (name == "time-scale" && isa<FloatType>(type)));
        if (!common && !timed && !offscreen && !fixed)
          return child.emitOpError("incorrect property type or name for ") << kind;
        if (!properties.insert(name).second)
          return child.emitOpError("duplicate property for ") << kind;
      } else if (auto link = dyn_cast<ControlLinkOp>(child)) {
        if (link.getName() != "running" || !properties.insert("running").second)
          return child.emitOpError() << kind << " requires a single running binding";
      } else if (auto handler = dyn_cast<HandlerOp>(child)) {
        const llvm::StringRef event = kind == ItemKind::GameClock ? "step" : "triggered";
        if (handler.getName() != event || handled)
          return child.emitOpError() << kind << " accepts one " << event << " handler";
        handled = true;
      } else if (!isa<EndOp>(child) && !isExpression(child)) {
        return child.emitOpError() << kind << " only accepts property bindings and triggered handlers";
      }
    }
    return success();
  }
  if (kind == ItemKind::Action) {
    const bool inlineAction = parentKind == ItemKind::ActionGroup;
    if (!parent || (!inlineAction && !isa<ComponentOp>(parent->getParentOp())) || getId().empty())
      return emitOpError(
          "Action requires a named declaration at the component root or in an ActionGroup");
    auto groupRefs = body.getOps<ActionGroupRefOp>();
    if ((!groupRefs.empty() && !llvm::hasSingleElement(groupRefs)) ||
        (inlineAction && (groupRefs.empty() ||
         (*groupRefs.begin()).getGroup() != parent.getKey().value_or(parent.getId()))))
      return emitOpError("Action requires a single ActionGroup membership");
    llvm::StringSet<> properties;
    bool handled = false;
    for (Operation &child : body) {
      if (auto bind = dyn_cast<BindOp>(child)) {
        auto name = bind.getName();
        auto type = bind.getInput().getType();
        if (!((name == "text" || name == "shortcut") &&
              isa<StringType>(type)) &&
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
  auto refs = body.getOps<ActionRefOp>();
  const bool linkedAction = !refs.empty();
  if (linkedAction && ((!isPushButton(kind) && kind != ItemKind::MenuItem &&
                        kind != ItemKind::Shortcut) ||
                       !llvm::hasSingleElement(refs)))
    return emitOpError(
        "requires one Action reference on a push button, MenuItem or Shortcut");
  if (linkedAction && !virtualDelegate)
    for (auto ancestor = *this; ancestor;
         ancestor = ancestor->getParentOfType<ElementOp>())
      if (!ancestor.getBody().empty() &&
          !ancestor.getBody().front().getOps<RepeatOp>().empty())
        return emitOpError(
            "Action presentations require a stable element path");

  if (kind == ItemKind::Shortcut) {
    llvm::StringSet<> bindings;
    for (Operation &child : body) {
      if (auto bind = dyn_cast<BindOp>(child)) {
        auto name = bind.getName();
        auto type = bind.getInput().getType();
        if (!((name == "sequence" && isa<StringType>(type)) ||
              (name == "sequences" && isa<StringListType>(type)) ||
              ((name == "enabled" || name == "visible" || name == "auto-repeat" ||
                name == "focus-within") && isa<BoolType>(type))))
          return child.emitOpError("incorrect Shortcut property or type");
        if (!bindings.insert(name).second)
          return child.emitOpError("duplicate Shortcut binding");
      } else if (!isa<HandlerOp, ActionRefOp, ShowIfOp, EndOp>(child) &&
                 !isExpression(child)) {
        return child.emitOpError("Shortcut only accepts bindings and activation handlers");
      }
    }
    if (bindings.contains("sequence") && bindings.contains("sequences"))
      return emitOpError("Shortcut requires sequence or sequences");
  }
  if (kind == ItemKind::Tooltip && (root || parentKind == ItemKind::Tooltip))
    return emitOpError("Tooltip requires a visual owner");
  if (kind == ItemKind::PopupWindow && root)
    return emitOpError("PopupWindow requires a visual owner");
  if (kind == ItemKind::SystemTrayIcon && !root)
    return emitOpError("SystemTrayIcon requires a top-level component");
  if (kind == ItemKind::ApplicationWindow && !root)
    return emitOpError("ApplicationWindow requires a component root");
  const bool pageSlot =
      kind == ItemKind::PageHeader || kind == ItemKind::PageFooter;
  if (pageSlot && (root || (parentKind != ItemKind::Page &&
                            parentKind != ItemKind::ApplicationWindow)))
    return emitOpError() << kind << " requires a direct Page parent or ApplicationWindow parent";
  if (isSwipeSlot(kind) && parentKind != ItemKind::SwipeDelegate)
    return emitOpError("swipe slots require a direct SwipeDelegate parent");
  if (forbiddenInTooltip(kind))
    for (auto ancestor = parent; ancestor;
         ancestor = ancestor->getParentOfType<ElementOp>())
      if (ancestor.getItemKind() == ItemKind::Tooltip)
        return emitOpError("Tooltip content cannot be a popup or virtual view");
  if ((kind == ItemKind::Menu && parentKind != ItemKind::MenuBar &&
       parentKind != ItemKind::Menu &&
       parentKind != ItemKind::ContextMenuArea &&
       parentKind != ItemKind::SystemTrayIcon) ||
      ((kind == ItemKind::MenuItem || kind == ItemKind::MenuSeparator) &&
       parentKind != ItemKind::Menu))
    return emitOpError("requires a menu container");
  const bool table = isTableView(kind);
  const bool standardTable = kind == ItemKind::StandardTableView;
  const bool tree = kind == ItemKind::TreeView;
  const bool interval = kind == ItemKind::RangeSlider;
  const bool textCell =
      kind == ItemKind::TableCell || kind == ItemKind::TreeCell;
  if (kind == ItemKind::TreeRow &&
      (parentKind != ItemKind::TreeView || !validTreeRoles(*this)))
    return emitOpError("TreeRow requires integer key and parent-key fields of "
                       "a repeated record model");
  if ((kind == ItemKind::TableRow && parentKind != ItemKind::TableView) ||
      (kind == ItemKind::TableColumn && !isTableView(parentKind)))
    return emitOpError("requires a TableView parent");
  if (kind == ItemKind::TableCell && parentKind != ItemKind::TableRow)
    return emitOpError("requires a TableRow parent");
  if (kind == ItemKind::TreeCell || isTypedRowEditor(kind)) {
    auto row = enclosingTreeRow(*this);
    if ((kind == ItemKind::TreeCell && !row) ||
        (row && !hasStaticEditorPath(*this, row)))
      return emitOpError("requires a stable child path within a TreeRow");
    if (isTypedRowEditor(kind) && (parentKind == ItemKind::TableRow || row) &&
        !llvm::hasSingleElement(getBody().front().getOps<RowLinkOp>()))
      return emitOpError(
          row ? "tree editors require exactly one writable field link"
              : "table editors require exactly one writable field link");
  }
  if (isVirtualView(kind) || kind == ItemKind::SwipeView ||
      kind == ItemKind::StackView) {
    for (auto ancestor = parent; ancestor;
         ancestor = ancestor->getParentOfType<ElementOp>()) {
      if (!ancestor.getBody().empty() &&
          !ancestor.getBody().front().getOps<RepeatOp>().empty())
        return emitOpError()
               << (isVirtualView(kind) ? llvm::StringRef("virtual views")
                                       : stringifyItemKind(kind))
               << " cannot be inside a repeated template";
    }
  }
  auto groupRefs = body.getOps<RadioGroupRefOp>();
  auto checkRefs = body.getOps<CheckGroupRefOp>();
  auto scrollTargets = body.getOps<ScrollTargetOp>();
  const bool scrollControl = isScrollControl(kind);
  const bool attachedScroll = !scrollTargets.empty();
  if (attachedScroll && (!scrollControl || !llvm::hasSingleElement(scrollTargets)))
    return emitOpError("a scroll control accepts a single target viewport");
  const bool pushButton = isPushButton(kind);
  if (!checkRefs.empty() && ((!pushButton && kind != ItemKind::CheckBox &&
                              kind != ItemKind::Switch) ||
                             !llvm::hasSingleElement(checkRefs)))
    return emitOpError("requires a single non-exclusive ButtonGroup on a toggle");
  const bool attachedRadio = !groupRefs.empty();
  if (attachedRadio &&
      ((!pushButton && kind != ItemKind::RadioButton) ||
       parentKind == ItemKind::RadioGroup ||
       !llvm::hasSingleElement(groupRefs) || !checkRefs.empty()))
    return emitOpError("requires a single exclusive ButtonGroup outside RadioGroup");
  if (linkedAction && (attachedRadio || !checkRefs.empty()))
    return emitOpError("an Action presentation cannot also join a ButtonGroup");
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
    return emitOpError("requires a matching selection container");
  ItemKind childKind = kind == ItemKind::RadioGroup  ? ItemKind::RadioButton
                       : kind == ItemKind::TabWidget ? ItemKind::Tab
                       : kind == ItemKind::TabBar    ? ItemKind::TabButton
                       : kind == ItemKind::SwipeView ? ItemKind::SwipePage
                       : kind == ItemKind::StackView ? ItemKind::StackPage
                                                     : ItemKind::Invalid;
  if (hasNavigationValue(*this)) {
    if (!staticPropertyOwner(getOperation()))
      return emitOpError("navigation by value requires a statically addressed group");
    for (Operation &child : body) {
      if (isa<BindOp, ControlLinkOp>(child) &&
          child.getAttrOfType<StringAttr>("name").getValue() == "current-index")
        return child.emitOpError("selection accepts either current-index or current-value");
      if (auto item = dyn_cast<ElementOp>(child);
          item &&
          (item.getItemKind() == childKind ||
           (kind == ItemKind::StackLayout &&
            item.getItemKind() == ItemKind::StackItem)) &&
          !llvm::any_of(item.getBody().front().getOps<BindOp>(),
                        [](BindOp bind) { return bind.getName() == "value"; }))
        return child.emitOpError("requires value when the navigation group selects by current-value");
    }
  }
  if ((kind == ItemKind::TabBar || kind == ItemKind::TabWidget) &&
      llvm::any_of(
          body.getOps<BindOp>(),
          [](BindOp bind) { return bind.getName() == "reorderable"; }) &&
      !writableNavigationModelRead(*this))
    return emitOpError() << "reorderable " << kind
                         << " requires a repeated tab over a writable list property";
  unsigned options = 0;
  bool repeated = false;
  unsigned listChildren = 0;
  unsigned contextMenus = 0;
  unsigned tooltips = 0;
  unsigned tooltipChildren = 0;
  bool tooltipText = false;
  unsigned cellTextBindings = 0;
  unsigned columns = 0;
  unsigned tableModels = 0;
  unsigned columnFields = 0;
  std::optional<unsigned> cells;
  llvm::StringSet<> intervalEndpoints;
  llvm::StringSet<> viewportOffsets;
  llvm::DenseSet<ItemKind> pageSlots;
  llvm::DenseSet<ItemKind> swipeSlots;
  llvm::StringSet<> animations;
  llvm::StringSet<> visualBindings;
  llvm::StringSet<> eventHandlers;
  ReadOp intervalTarget;
  ReadOp comboTextTarget;
  ReadOp calendarTarget;
  ReadOp viewportTarget;
  bool checkboxBoolean = false;
  bool checkboxState = false;
  for (Operation &child : body) {
    if (kind == ItemKind::SystemTrayIcon) {
      if (isa<ElementOp, InstanceOp>(child)) {
        auto element = dyn_cast<ElementOp>(child);
        if (!element || (element.getItemKind() != ItemKind::Menu &&
                         element.getItemKind() != ItemKind::Action))
          return child.emitOpError("SystemTrayIcon accepts one optional static Menu and named Actions");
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
              ((name == "title" || name == "tooltip") && isa<StringType>(type)) ||
              ((name == "visible" || name == "icon-template") && isa<BoolType>(type))))
          return child.emitOpError("invalid SystemTrayIcon property or type");
      }
    }
    if (auto animation = dyn_cast<AnimateOp>(child)) {
      if (root && isWindow(kind))
        return child.emitOpError("animate a visual child instead of the Window");
      if (animation.getName().empty() || !animations.insert(animation.getName()).second)
        return child.emitOpError("animation requires a nonempty, unique property name");
    }
    if (kind == ItemKind::CheckBox &&
        isa<BindOp, ControlLinkOp, RowLinkOp>(child))
      if (auto attr = child.getAttrOfType<StringAttr>("name")) {
        auto name = attr.getValue();
        checkboxBoolean |= name == "checked";
        checkboxState |= name == "check-state" || name == "tristate";
        if (checkboxBoolean && checkboxState)
          return child.emitOpError("CheckBox accepts checked or check-state/tristate");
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
              .Cases({"press-and-hold", "double-clicked", "pressed", "released", "canceled"}, true)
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
    if (isa<ElementOp, InstanceOp>(child)) {
      if (kind == ItemKind::StandardListView)
        return child.emitOpError("StandardListView cannot contain child elements");
      if (kind == ItemKind::SplitView && !child.getRegion(0).empty() &&
          !child.getRegion(0).front().getOps<RepeatOp>().empty())
        return child.emitOpError(
            "SplitView panes require stable child positions");
      auto element = dyn_cast<ElementOp>(child);
      auto childType = element ? element.getItemKind() : ItemKind::Invalid;
      if (kind == ItemKind::SwipeDelegate) {
        if (!isSwipeSlot(childType) || !element.getBody().front().getOps<RepeatOp>().empty() ||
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
        return child.emitOpError("DialogButtonBox requires direct button children without repetition");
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
        } else if (!standardTable && childType == ItemKind::TableRow &&
                   !cells && !element.getBody().empty()) {
          auto &body = element.getBody().front();
          cells = llvm::count_if(body, [](Operation &op) {
            return isa<ElementOp, InstanceOp>(op);
          });
          if (!llvm::hasSingleElement(body.getOps<RepeatOp>()) ||
              !body.getOps<ShowIfOp>().empty())
            return child.emitOpError(
                "TableRow requires one repeat and no condition");
        } else {
          if (standardTable)
            return child.emitOpError("StandardTableView accepts static TableColumn children");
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
          return child.emitOpError("each table column accepts only one clipboard-paste handler");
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
          return child.emitOpError("RangeSlider only accepts handle parts and Tooltip children");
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
          return child.emitOpError("viewport axes require distinct writable properties");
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
    if (auto bind = dyn_cast<BindOp>(child)) {
      auto name = bind.getName();
      auto type = bind.getInput().getType();
      if (kind == ItemKind::Image && name == "texture-input" &&
          !isa<StringType>(type))
        return child.emitOpError("Image texture-input requires a string");
      if (kind == ItemKind::CustomRender &&
          (((name == "renderer" || name == "data" || name == "fragment-shader" ||
             name == "texture-input") && !isa<StringType>(type)) ||
           (name == "revision" && !isa<IntType>(type))))
        return child.emitOpError("CustomRender requires strings for renderer, data, fragment-shader and texture-input, and an integer revision");
      if (kind == ItemKind::CustomRender &&
          ((name == "texture-inputs" && !isa<StringListType>(type)) ||
           (name == "shader-uniforms" && !isa<RecordType>(type))))
        return child.emitOpError("CustomRender texture-inputs requires a string list and shader-uniforms requires a record");
      if ((isWindow(kind) || kind == ItemKind::SceneView3D) &&
          name == "preload-textures" && !isa<RecordListType>(type))
        return child.emitOpError("preload-textures requires a record list");
      if ((isWindow(kind) || kind == ItemKind::SceneView3D) &&
          name == "preload-meshes" && !isa<StringListType>(type))
        return child.emitOpError("preload-meshes requires a string list");
      if ((isWindow(kind) || kind == ItemKind::SceneView3D) &&
          (name == "reflection-faces-per-frame" ||
           name == "reflection-capture-texels-per-frame" ||
           name == "reflection-filter-passes-per-frame" ||
           name == "reflection-filter-texels-per-frame") &&
          !isa<IntType>(type))
        return child.emitOpError("reflection work budgets require integers");
      if ((kind == ItemKind::RigidBody3D || kind == ItemKind::CollisionShape3D ||
           kind == ItemKind::PhysicsJoint3D) &&
          (((name == "body-kind" || name == "joint-kind" || name == "shape" ||
             name == "mesh" || name == "first" || name == "second") && !isa<StringType>(type)) ||
           ((name == "position" || name == "first-anchor" || name == "second-anchor") &&
            !isa<Point3DType>(type)) ||
           ((name == "size" || name == "first-rotation" || name == "second-rotation") &&
            !isa<Vector3DType>(type)) ||
           (name == "orientation" && !isa<Quaternion3DType>(type)) ||
           (name == "visible" && !isa<BoolType>(type)) ||
           ((name == "mass" || name == "friction" || name == "restitution" ||
             name == "min" || name == "max") && !isa<FloatType>(type))))
        return child.emitOpError("invalid declarative physics binding type");
      if (spatialVisual && name == "parent-node" &&
          (parentKind != ItemKind::Model3D || !isa<StringType>(type)))
        return child.emitOpError("parent-node requires a string and a direct Model3D parent");
      if (spatialVisual && name == "look-at" && !isa<StringType>(type))
        return child.emitOpError("look-at requires a string scene path");
      if (spatialVisual && name == "look-at-point" && !isa<Point3DType>(type))
        return child.emitOpError("look-at-point requires a point3d");
      if (spatialVisual && name == "look-at-up" && !isa<Vector3DType>(type))
        return child.emitOpError("look-at-up requires a vector3d");
      if (kind == ItemKind::Item2D &&
          ((name == "billboard-mode" && !isa<StringType>(type)) ||
           (name == "panel-origin" && !isa<Point2DType>(type))))
        return child.emitOpError("invalid Item2D billboard binding type");
      if (kind == ItemKind::Item2D && name == "controller-input" && !isa<BoolType>(type))
        return child.emitOpError("Item2D controller-input requires bool");
      if (kind == ItemKind::Item2D && name == "pickable" && !isa<BoolType>(type))
        return child.emitOpError("Item2D pickable requires bool");
      if ((kind == ItemKind::Node3D || kind == ItemKind::Model3D) &&
          (name == "collidable" || name == "trigger") && !isa<BoolType>(type))
        return child.emitOpError("collidable and trigger require bool");
      if ((kind == ItemKind::Node3D || kind == ItemKind::Model3D) &&
          name == "scene-model" && !isa<SceneModel3DType>(type))
        return child.emitOpError("Node3D and Model3D scene-model require scenemodel3d");
      if (spatialVisual &&
          (((name == "lod-camera" || name == "lod-of") && !isa<StringType>(type)) ||
           (name == "lod-switch" && !isa<BoolType>(type)) ||
           (name == "lod-max-size" && !isa<LengthType>(type)) ||
           ((name == "lod-min-distance" || name == "lod-fade-distance" ||
             name == "lod-bias" || name == "camera-lod-bias") && !isa<FloatType>(type))))
        return child.emitOpError("invalid spatial LOD binding type");
      if (kind == ItemKind::ReflectionProbe3D &&
          name == "capture-sections" && !isa<BoolType>(type))
        return child.emitOpError("ReflectionProbe3D capture-sections requires bool");
      if (kind == ItemKind::Path3D &&
          ((name == "path-points" && !isa<RecordListType>(type)) ||
           ((name == "closed" || name == "debug-view" || name == "sweep-capped" ||
             name == "pickable" || name == "casts-shadow" || name == "receives-shadow") &&
            !isa<BoolType>(type)) ||
           (name == "color" && !isa<ColorType>(type)) ||
           (name == "material" && !isa<RecordType>(type)) ||
           (name == "sweep-width" && !isa<FloatType>(type)) ||
           (name == "sweep-up" && !isa<Vector3DType>(type)) ||
           (name == "sweep-sides" && !isa<IntType>(type)) ||
           ((name == "interpolation" || name == "sweep-profile") && !isa<StringType>(type))))
        return child.emitOpError("invalid Path3D binding type");
      if (kind == ItemKind::PlanarReflection3D &&
          name == "reflection-clip-bias" && !isa<FloatType>(type))
        return child.emitOpError("reflection-clip-bias requires float");
      if (kind == ItemKind::Decal3D &&
          ((name == "decal-target" && !isa<StringType>(type)) ||
           (name == "size" && !isa<Vector3DType>(type)) ||
           ((name == "normal-angle" || name == "surface-offset") && !isa<FloatType>(type)) ||
           (name == "material" && !isa<RecordType>(type)) ||
           (name == "color" && !isa<ColorType>(type))))
        return child.emitOpError("invalid Decal3D binding type");
      if (kind == ItemKind::PathFollower3D &&
          ((name == "path" && !isa<StringType>(type)) ||
           (name == "progress" && !isa<FloatType>(type)) ||
           (name == "orient-to-path" && !isa<BoolType>(type)) ||
           (name == "path-up" && !isa<Vector3DType>(type))))
        return child.emitOpError("invalid PathFollower3D binding type");
      if (kind == ItemKind::SectionPlane3D &&
          ((name == "normal" && !isa<Vector3DType>(type)) ||
           (name == "cap-color" && !isa<ColorType>(type)) ||
           (name == "scope" && !isa<StringType>(type))))
        return child.emitOpError("invalid SectionPlane3D binding type");
      if (kind == ItemKind::FogVolume3D &&
          ((name == "fog-shape" && !isa<StringType>(type)) ||
           ((name == "size" || name == "fog-noise-offset") && !isa<Vector3DType>(type)) ||
           ((name == "density" || name == "fog-height-start" || name == "fog-height-end" ||
             name == "fog-noise-amount" || name == "fog-noise-scale") && !isa<FloatType>(type)) ||
           (name == "color" && !isa<ColorType>(type)) ||
           (name == "fog-height-enabled" && !isa<BoolType>(type))))
        return child.emitOpError("invalid FogVolume3D binding type");
      if (kind == ItemKind::Light3D &&
          (((name == "kind" || name == "scope" || name == "shadow-filter" ||
             name == "shadow-sampling" || name == "shadow-map-precision" || name == "bake-mode") && !isa<StringType>(type)) ||
           ((name == "intensity" || name == "range" || name == "inner-angle" ||
             name == "outer-angle" || name == "constant-fade" || name == "linear-fade" ||
             name == "quadratic-fade" || name == "shadow-strength" || name == "shadow-radius" ||
             name == "shadow-world-radius" || name == "shadow-bias" || name == "shadow-map-far" ||
             name == "shadow-split-1" || name == "shadow-split-2" || name == "shadow-split-3" ||
             name == "shadow-split-balance" || name == "shadow-cascade-blend") && !isa<FloatType>(type)) ||
           ((name == "shadow-map-size" || name == "shadow-cascades") && !isa<IntType>(type)) ||
           ((name == "casts-shadow" || name == "shadow-lock-texels") && !isa<BoolType>(type)) ||
           ((name == "color" || name == "ambient-color") && !isa<ColorType>(type))))
        return child.emitOpError("invalid Light3D lighting or shadow binding type");
      if (kind == ItemKind::Camera3D &&
          (((name == "camera-kind" || name == "camera-fov-axis" ||
             name == "camera-clip-space") && !isa<StringType>(type)) ||
           ((name == "field-of-view" || name == "near-clip" || name == "far-clip" ||
             name == "orthographic-width" || name == "orthographic-height" ||
             name == "camera-left" || name == "camera-right" ||
             name == "camera-bottom" || name == "camera-top") && !isa<FloatType>(type)) ||
           (name == "camera-clip-normal" && !isa<Vector3DType>(type)) ||
           ((name == "camera-reverse-depth" || name == "frustum-culling") &&
            !isa<BoolType>(type)) ||
           (name == "camera-projection" && !isa<RecordType>(type))))
        return child.emitOpError("invalid Camera3D lens binding type");
      if (kind == ItemKind::Model3D &&
          (((name == "animation-layers" || name == "animation-node-overrides" ||
             name == "skin-joints" || name == "imported-camera-overrides" ||
             name == "imported-light-overrides") && !isa<RecordListType>(type)) ||
           ((name == "material-variant" || name == "instance-of" || name == "instance-root") &&
            !isa<StringType>(type)) ||
           (name == "instance-template" && !isa<BoolType>(type)) ||
           ((name == "instance-data" || name == "random-instances") && !isa<RecordType>(type)) ||
           ((name == "instance-shadow-bounds-min" || name == "instance-shadow-bounds-max") &&
            !isa<Vector3DType>(type)) ||
           ((name == "instancing-lod-min" || name == "instancing-lod-max" ||
             name == "instancing-lod-factor") && !isa<FloatType>(type)) ||
           ((name == "geometry" || name == "morph-weights") && !isa<RecordType>(type)) ||
           (name == "instance-table" && !isa<InstanceTable3DType>(type)) ||
           ((name == "instance-start-index" || name == "instance-count-override") &&
            !isa<IntType>(type)) ||
           ((name == "instance-depth-sorting" || name == "instance-has-transparency" ||
             name == "animation-loop" || name == "animation-to-loop") && !isa<BoolType>(type)) ||
           ((name == "animation" || name == "animation-to") && !isa<StringType>(type)) ||
           ((name == "animation-time" || name == "animation-to-time" || name == "animation-blend") &&
            !isa<FloatType>(type))))
        return child.emitOpError("invalid Model3D geometry, instancing or animation binding type");
      if (kind == ItemKind::Model3D &&
          (((name == "model-blend-mode" || name == "model-blend-order" ||
             name == "model-blend-end-node" || name == "model-blend-activation-node") &&
            !isa<StringType>(type)) ||
           ((name == "model-blend-activation-speed" || name == "model-blend-time" ||
             name == "model-blend-duration" || name == "model-blend-stagger" ||
             name == "model-blend-arrival") && !isa<FloatType>(type)) ||
           ((name == "model-blend-offset" || name == "model-blend-scale" ||
             name == "model-blend-velocity" || name == "model-blend-spread" ||
             name == "model-blend-gravity" || name == "model-blend-spin" ||
             name == "model-blend-axis") && !isa<Vector3DType>(type)) ||
           (name == "model-blend-origin" && !isa<Point3DType>(type)) ||
           (name == "model-blend-orientation" && !isa<Quaternion3DType>(type)) ||
           (name == "model-blend-seed" && !isa<IntType>(type))))
        return child.emitOpError("invalid Model3D triangle particle binding type");
      if (kind == ItemKind::Model3D &&
          ((name == "lightmap" && !isa<ImageType>(type)) ||
           ((name == "lightmap-mode" || name == "bake-role") && !isa<StringType>(type)) ||
           (name == "lightmap-size" && !isa<IntType>(type)) ||
           ((name == "lightmap-u" || name == "lightmap-v" || name == "lightmap-width" ||
             name == "lightmap-height" || name == "lightmap-intensity" ||
             name == "lightmap-texels-per-unit") && !isa<FloatType>(type))))
        return child.emitOpError("invalid Model3D lightmap binding type");
      if (kind == ItemKind::Model3D &&
          (((name == "depth-bias" || name == "motion-vector-scale") && !isa<FloatType>(type)) ||
           (name == "motion-vector-enabled" && !isa<BoolType>(type))))
        return child.emitOpError("invalid Model3D render control binding type");
      if (kind == ItemKind::RigidBody3D &&
          ((name == "target-position" && !isa<Point3DType>(type)) ||
           (name == "target-orientation" && !isa<Quaternion3DType>(type)) ||
           (name == "target-pivot" && !isa<Vector3DType>(type)) ||
           (name == "is-kinematic" && !isa<BoolType>(type))))
        return child.emitOpError("invalid RigidBody3D target type");
      if (kind == ItemKind::RigidBody3D &&
          ((name == "gravity-enabled" && !isa<BoolType>(type)) ||
           ((name == "gravity-scale" || name == "linear-damping" || name == "angular-damping") &&
            !isa<FloatType>(type)) ||
           ((name == "linear-axis-lock" || name == "angular-axis-lock") && !isa<IntType>(type))))
        return child.emitOpError("invalid RigidBody3D dynamics binding type");
      if (kind == ItemKind::RigidBody3D &&
          ((name == "mass-mode" && !isa<StringType>(type)) ||
           (name == "density" && !isa<FloatType>(type)) ||
           (name == "center-of-mass-position" && !isa<Point3DType>(type)) ||
           (name == "center-of-mass-orientation" && !isa<Quaternion3DType>(type)) ||
           (name == "inertia-tensor" && !isa<Vector3DType>(type)) ||
           (name == "inertia-matrix" && !isa<RecordType>(type))))
        return child.emitOpError("invalid RigidBody3D mass binding type");
      if ((kind == ItemKind::RigidBody3D || kind == ItemKind::Trigger3D ||
           kind == ItemKind::CharacterController3D) &&
          ((name == "simulation-enabled" && !isa<BoolType>(type)) ||
           ((name == "filter-group" || name == "filter-ignore-groups") && !isa<IntType>(type)) ||
           (name == "physics-material" && !isa<RecordType>(type))))
        return child.emitOpError("invalid physics body settings binding type");
      if ((kind == ItemKind::RigidBody3D || kind == ItemKind::CharacterController3D) &&
          (name == "send-contact-reports" || name == "receive-contact-reports" ||
           name == "send-trigger-reports" || name == "receive-trigger-reports") &&
          !isa<BoolType>(type))
        return child.emitOpError("physics report controls require bool values");
      if (kind == ItemKind::CharacterController3D &&
          (((name == "radius" || name == "segment-height" || name == "step-height" ||
             name == "snap-distance" || name == "max-slope" || name == "push-mass" ||
             name == "wall-slide-speed" || name == "wall-jump-speed" ||
             name == "wall-jump-lock-seconds" || name == "air-jump-speed") &&
            !isa<FloatType>(type)) ||
           (name == "air-jumps" && !isa<IntType>(type)) ||
           ((name == "movement" || name == "gravity") && !isa<Vector3DType>(type)) ||
           (name == "position" && !isa<Point3DType>(type)) ||
           ((name == "visible" || name == "mid-air-control" || name == "inherit-platform-velocity" ||
             name == "report-hits") &&
            !isa<BoolType>(type))))
        return child.emitOpError("invalid CharacterController3D binding type");
      if (kind == ItemKind::ParticleSystem3D &&
          (((name == "particle-emitters" || name == "particle-affectors") && !isa<RecordListType>(type)) ||
           (name == "time" && !isa<FloatType>(type)) ||
           (name == "enabled" && !isa<BoolType>(type)) ||
           (name == "seed" && !isa<IntType>(type))))
        return child.emitOpError("invalid ParticleSystem3D binding type");
      if (kind == ItemKind::SceneView3D &&
          ((name == "model" && !isa<RecordListType, SceneModel3DType>(type)) ||
           ((name == "render-extensions" || name == "selected-nodes") &&
            !isa<StringListType>(type)) ||
           (name == "preload-model" && !isa<SceneModel3DType>(type)) ||
           (name == "camera-fit" && !isa<Bounds3DType>(type)) ||
           (name == "section-normal" && !isa<Vector3DType>(type)) ||
           (name == "section-point" && !isa<Point3DType>(type)) ||
           (name == "section-cap-color" && !isa<ColorType>(type)) ||
           ((name == "environment-settings" || name == "environment-sky" ||
             name == "skybox-sky" || name == "scissor-rect" || name == "render-models" ||
             name == "scene-effect-uniforms") &&
            !isa<RecordType>(type)) ||
           ((name == "lights" || name == "reflection-probes" ||
             name == "fog-volumes" || name == "particle-emitters" ||
             name == "particle-instance-models" ||
             name == "particle-affectors" || name == "scene-effects" ||
             name == "scene-captures" || name == "section-planes") &&
            !isa<RecordListType>(type)) ||
           ((name == "selected-object" || name == "environment" ||
             name == "skybox-source" || name == "skybox-texture" || name == "camera" ||
             name == "temporal-aa-mode" || name == "scene-effect" ||
             name == "scene-color-capture" || name == "scene-depth-capture" || name == "input-capture" ||
             name == "render-mode" || name == "render-format" ||
             name == "render-overrides" || name == "texture-source" ||
             name == "shadow-map-precision" || name == "material-debug" ||
             name == "oit-method" || name == "bloom-blend-mode") &&
            !isa<StringType>(type)) ||
           ((name == "shadows" || name == "imported-lights" ||
             name == "environment-skybox" || name == "frustum-culling" ||
             name == "scene-grid" || name == "scene-grid-axes" ||
             name == "depth-test" || name == "depth-prepass" ||
             name == "debug-wireframe" ||
             name == "shadow-debug-cascades" ||
             name == "shadow-debug-light-volumes" ||
             name == "shadow-debug-casters" ||
             name == "shadow-debug-receivers" ||
             name == "shadow-debug-intersections" ||
             name == "shadow-freeze-camera" || name == "cache-rendering" ||
             name == "multisampling" || name == "specular-aa" ||
             name == "temporal-aa" ||
             name == "order-independent-transparency" ||
             name == "ambient-occlusion" || name == "scene-hdr" ||
             name == "bloom" || name == "bloom-high-quality" ||
             name == "bloom-bicubic-upscale" || name == "screen-space-reflections" ||
             name == "ssr-clip-depth" ||
             name == "screen-space-global-illumination" ||
             name == "ao-dither" ||
             name == "ssgi-indirect-light-enabled" || name == "ssgi-simulated-bounce-enabled" ||
             name == "scene-dithering" || name == "fxaa" ||
             name == "lens-flare" || name == "lens-flare-aspect-corrected" ||
             name == "lens-flare-apply-dirt-texture" || name == "lens-flare-apply-starburst-texture" ||
             name == "fog-depth-enabled" || name == "fog-height-enabled" ||
             name == "fog-transmit-enabled" || name == "depth-of-field" ||
             name == "scene-effect-depth" || name == "scene-effect-animate" ||
             name == "texture-only" || name == "texture-mipmaps" ||
             name == "auto-camera") &&
            !isa<BoolType>(type)) ||
           ((name == "shadow-map-size" || name == "shadow-cascades" ||
             name == "bloom-levels" || name == "bloom-level-mask" ||
             name == "lens-flare-ghost-count" ||
             name == "lens-flare-blur-levels" || name == "fxaa-search-steps" ||
             name == "scene-lut-size" || name == "texture-width" ||
             name == "texture-height" || name == "multisample-count" ||
             name == "progressive-aa" ||
             name == "ssr-steps" || name == "ssgi-rays" ||
             name == "ssgi-steps" || name == "fog-volume-samples" ||
             name == "ao-sample-rate" ||
             name == "fog-volume-density-samples" || name == "layer-mask" ||
             name == "scene-effect-history-revision" || name == "render-extension-revision" ||
             name == "render-stats-revision" || name == "particle-budget" ||
             name == "bake-denoise-passes") &&
            !isa<IntType>(type)) ||
           (name == "physics-world" && !isa<PhysicsWorld3DType>(type)) ||
           ((name == "physics-debug" || name == "collision-debug") && !isa<BoolType>(type)) ||
           (name == "physics-debug-body" && !isa<IntType>(type)) ||
           ((name == "scene-lut" || name == "lens-flare-color-map" ||
             name == "lens-flare-dirt-map" ||
             name == "lens-flare-starburst-map") &&
            !isa<ImageType>(type)) ||
           (name == "lod-fade-distance" && !isa<FloatType>(type)) ||
           ((name == "dof-blur-radius" || name == "lod-fade-width") &&
            !isa<LengthType>(type)) ||
           (name == "lens-flare-camera-direction" && !isa<Vector3DType>(type)) ||
           (name == "scene-tone-map" && !isa<SceneToneMapType>(type)) ||
           ((name == "scene-background" || name == "ambient-color" ||
             name == "fog-color" || name == "scene-vignette-color" ||
             name == "scene-grid-color") &&
            !isa<ColorType>(type)) ||
           (((name.starts_with("camera-") && name != "camera-fit") ||
             name.starts_with("light-") || name == "ambient-intensity" ||
             name == "shadow-bias" || name == "shadow-distance" ||
             name == "shadow-cascade-blend" || name == "shadow-split-balance" ||
             name == "environment-yaw" || name == "environment-intensity" ||
             name == "scene-exposure" || name == "environment-pitch" ||
             name == "environment-roll" || name == "environment-horizon" ||
             name == "skybox-yaw" || name == "skybox-pitch" ||
             name == "skybox-roll" || name == "skybox-intensity" ||
             name == "skybox-blur" || name == "scene-grid-height" ||
             name == "scene-grid-spacing" || name == "bake-indirect-factor" ||
             name == "supersampling" || name == "temporal-aa-strength" ||
             name == "render-scale" || name == "fxaa-edge-threshold" ||
             name == "fxaa-min-threshold" || name == "fxaa-subpixel" ||
             name == "fxaa-strength" || name == "ssr-strength" ||
             name == "ssr-distance" || name == "ssr-thickness" ||
             name == "ssr-roughness-cutoff" || name == "ssr-scale" ||
             name == "ssgi-strength" || name == "ssgi-occlusion" ||
             name == "ssgi-simulated-bounce-factor" ||
             name == "ssgi-radius" || name == "ssgi-thickness" ||
             name == "ssgi-scale" || name == "scene-white-point" ||
             name == "scene-brightness" || name == "scene-contrast" ||
             name == "scene-saturation" || name == "scene-lut-strength" ||
             name == "scene-effect-strength" ||
             name == "scene-vignette-strength" ||
             name == "scene-vignette-radius" || name == "scene-sharpness" ||
             name == "fog-near" || name == "fog-far" || name == "fog-density" ||
             name == "fog-depth-curve" || name == "fog-height-start" ||
             name == "fog-height-end" || name == "fog-height-curve" ||
             name == "fog-transmit-curve" || name == "fog-volume-scattering" ||
             name == "fog-volume-anisotropy" || name == "particle-time" ||
             name == "ao-strength" || name == "ao-distance" ||
             name == "ao-bias" || name == "bloom-strength" ||
             name == "ao-softness" ||
             name == "bloom-threshold" || name == "bloom-soft-knee" ||
             name == "bloom-bleed" ||
             name == "bloom-hdr-scale" || name == "bloom-hdr-max" ||
             name == "lens-flare-strength" ||
             name == "lens-flare-threshold" || name == "lens-flare-bloom-bias" ||
             name == "lens-flare-bloom-scale" || name == "lens-flare-blur-amount" ||
             name == "lens-flare-stretch-to-aspect" ||
             name == "lens-flare-ghost-dispersal" ||
             name == "lens-flare-halo-width" ||
             name == "lens-flare-halo-strength" ||
             name == "lens-flare-distortion" || name == "lens-flare-rotation" ||
             name == "dof-focus-distance" || name == "dof-focus-range") &&
            !isa<FloatType>(type))))
        return child.emitOpError("invalid SceneView3D property type");
      if (name == "highlighted" && (!getDelegate() || !isa<BoolType>(type)))
        return child.emitOpError("highlighted requires a boolean on an item delegate");
      if (virtualDelegate && kind == ItemKind::RadioButton && name == "checked")
        return child.emitOpError("virtual RadioDelegate checked state follows current-index");
      bool singleLine =
          kind == ItemKind::TextInput || kind == ItemKind::LineEdit;
      if ((kind == ItemKind::RadioButton || pushButton) &&
          (name == "group" || (name == "value" && !isa<StringType>(type))))
        return child.emitOpError("requires a ButtonGroup reference or a string option value");
      if (pushButton && (attachedRadio || !checkRefs.empty()) && name == "checkable") {
        auto literal = bind.getInput().getDefiningOp<LiteralOp>();
        if (!literal || literal.getValue() != "true")
          return child.emitOpError("ButtonGroup members are checkable");
      }
      if (pushButton && attachedRadio && name == "checked")
        return child.emitOpError("bind the exclusive ButtonGroup selection instead of checked");
      if ((kind == ItemKind::CheckBox || kind == ItemKind::Switch) &&
          name == "group")
        return child.emitOpError("requires a ButtonGroup reference");
      if (name == "context-menu-enabled" &&
          (!isa<BoolType>(type) ||
           !(singleLine || kind == ItemKind::SearchField ||
             kind == ItemKind::TextArea || kind == ItemKind::TextEdit ||
             kind == ItemKind::ComboBox || kind == ItemKind::SpinBox ||
             kind == ItemKind::DoubleSpinBox || kind == ItemKind::TableCell ||
             kind == ItemKind::TreeCell)))
        return child.emitOpError("context-menu-enabled requires a boolean on a text editor");
      if ((name == "has-focus" && focusTargetKind(kind)) ||
          (name == "focus-within" && kind == ItemKind::FocusScope))
        return child.emitOpError("focus state is read-only");
      if (kind == ItemKind::Area2D &&
          (name == "overlap-count" || name == "overlap-handles" || name == "overlap-tags"))
        return child.emitOpError("Area2D occupancy is read-only");
      if (kind == ItemKind::Trigger3D &&
          (name == "overlap-count" || name == "overlap-handles"))
        return child.emitOpError("Trigger3D occupancy is read-only");
      if (kind == ItemKind::Area2D &&
          (((name == "monitoring" || name == "monitorable" || name == "enabled") && !isa<BoolType>(type)) ||
           ((name == "collision-layer" || name == "collision-mask" || name == "area-sweep-epoch") && !isa<IntType>(type)) ||
           ((name == "area-tag" || name == "area-shape") && !isa<StringType>(type))))
        return child.emitOpError("incorrect Area2D property type");
      if (name == "pressed" && isPushButton(kind))
        return child.emitOpError("button pressed state is read-only");
      if (isWindow(kind) && (windowStatusProperty(name) || windowGeometryLength(name)
                            || name == "keyboard-visible"))
        return child.emitOpError("native window state is read-only");
      if (kind == ItemKind::FocusScope &&
          (name == "enabled" || name == "focus-on-click" ||
           name == "focus-on-tab-navigation" || name == "restore-focus" ||
           name == "game-enabled" || name == "game-key-capture") &&
          !isa<BoolType>(type))
        return child.emitOpError("FocusScope policy requires a boolean");
      if (kind == ItemKind::FocusScope && name == "game-actions" && !isa<RecordListType>(type))
        return child.emitOpError("FocusScope game-actions requires a list of key records");
      if (name == "focus-on-click" && isPushButton(kind) &&
          !isa<BoolType>(type))
        return child.emitOpError("button focus-on-click requires a boolean");
      if (((name == "auto-repeat" && kind != ItemKind::Shortcut) ||
           name == "auto-repeat-delay" || name == "auto-repeat-interval") &&
          (!isPushButton(kind) ||
           (name == "auto-repeat" ? !isa<BoolType>(type)
                                  : !isa<IntType>(type))))
        return child.emitOpError("auto-repeat requires a boolean and repeat timing requires integer milliseconds on a push button");
      if (kind == ItemKind::FocusScope && name == "initial-focus")
        return child.emitOpError("initial-focus requires an xr.focus_target reference");
      if ((kind == ItemKind::DragArea &&
           (((name == "data" || name == "drag-key") &&
             !isa<StringType>(type)) ||
            ((name == "enabled" || name == "allow-copy" ||
              name == "allow-move" || name == "allow-link") &&
             !isa<BoolType>(type)))) ||
          (kind == ItemKind::DropArea &&
           (((name == "enabled" || name == "accept-files") &&
             !isa<BoolType>(type)) ||
            ((name == "keys" || name == "file-extensions") &&
             !isa<StringListType>(type)) ||
            (name == "drop-action" && !isa<DragActionType>(type)))))
        return child.emitOpError("incorrect drag-and-drop property type");
      if (name == "touch-drag-delay" &&
          (kind != ItemKind::DragArea || !isa<IntType>(type)))
        return child.emitOpError("touch-drag-delay requires integer milliseconds on a DragArea");
      if (name == "drag-auto-scroll" && (!isSelectionList(kind) || !isa<BoolType>(type)))
        return child.emitOpError("drag-auto-scroll requires a boolean on a list or grid");
      if ((name == "color-scheme" && (!isWindow(kind) || !isa<ColorSchemeType>(type))) ||
          (name == "accent-color" && (!isWindow(kind) || !isa<ColorType>(type))))
        return child.emitOpError("incorrect window palette property or type");
      if ((name == "no-frame" && (!isWindow(kind) || !isa<BoolType>(type))) ||
          (isWindow(kind) && name == "resizable" && !isa<BoolType>(type)) ||
          (name == "resize-border-width" &&
           (!isWindow(kind) || !isa<LengthType>(type))) ||
          (kind == ItemKind::WindowMoveArea && name == "enabled" &&
           !isa<BoolType>(type)))
        return child.emitOpError("incorrect window chrome property or type");
      if (name == "default-font" || name == "default-font-family" || name == "default-font-size" ||
          name == "default-font-weight" || name == "default-font-italic") {
        if (!isWindow(kind) ||
            (name == "default-font" && !isa<FontType>(type)) ||
            (name == "default-font-family" && !isa<StringType>(type)) ||
            (name == "default-font-size" && !isa<LengthType>(type)) ||
            (name == "default-font-weight" && !isa<IntType>(type)) ||
            (name == "default-font-italic" && !isa<BoolType>(type)))
          return child.emitOpError("incorrect window font property or type");
      }
      if ((name == "font" && kind != ItemKind::FontPickerPopup) ||
          name == "font-family" || name == "font-italic" ||
          name == "font-weight" || name == "font-size") {
        const bool hasFont =
            singleLine ||
            llvm::is_contained(
                std::initializer_list<ItemKind>{
                    ItemKind::Text,          ItemKind::Label,
                    ItemKind::StyledText,    ItemKind::TextArea,
                    ItemKind::TextEdit,      ItemKind::SearchField,
                    ItemKind::Button,        ItemKind::StandardButton,
                    ItemKind::ToolButton,    ItemKind::RoundButton,
                    ItemKind::DelayButton,   ItemKind::DialogButton,
                    ItemKind::CheckBox,      ItemKind::Switch,
                    ItemKind::RadioButton,   ItemKind::RadioGroup,
                    ItemKind::GroupBox,      ItemKind::Expander,
                    ItemKind::Dialog,        ItemKind::Drawer,
                    ItemKind::TableCell,     ItemKind::TreeCell,
                    ItemKind::Tooltip,       ItemKind::SpinBox,
                    ItemKind::DoubleSpinBox, ItemKind::ComboBox,
                    ItemKind::Menu,          ItemKind::MenuItem,
                    ItemKind::Calendar,      ItemKind::DatePickerPopup,
                    ItemKind::Tumbler,       ItemKind::PathView},
                kind);
        if (!hasFont || (name == "font" && !isa<FontType>(type)) ||
            (name == "font-family" && !isa<StringType>(type)) ||
            (name == "font-weight" && !isa<IntType>(type)) ||
            (name == "font-size" && !isa<LengthType>(type)) ||
            (name == "font-italic" && !isa<BoolType>(type)))
          return child.emitOpError("incorrect text font property or type");
      }
      const bool textEntry = singleLine || kind == ItemKind::ComboBox;
      if (name == "input-purpose" && (!textEntry || !isa<InputPurposeType>(type)))
        return child.emitOpError("input-purpose requires an InputPurpose on a single-line text editor");
      if (name == "return-key" && (!textEntry || !isa<ReturnKeyType>(type)))
        return child.emitOpError("return-key requires a return key on a single-line text editor");
      if (name == "keyboard-capitalization" &&
          (!isTextEditor(kind) || !isa<KeyboardCapitalizationType>(type)))
        return child.emitOpError("keyboard-capitalization requires a KeyboardCapitalization on a text editor");
      if ((name == "auto-correct" || name == "spell-check") &&
          (!isTextEditor(kind) || !isa<BoolType>(type)))
        return child.emitOpError("auto-correct and spell-check require booleans on a text editor");
      if (name == "keyboard-navigation" && (!isTextEditor(kind) || !isa<BoolType>(type)))
        return child.emitOpError("keyboard-navigation requires a boolean on a text editor");
      if ((name == "input-type" && (!textEntry || !isa<InputModeType>(type))) ||
          (name == "password-visible" && (!singleLine || !isa<BoolType>(type))) ||
          (name == "password-character" && (!textEntry || !isa<StringType>(type))) ||
          (name == "password-mask-delay" && (!textEntry || !isa<IntType>(type))))
        return child.emitOpError("incorrect password input property or type");
      if (name == "input-mask" && (!textEntry || !isa<StringType>(type)))
        return child.emitOpError("input-mask requires a string on a single-line text editor");
      if (name == "overwrite-mode" && (!isTextEditor(kind) || !isa<BoolType>(type)))
        return child.emitOpError("overwrite-mode requires a boolean on a text editor");
      if (name == "selectable" &&
          (kind != ItemKind::StyledText || !isa<BoolType>(type)))
        return child.emitOpError("selectable requires a boolean on StyledText");
      if (name == "persistent-selection" &&
          (!(isTextEditor(kind) || kind == ItemKind::StyledText) ||
           !isa<BoolType>(type)))
        return child.emitOpError("persistent-selection requires a boolean on a text editor");
      if (name == "mouse-selection-mode" &&
          (!(isTextEditor(kind) || kind == ItemKind::StyledText) ||
           !isa<MouseSelectionModeType>(type)))
        return child.emitOpError("mouse-selection-mode requires a MouseSelectionMode value on a text editor");
      const bool textSubmission =
          textEntry || kind == ItemKind::TextEdit || kind == ItemKind::TextArea;
      if (name == "input-pattern" && (!textSubmission || !isa<StringType>(type)))
        return child.emitOpError("input-pattern requires a string on a text editor");
      if ((name == "minimum-length" || name == "maximum-length") &&
          (!textSubmission || !isa<IntType>(type)))
        return child.emitOpError() << name << " requires an integer on a text editor";
      if (name == "submit-when" && (!textSubmission || !isa<BoolType>(type)))
        return child.emitOpError("submit-when requires a boolean on a text editor");
      if ((name == "minimum-value" || name == "maximum-value") &&
          (!textEntry || !isa<FloatType>(type)))
        return child.emitOpError() << name << " requires a float on a single-line text editor";
      if (textEntry && name == "decimals" && !isa<IntType>(type))
        return child.emitOpError("decimals requires an integer");
      if (textSubmission && (name == "acceptable-input" || name == "input-validity"))
        return child.emitOpError() << name << " is read-only";
      if (kind == ItemKind::ComboBox &&
          (name == "popup-open" || name == "highlighted-index"))
        return child.emitOpError("ComboBox popup state is read-only");
      if (isTextSelectionProperty(kind, name) || isTextCommandProperty(kind, name))
        return child.emitOpError("text editor state is read-only");
      if (name == "decimal-separator" &&
          ((!textEntry && kind != ItemKind::DoubleSpinBox) ||
           !isa<StringType>(type)))
        return child.emitOpError("decimal-separator requires a string on a decimal editor");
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
    if (auto bind = dyn_cast<BindOp>(child)) {
      auto name = bind.getName();
      if (kind == ItemKind::ProgressIndicator || kind == ItemKind::Spinner ||
          kind == ItemKind::BusyIndicator) {
        auto type = bind.getInput().getType();
        if (kind == ItemKind::ProgressIndicator &&
            (name == "position" || name == "visual-position"))
          return child.emitOpError("progress positions are read-only");
        if ((name == "progress" &&
             (kind == ItemKind::BusyIndicator || !isa<FloatType>(type))) ||
            ((name == "minimum" || name == "maximum") &&
             (kind != ItemKind::ProgressIndicator || !isa<FloatType>(type))) ||
            (name == "indeterminate" &&
             (kind == ItemKind::BusyIndicator || !isa<BoolType>(type))) ||
            (name == "running" &&
             (kind != ItemKind::BusyIndicator || !isa<BoolType>(type))) ||
            ((name == "animated" || name == "enabled") &&
             !isa<BoolType>(type)) ||
            ((name == "track-color" || name == "color") &&
             !isa<ColorType>(type)) ||
            (name == "stroke-width" &&
             (kind == ItemKind::ProgressIndicator || !isa<LengthType>(type))))
          return child.emitOpError("incorrect activity indicator property type");
      }
      if ((name == "check-state" || name == "tristate") &&
          (kind != ItemKind::CheckBox ||
           (name == "check-state" &&
            !isa<CheckStateType>(bind.getInput().getType())) ||
           (name == "tristate" && !isa<BoolType>(bind.getInput().getType()))))
        return child.emitOpError("incorrect CheckBox property or type");
      if ((name == "accessible-name" || name == "accessible-description") &&
          !isa<StringType>(bind.getInput().getType()))
        return child.emitOpError("accessibility labels require strings");
      if (name == "accessible-live" &&
          ((kind != ItemKind::Text && kind != ItemKind::Label) ||
           !isa<AccessibleLiveType>(bind.getInput().getType())))
        return child.emitOpError("accessible-live requires an AccessibleLive on Text or Label");
      if (name == "accessible-heading-level" &&
          ((kind != ItemKind::Text && kind != ItemKind::Label) ||
           !isa<IntType>(bind.getInput().getType())))
        return child.emitOpError("accessible-heading-level requires an integer on Text or Label");
      if (!validAnchorBinding(name, bind.getInput().getType()))
        return bind.emitOpError("incorrect anchor property type");
      if (!validTransformBinding(kind, name, bind.getInput().getType()))
        return child.emitOpError("incorrect visual transform property or type");
      if (name == "clip" && ((kind != ItemKind::Rectangle &&
                              kind != ItemKind::Flickable && !isPane(kind)) ||
                             !isa<BoolType>(bind.getInput().getType())))
        return child.emitOpError("clip requires a boolean on Rectangle, Flickable, Pane or ControlFrame");
      if (!validPaneBinding(kind, name, bind.getInput().getType()))
        return child.emitOpError("incorrect Pane or ControlFrame property type");
      if (!validApplicationWindowBinding(kind, name, bind.getInput().getType()))
        return child.emitOpError("ApplicationWindow padding and spacing require lengths");
      if (kind == ItemKind::MenuBar && name == "background" &&
          !isa<BrushType, ColorType>(bind.getInput().getType()))
        return child.emitOpError("MenuBar background requires a brush");
      if (!validButtonGeometryBinding(kind, name, bind.getInput().getType()))
        return child.emitOpError("incorrect RoundButton or ToolSeparator property type");
      if (!validBoxShadowBinding(kind, name, bind.getInput().getType()))
        return child.emitOpError("incorrect Rectangle shadow property type");
      if (name == "layout-direction" && !isa<LayoutDirectionType>(bind.getInput().getType()))
        return child.emitOpError("layout-direction requires a LayoutDirection value");
      if (!validCompositionBinding(kind, name, bind.getInput().getType()))
        return child.emitOpError(name == "cache-rendering-hint"
                                     ? "cache-rendering-hint requires a boolean on a visual item"
                                     : "z and opacity require a visual item and a float");
      if (!validImageBinding(kind, name, bind.getInput().getType()))
        return child.emitOpError("incorrect Image property type");
      if (kind == ItemKind::MediaPlayer) {
        auto type = bind.getInput().getType();
        if (((name == "source" || name == "subtitle-file") && !isa<StringType>(type)) ||
            ((name == "autoplay" || name == "muted") && !isa<BoolType>(type)) ||
            ((name == "volume" || name == "playback-rate") && !isa<FloatType>(type)) ||
            ((name == "loops" || name == "audio-track" || name == "subtitle-track" ||
              name == "network-bandwidth") && !isa<IntType>(type)) ||
            (name == "image-fit" && !isa<ImageFitType>(type)) ||
            llvm::StringSwitch<bool>(name)
                .Cases({"duration", "position", "ready", "ended", "playing", "error", "status", "seekable", "has-audio", "has-video", "audio-tracks", "subtitle-tracks", "media-title", "subtitle", "audio-error", "subtitle-error", "buffer-progress", "bitrate", "live", "seek-start", "seek-end", "at-live-edge"}, true)
                .Default(false))
          return child.emitOpError("incorrect MediaPlayer property or type");
      }
      if (kind == ItemKind::AnimatedImage &&
          ((name == "current-frame" || name == "frame-count") ||
           ((name == "playing" || name == "paused") &&
            !isa<BoolType>(bind.getInput().getType())) ||
           (name == "speed" && !isa<FloatType>(bind.getInput().getType())) ||
           (name == "loops" && !isa<IntType>(bind.getInput().getType()))))
        return child.emitOpError("incorrect AnimatedImage playback property or type");
      if (!validTextEditorAppearance(kind, name, bind.getInput().getType()))
        return child.emitOpError("incorrect text editor appearance property or type");
      if (name == "link-color" && (kind != ItemKind::StyledText ||
                                   !isa<ColorType>(bind.getInput().getType())))
        return child.emitOpError("link-color requires StyledText and a color");
      if ((name == "selection-color" || name == "selected-text-color") &&
          (!(isTextEditor(kind) || kind == ItemKind::StyledText) ||
           !isa<ColorType>(bind.getInput().getType())))
        return child.emitOpError() << name << " requires a color on a text editor or StyledText";
      if (kind == ItemKind::Text || kind == ItemKind::Label ||
          kind == ItemKind::StyledText) {
        auto type = bind.getInput().getType();
        if ((name == "text" &&
             !(kind == ItemKind::StyledText ? isa<StyledTextType>(type)
                                            : isa<StringType>(type))) ||
            (kind == ItemKind::StyledText && name == "enabled" &&
             !isa<BoolType>(type)) ||
            (name == "wrap" && !isa<TextWrapType>(type)) ||
            (name == "overflow" && !isa<TextOverflowType>(type)) ||
            (name == "max-lines" && !isa<IntType>(type)) ||
            (name == "horizontal-alignment" &&
             !isa<TextHorizontalAlignmentType>(type)) ||
            (name == "vertical-alignment" &&
             !isa<TextVerticalAlignmentType>(type)))
          return child.emitOpError("incorrect text layout property type");
      }
      if (isTextEditor(kind) && kind != ItemKind::ComboBox &&
          name == "horizontal-alignment" &&
          !isa<TextHorizontalAlignmentType>(bind.getInput().getType()))
        return child.emitOpError("horizontal-alignment requires a TextHorizontalAlignment value");
      if (kind == ItemKind::FlowLayout || kind == ItemKind::ToolBar ||
          kind == ItemKind::FlexboxLayout) {
        auto type = bind.getInput().getType();
        if ((name == "orientation" && !isa<OrientationType>(type)) ||
            (name == "alignment" && !isa<LayoutAlignmentType>(type)) ||
            (kind == ItemKind::ToolBar && name == "wrap" &&
             !isa<BoolType>(type)) ||
            (name == "flex-direction" &&
             !isa<FlexboxLayoutDirectionType>(type)) ||
            (name == "flex-wrap" && !isa<FlexboxLayoutWrapType>(type)) ||
            (name == "cross-axis-line-alignment" &&
             !isa<LayoutAlignmentType>(type)) ||
            (name == "cross-axis-alignment" &&
             !isa<CrossAxisAlignmentType>(type)) ||
            ((name == "spacing" || name == "horizontal-spacing" ||
              name == "spacing-horizontal" || name == "spacing-vertical" ||
              name == "vertical-spacing" || name == "padding" ||
              name == "padding-left" || name == "padding-right" ||
              name == "padding-top" || name == "padding-bottom") &&
             !isa<LengthType>(type)))
          return child.emitOpError()
                 << "incorrect " << kind << " property type";
      }
      if ((isPushButton(kind) || kind == ItemKind::DelayButton ||
           kind == ItemKind::MenuItem) &&
          name == "icon" && !isa<ImageType>(bind.getInput().getType()))
        return child.emitOpError("icon requires an image");
      if (isPushButton(kind) || kind == ItemKind::DelayButton) {
        auto type = bind.getInput().getType();
        if (((name == "icon-only" || name == "colorize-icon") && !isa<BoolType>(type)) ||
            ((name == "icon-size" || name == "spacing") && !isa<LengthType>(type)) ||
            (name == "display" && !isa<ButtonDisplayType>(type)))
          return child.emitOpError("incorrect button icon property type");
        if (isPushButton(kind) && (name == "checked" || name == "checkable") &&
            !isa<BoolType>(type))
          return child.emitOpError("button check properties require bool");
      }
      if (kind == ItemKind::Expander) {
        auto type = bind.getInput().getType();
        if ((name == "title" && !isa<StringType>(type)) ||
            (name == "content-padding" && !isa<LengthType>(type)) ||
            ((name == "enabled" || name == "expanded") && !isa<BoolType>(type)))
          return child.emitOpError("incorrect Expander property type");
      }
      if (kind == ItemKind::GroupBox) {
        auto type = bind.getInput().getType();
        if ((name == "title" && !isa<StringType>(type)) ||
            (name == "content-padding" && !isa<LengthType>(type)) ||
            ((name == "enabled" || name == "checked" || name == "checkable") &&
             !isa<BoolType>(type)))
          return child.emitOpError("incorrect GroupBox property type");
      }
      if (kind == ItemKind::StandardListView) {
        auto type = bind.getInput().getType();
        if ((name == "model" && !isa<StringListType, RecordListType>(type)) ||
            (name == "text-role" && (!isa<StringType>(type) ||
             !bind.getInput().getDefiningOp<LiteralOp>())) ||
            (name == "follow-current" && !isa<BoolType>(type)) ||
            (name == "row-height" && !isa<LengthType>(type)) ||
            (name == "current-index" && !isa<IntType>(type)))
          return child.emitOpError("incorrect StandardListView property type");
      }
      if (kind == ItemKind::GridView) {
        auto type = bind.getInput().getType();
        if (((name == "cell-width" || name == "cell-height" || name == "spacing") &&
             !isa<LengthType>(type)) ||
            ((name == "follow-current" || name == "enabled") && !isa<BoolType>(type)) ||
            (name == "current-index" && !isa<IntType>(type)))
          return child.emitOpError("incorrect GridView property type");
      }
      if (kind == ItemKind::DelayButton) {
        auto type = bind.getInput().getType();
        if ((name == "delay" && !isa<IntType>(type)) ||
            (name == "progress-color" && !isa<ColorType>(type)) ||
            ((name == "enabled" || name == "checked") && !isa<BoolType>(type)))
          return child.emitOpError("incorrect DelayButton property type");
      }
      if (kind == ItemKind::Tumbler || kind == ItemKind::PathView) {
        auto type = bind.getInput().getType();
        if (kind == ItemKind::PathView &&
            ((name == "path" && !isa<StringType>(type)) ||
             ((name == "item-width" || name == "item-height") &&
              !isa<LengthType>(type)) ||
             (name == "orientation" && !isa<OrientationType>(type))))
          return child.emitOpError("incorrect PathView path or item geometry type");
        if (name == "dragging" || name == "flicking" || name == "moving")
          return child.emitOpError() << kind << " motion state is read-only";
        if (name == "flick-deceleration" && !isa<FloatType>(type))
          return child.emitOpError() << kind << " flick-deceleration requires float";
        if (name == "current-text" || name == "enabled-role")
          return child.emitOpError() << "cannot bind this " << kind << " property";
        if ((name == "model" && !isa<StringListType, RecordListType>(type)) ||
            ((name == "text-role" || name == "value-role") && !isa<StringType>(type)) ||
            ((name == "current-index" || name == "count" || name == "visible-item-count") && !isa<IntType>(type)) ||
            ((name == "wrap" || name == "enabled") && !isa<BoolType>(type)))
          return child.emitOpError() << "incorrect " << kind << " property type";
        if ((name == "count" || name == "model") &&
            llvm::any_of(body.getOps<BindOp>(), [&](BindOp other) {
              return other.getName() == (name == "model" ? "count" : "model");
            }))
          return child.emitOpError() << kind << " accepts either model or count";
      }
      if (kind == ItemKind::SearchField) {
        auto type = bind.getInput().getType();
        if (((name == "text" || name == "placeholder-text" ||
              name == "suggestions-for") && !isa<StringType>(type)) ||
            (name == "suggestions" && !isa<StringListType>(type)) ||
            ((name == "live" || name == "read-only" || name == "enabled") &&
             !isa<BoolType>(type)))
          return child.emitOpError("incorrect SearchField property type");
      }
      if (kind == ItemKind::ComboBox) {
        auto type = bind.getInput().getType();
        if (((name == "editable" || name == "auto-complete") &&
             !isa<BoolType>(type)) ||
            ((name == "edit-text" || name == "placeholder-text") && !isa<StringType>(type)))
          return child.emitOpError("incorrect editable ComboBox property type");
        if (((name == "text-role" || name == "value-role" || name == "enabled-role") && !isa<StringType>(type)) ||
            (name == "model" && !isa<StringListType, RecordListType>(type)))
          return child.emitOpError("incorrect ComboBox property type");
      }
      if (linkedAction) {
        if (name == "checked" || name == "checkable" || name == "shortcut")
          return child.emitOpError("property belongs to the linked Action");
        if ((name == "text" && !isa<StringType>(bind.getInput().getType())) ||
            (name == "enabled" && !isa<BoolType>(bind.getInput().getType())))
          return child.emitOpError(
              "incorrect Action presentation property type");
      }
      if (kind == ItemKind::MenuItem && name == "shortcut" &&
          !isa<StringType>(bind.getInput().getType()))
        return child.emitOpError("menu shortcut requires a string");
      if (kind == ItemKind::StackPage && name == "visible")
        return child.emitOpError("StackView manages StackPage visibility");
      if (kind == ItemKind::StackPage &&
          (name == "active" || name == "stack-index"))
        return child.emitOpError("StackPage state is read-only");
      if (isViewCountProperty(kind, name) || isSelectedIndexProperty(kind, name))
        return child.emitOpError("view counts and selection positions are read-only");
      if (isViewport(kind) && isViewportProperty(name)) {
        if (!isViewportOffset(kind, name))
          return child.emitOpError("viewport geometry is read-only");
        if (!isa<LengthType>(bind.getInput().getType()) || !isStaticViewport(*this))
          return child.emitOpError("requires a length on a statically addressed viewport");
        if (!viewportOffsets.insert(name).second)
          return child.emitOpError("duplicate viewport offset");
      }
      if (isViewport(kind) && name == "enabled" &&
          !isa<BoolType>(bind.getInput().getType()))
        return child.emitOpError("viewport enabled requires a boolean");
      if (name == "mouse-drag-pan-enabled" &&
          (!isViewport(kind) || !isa<BoolType>(bind.getInput().getType())))
        return child.emitOpError("mouse drag panning requires a boolean on a viewport");
      if ((name == "pull-to-refresh" || name == "refreshing") &&
          (!isViewport(kind) || !isa<BoolType>(bind.getInput().getType())))
        return child.emitOpError("pull-to-refresh properties require booleans on a viewport");
      if (name == "dismiss-keyboard-on-drag" &&
          (!isViewport(kind) || !isa<BoolType>(bind.getInput().getType())))
        return child.emitOpError("dismiss-keyboard-on-drag requires a boolean on a viewport");
      if (name == "preserve-scroll-anchor" &&
          (!isVirtualView(kind) || !isa<BoolType>(bind.getInput().getType())))
        return child.emitOpError("scroll anchoring requires a boolean on a virtual view");
      if (name == "movable-columns" &&
          (!table || !isa<BoolType>(bind.getInput().getType())))
        return child.emitOpError("movable-columns requires a boolean on a table");
      if (name == "movable-rows" &&
          (!table || !isa<BoolType>(bind.getInput().getType())))
        return child.emitOpError("movable-rows requires a boolean on a table");
      if (name == "frozen-columns" &&
          (!table || !isa<IntType>(bind.getInput().getType())))
        return child.emitOpError("frozen-columns requires an integer on a table");
      if (name == "row-header-width" &&
          (!table || !isa<LengthType>(bind.getInput().getType())))
        return child.emitOpError("row-header-width requires a length on a table");
      if (name == "row-header-text" &&
          (kind != ItemKind::TableRow ||
           !isa<StringType>(bind.getInput().getType())))
        return child.emitOpError("row-header-text requires a string on a TableRow");
      if (name == "row-header-field" &&
          (!standardTable || !isa<StringType>(bind.getInput().getType())))
        return child.emitOpError("row-header-field requires a string on a StandardTableView");
      if (name == "resizable-rows" &&
          (!table || !isa<BoolType>(bind.getInput().getType())))
        return child.emitOpError("resizable-rows requires a boolean on a table");
      if (name == "copyable" &&
          (!table || !isa<BoolType>(bind.getInput().getType())))
        return child.emitOpError("copyable requires a boolean on a table");
      if (kind == ItemKind::WheelHandler &&
          ((name == "enabled" && !isa<BoolType>(bind.getInput().getType())) ||
           (name == "orientation" &&
            !isa<OrientationType>(bind.getInput().getType()))))
        return child.emitOpError("incorrect WheelHandler property type");
      if (kind == ItemKind::HoverHandler) {
        if (name == "hovered" || name == "hover-x" || name == "hover-y")
          return child.emitOpError("hover state is read-only");
        if ((name == "blocking" || name == "enabled") && !isa<BoolType>(bind.getInput().getType()))
          return child.emitOpError("incorrect HoverHandler property type");
      }
      if (kind == ItemKind::TouchArea && touchAreaType(getContext(), name))
        return child.emitOpError("TouchArea state is read-only");
      if (name == "press-and-hold-interval" &&
          ((kind != ItemKind::TouchArea && kind != ItemKind::CustomItem &&
            !isPushButton(kind)) ||
           !isa<IntType>(bind.getInput().getType())))
        return child.emitOpError("press-and-hold-interval requires an integer on TouchArea or a push button");
      if (name == "accepted-buttons" &&
          ((kind != ItemKind::TouchArea && kind != ItemKind::CustomItem) ||
           !isa<PointerButtonsType>(bind.getInput().getType())))
        return child.emitOpError("accepted-buttons requires PointerButtons on TouchArea");
      if (name == "wheel-enabled" &&
          (!llvm::is_contained(
               std::initializer_list<ItemKind>{ItemKind::Slider, ItemKind::RangeSlider,
                                     ItemKind::Dial, ItemKind::SpinBox,
                                     ItemKind::DoubleSpinBox},
               kind) ||
           !isa<BoolType>(bind.getInput().getType())))
        return child.emitOpError("wheel-enabled requires a boolean on a numeric control");
      if (name == "multi-touch" &&
          ((kind != ItemKind::TouchArea && kind != ItemKind::CustomItem) ||
           !isa<BoolType>(bind.getInput().getType())))
        return child.emitOpError("multi-touch requires a boolean on TouchArea");
      if (name == "cursor-shape" &&
          ((kind != ItemKind::HoverHandler && kind != ItemKind::TouchArea) ||
           !isa<CursorShapeType>(bind.getInput().getType())))
        return child.emitOpError("cursor-shape requires a CursorShape on HoverHandler or TouchArea");
      if ((name == "pasteable" || name == "undoable") &&
          (!table || !isa<BoolType>(bind.getInput().getType())))
        return child.emitOpError() << name << " requires a boolean on a table view";
      if (geometryProperty(name) || isSpatialPoseProperty(kind, name, getContext()))
        return child.emitOpError("geometry properties are read-only");
      if (name == "clipboard-text") {
        auto row = dyn_cast<ElementOp>((*this)->getParentOp());
        if (!row || row.getItemKind() != ItemKind::TableRow ||
            !isa<StringType>(bind.getInput().getType()))
          return child.emitOpError("clipboard-text requires a string on a direct table cell");
      }
      if (name == "row-height-field" &&
          ((!table && kind != ItemKind::ListView &&
            kind != ItemKind::StandardListView && kind != ItemKind::TreeView) ||
           !isa<StringType>(bind.getInput().getType())))
        return child.emitOpError("row-height-field requires a string on a list, tree, or table");
      if ((name == "section-field" || name == "section-height" ||
           name == "sticky-section-headers") &&
          ((kind != ItemKind::ListView && kind != ItemKind::StandardListView) ||
           (name == "section-field" &&
            !isa<StringType>(bind.getInput().getType())) ||
           (name == "section-height" &&
            !isa<LengthType>(bind.getInput().getType())) ||
           (name == "sticky-section-headers" &&
            !isa<BoolType>(bind.getInput().getType()))))
        return child.emitOpError("invalid list section property");
      if (name == "row-key-field" &&
          (!isRowKeyView(kind) || !isa<StringType>(bind.getInput().getType())))
        return child.emitOpError("row-key-field requires a string on a list, grid, or table");
      if ((name == "typeahead-field" || name == "typeahead-enabled") &&
          (!isSelectionList(kind) ||
           (name == "typeahead-field" && !isa<StringType>(bind.getInput().getType())) ||
           (name == "typeahead-enabled" && !isa<BoolType>(bind.getInput().getType()))))
        return child.emitOpError("invalid list or grid typeahead property");
      if (name == "current-key" && isSelectionList(kind) &&
          !isa<IntType>(bind.getInput().getType()))
        return child.emitOpError("current-key requires an integer");
      if (name == "row-visible-field" &&
          (!isVirtualView(kind) || !isa<StringType>(bind.getInput().getType())))
        return child.emitOpError("row-visible-field requires a string on a virtual view");
      if ((name == "filter-field" || name == "filter-text") &&
          ((kind != ItemKind::TreeView && !standardTable) ||
           !isa<StringType>(bind.getInput().getType())))
        return child.emitOpError("filters require string properties on a TreeView or StandardTableView");
      if ((kind == ItemKind::Slider || kind == ItemKind::RangeSlider) &&
          ((name == "live" && !isa<BoolType>(bind.getInput().getType())) ||
           (name == "snap-mode" &&
            !isa<ScrollSnapModeType>(bind.getInput().getType()))))
        return child.emitOpError("invalid slider interaction property type");
      if (kind == ItemKind::StackView && name == "initial-page") {
        if (!isa<StringType>(bind.getInput().getType()))
          return child.emitOpError("initial-page requires a string route");
        if (failed(verifyStackRoute(&child, *this, bind.getInput())))
          return failure();
      }
      if ((kind == ItemKind::StackView || kind == ItemKind::SwipeView) &&
          name == "transition-duration" &&
          !isa<IntType>(bind.getInput().getType()))
        return child.emitOpError("transition-duration requires an integer");
      if (kind == ItemKind::StackView &&
          (name == "current-page" || name == "route-path" || name == "depth" ||
           name == "can-go-back"))
        return child.emitOpError("StackView state is read-only");
      if (kind == ItemKind::PageIndicator) {
        auto type = bind.getInput().getType();
        if (((name == "count" || name == "current-index") &&
             !isa<IntType>(type)) ||
            ((name == "interactive" || name == "enabled") &&
             !isa<BoolType>(type)) ||
            ((name == "dot-size" || name == "spacing") &&
             !isa<LengthType>(type)) ||
            ((name == "color" || name == "current-color") &&
             !isa<ColorType>(type)) ||
            (name == "orientation" && !isa<OrientationType>(type)))
          return child.emitOpError("incorrect PageIndicator property type");
      }
      if (kind == ItemKind::DoubleSpinBox) {
        auto type = bind.getInput().getType();
        if (((name == "value" || name == "minimum" || name == "maximum" ||
              name == "step-size") && !isa<FloatType>(type)) ||
            (name == "decimals" && !isa<IntType>(type)) ||
            ((name == "editable" || name == "read-only" || name == "wrap" ||
              name == "enabled") && !isa<BoolType>(type)))
          return child.emitOpError("incorrect DoubleSpinBox property type");
      }
      if (name == "disabled-weekdays" &&
          (!(kind == ItemKind::Calendar || kind == ItemKind::MonthGrid ||
             kind == ItemKind::DatePickerPopup) ||
           !isa<IntListType>(bind.getInput().getType())))
        return child.emitOpError("disabled-weekdays requires [int] on a date selection control");
      if ((name == "highlight-start" || name == "highlight-end") &&
          (!(kind == ItemKind::Calendar || kind == ItemKind::MonthGrid) ||
           !isa<DateType>(bind.getInput().getType())))
        return child.emitOpError("calendar highlight endpoints require a Date on Calendar or MonthGrid");
      if (name == "fixed-month" && (kind != ItemKind::MonthGrid ||
                                    !isa<BoolType>(bind.getInput().getType())))
        return child.emitOpError("fixed-month requires a boolean on MonthGrid");
      if (name == "disabled-dates" &&
          (!(kind == ItemKind::Calendar || kind == ItemKind::MonthGrid ||
             kind == ItemKind::DatePickerPopup) ||
           !isa<DateListType>(bind.getInput().getType())))
        return child.emitOpError("disabled-dates requires [Date] on a date selection control");
      if (kind == ItemKind::Calendar || kind == ItemKind::MonthGrid ||
          kind == ItemKind::DayOfWeekRow ||
          kind == ItemKind::WeekNumberColumn ||
          kind == ItemKind::DatePickerPopup) {
        auto type = bind.getInput().getType();
        if (((name == "date" || name == "display-month" ||
              name == "minimum-date" || name == "maximum-date" || name == "today") &&
             !isa<DateType>(type)) ||
            (name == "week-start" && !isa<IntType>(type)) ||
            (name == "enabled" && !isa<BoolType>(type)) ||
            (name == "weekday-labels" && !isa<StringListType>(type)))
          return child.emitOpError("incorrect Calendar property type");
        if (kind == ItemKind::DatePickerPopup && name == "display-month")
          return child.emitOpError("DatePickerPopup manages its display month");
        if ((name == "today" && kind != ItemKind::MonthGrid) ||
            (name == "weekday-labels" &&
             (kind == ItemKind::MonthGrid ||
              kind == ItemKind::WeekNumberColumn)) ||
            (name == "display-month" && kind == ItemKind::DayOfWeekRow) ||
            ((name == "date" || name == "minimum-date" ||
              name == "maximum-date") &&
             (kind == ItemKind::DayOfWeekRow ||
              kind == ItemKind::WeekNumberColumn)))
          return child.emitOpError("property is unavailable on this calendar control");
      }
      if ((name == "minimum-time" || name == "maximum-time") &&
          (kind != ItemKind::TimePickerPopup ||
           !isa<TimeType>(bind.getInput().getType())))
        return child.emitOpError("time bounds require a Time on TimePickerPopup");
      if (isTimePicker(kind)) {
        auto type = bind.getInput().getType();
        if ((name == "time" && !isa<TimeType>(type)) ||
            ((name == "use-24-hour-format" || name == "show-seconds" ||
              name == "enabled") && !isa<BoolType>(type)))
          return child.emitOpError("incorrect time picker property type");
      }
      if (kind == ItemKind::ColorPickerPopup) {
        auto type = bind.getInput().getType();
        if ((name == "color" && !isa<ColorType>(type)) ||
            ((name == "show-alpha" || name == "show-color-plane" || name == "enabled") && !isa<BoolType>(type)))
          return child.emitOpError("incorrect color picker property type");
      }
      if (kind == ItemKind::FontPickerPopup) {
        auto type = bind.getInput().getType();
        if ((name == "font" && !isa<FontType>(type)) ||
            (name == "preview-text" && !isa<StringType>(type)) ||
            (name == "enabled" && !isa<BoolType>(type)))
          return child.emitOpError("incorrect font picker property type");
      }
      if ((kind == ItemKind::TimePicker || isPickerPopup(kind)) &&
          (name == "accept-text" || name == "cancel-text" || name == "title") &&
          (!isPickerPopup(kind) || !isa<StringType>(bind.getInput().getType())))
        return child.emitOpError("incorrect picker label property type");
      if ((kind == ItemKind::SwipeView || kind == ItemKind::SwipePage) &&
          (((name == "enabled" || name == "visible" || name == "interactive") &&
            !isa<BoolType>(bind.getInput().getType())) ||
           (name == "current-index" &&
            !isa<IntType>(bind.getInput().getType())) ||
           (name == "orientation" &&
            !isa<OrientationType>(bind.getInput().getType()))))
        return child.emitOpError("incorrect swipe page or view property type");
      if (name == "auto-reveal-focus" &&
          (!isContentViewport(kind) || !isa<BoolType>(bind.getInput().getType())))
        return child.emitOpError("auto-reveal-focus requires a boolean on ScrollView or Flickable");
      if (name == "reserve-scroll-bar-space" &&
          (kind != ItemKind::ScrollView ||
           !isa<BoolType>(bind.getInput().getType())))
        return child.emitOpError("reserve-scroll-bar-space requires a boolean on ScrollView");
      if (name == "vertical-scroll-bar-policy" ||
          name == "horizontal-scroll-bar-policy") {
        const bool scrollable = name == "vertical-scroll-bar-policy"
                                    ? isVirtualView(kind) ||
                                          kind == ItemKind::ScrollView ||
                                          kind == ItemKind::TabBar
                                    : table || kind == ItemKind::ScrollView ||
                                          kind == ItemKind::TabBar;
        if (!scrollable || !isa<ScrollBarPolicyType>(bind.getInput().getType()))
          return child.emitOpError(
              "requires a ScrollBarPolicy on a scrollable axis");
      }
      if ((name == "content-width" || name == "content-height") &&
          !isPane(kind) && (!isContentViewport(kind) ||
           !isa<LengthType, PercentType>(bind.getInput().getType())))
        return child.emitOpError("requires a scrollable content length");
      if (name == "flick-direction" &&
          (kind != ItemKind::Flickable ||
           !isa<FlickDirectionType>(bind.getInput().getType())))
        return child.emitOpError("requires a FlickDirection on Flickable");
      if (name == "bounds-behavior" &&
          (kind != ItemKind::Flickable ||
           !isa<FlickBoundsBehaviorType>(bind.getInput().getType())))
        return child.emitOpError("requires a FlickBoundsBehavior on Flickable");
      if (name == "bounds-movement" &&
          (kind != ItemKind::Flickable ||
           !isa<FlickBoundsMovementType>(bind.getInput().getType())))
        return child.emitOpError("requires a FlickBoundsMovement on Flickable");
      if (name == "rebound-duration" &&
          (kind != ItemKind::Flickable ||
           !isa<IntType>(bind.getInput().getType())))
        return child.emitOpError("requires an integer rebound duration on Flickable");
      if (kind == ItemKind::Flickable &&
          (name == "dragging" || name == "flicking" || name == "moving" ||
           name == "rebounding" || name == "horizontal-overshoot" ||
           name == "vertical-overshoot"))
        return child.emitOpError("Flickable motion properties are read-only");
      if (kind == ItemKind::Flickable && name == "interactive" &&
          !isa<BoolType>(bind.getInput().getType()))
        return child.emitOpError("Flickable interactive requires a boolean");
      if ((isNavigationGroup(kind) && name == "count") ||
          (kind == ItemKind::StackLayout && name == "active-index"))
        return child.emitOpError("navigation counts and active-index are read-only");
      if ((isNavigationGroup(kind) && name == "current-value") ||
          ((kind == ItemKind::TabButton || kind == ItemKind::Tab ||
            kind == ItemKind::SwipePage || kind == ItemKind::StackItem) &&
           name == "value"))
        if (!isa<StringType>(bind.getInput().getType()))
          return child.emitOpError("navigation values require string");
      if ((name == "tabs-closable" || name == "closable") &&
          (!isa<BoolType>(bind.getInput().getType()) ||
           (name == "tabs-closable"
                ? kind != ItemKind::TabBar && kind != ItemKind::TabWidget
                : kind != ItemKind::TabButton && kind != ItemKind::Tab)))
        return child.emitOpError("tab close settings require bool on the matching tab or container");
      if ((kind == ItemKind::TabBar || kind == ItemKind::TabWidget) &&
          name == "reorderable" && !isa<BoolType>(bind.getInput().getType()))
        return child.emitOpError("reorderable requires bool");
      if (kind == ItemKind::TabBar || kind == ItemKind::TabButton) {
        auto type = bind.getInput().getType();
        if (((name == "enabled" || name == "visible") && !isa<BoolType>(type)) ||
            (name == "text" && !isa<StringType>(type)) ||
            (name == "current-index" && !isa<IntType>(type)) ||
            (name == "orientation" && !isa<OrientationType>(type)) ||
            (name == "spacing" && !isa<LengthType>(type)))
          return child.emitOpError("incorrect tab bar or button property type");
      }
      if (kind == ItemKind::Page || pageSlot) {
        auto type = bind.getInput().getType();
        if ((name == "title" && (pageSlot || !isa<StringType>(type))) ||
            (name == "background" && !isa<BrushType>(type)) ||
            ((name == "enabled" || name == "visible") && !isa<BoolType>(type)) ||
            ((name == "spacing" || name == "padding" ||
              name == "padding-left" || name == "padding-right" ||
              name == "padding-top" || name == "padding-bottom") &&
             !isa<LengthType>(type)))
          return child.emitOpError("incorrect page property type");
      }
      if (kind == ItemKind::Dial) {
        auto name = bind.getName();
        auto type = bind.getInput().getType();
        if (((name == "value" || name == "minimum" || name == "maximum" ||
              name == "step" || name == "start-angle" || name == "end-angle") &&
             !isa<FloatType>(type)) ||
            ((name == "wrap" || name == "enabled") && !isa<BoolType>(type)) ||
            (name == "input-mode" && !isa<DialInputModeType>(type)))
          return child.emitOpError("incorrect Dial property type");
      }
      if (kind == ItemKind::Tooltip) {
        const auto name = bind.getName();
        const auto type = bind.getInput().getType();
        if ((name == "text" && !isa<StringType>(type)) ||
            ((name == "delay" || name == "timeout") && !isa<IntType>(type)) ||
            (name == "padding" && !isa<LengthType>(type)) ||
            (name == "color" && !isa<ColorType>(type)) ||
            (name == "background" && !isa<BrushType>(type)))
          return child.emitOpError("incorrect Tooltip property type");
        tooltipText |= name == "text";
      }
      if (kind == ItemKind::SplitView) {
        auto name = bind.getName();
        auto type = bind.getInput().getType();
        if (name == "resizing")
          return child.emitOpError("SplitView resizing is read-only");
        if ((name == "orientation" && !isa<OrientationType>(type)) ||
            ((name == "handle-size" || name == "handle-hit-size") &&
             !isa<LengthType>(type)) ||
            (name == "handle-color" && !isa<ColorType>(type)) ||
            (name == "enabled" && !isa<BoolType>(type)))
          return child.emitOpError("incorrect SplitView property type");
      }
      if (table && bind.getName() == "selection-target" &&
          !isa<SelectionTargetType>(bind.getInput().getType()))
        return child.emitOpError(
            "selection-target requires a SelectionTarget value");
      if (name == "auto-sort" && (!standardTable || !isa<BoolType>(bind.getInput().getType())))
        return child.emitOpError("auto-sort requires a bool on StandardTableView");
      if (llvm::StringSwitch<bool>(name)
              .Cases({"edit-on-click", "edit-on-selected-click", "edit-on-double-click",
                      "edit-on-key", "edit-on-tab", "edit-on-typing"}, true)
              .Default(false) &&
          (!table || !isa<BoolType>(bind.getInput().getType())))
        return child.emitOpError("edit triggers require a bool on a table view");
      if (kind == ItemKind::TableColumn && name == "editable" &&
          (parentKind != ItemKind::StandardTableView ||
           !isa<BoolType>(bind.getInput().getType())))
        return child.emitOpError("TableColumn.editable requires a bool on a StandardTableView column");
      if (kind == ItemKind::TableColumn && name == "visible" &&
          !isa<BoolType>(bind.getInput().getType()))
        return child.emitOpError("TableColumn.visible requires a bool");
      if (standardTable && name == "model") {
        if (!isa<RecordListType>(bind.getInput().getType()))
          return child.emitOpError("StandardTableView model requires a record list");
        ++tableModels;
      }
      if (standardTable && name == "follow-current" && !isa<BoolType>(bind.getInput().getType()))
        return child.emitOpError("follow-current requires a bool value");
      if (standardTable && name == "current-row" && !isa<IntType>(bind.getInput().getType()))
        return child.emitOpError("current-row requires an int value");
      if (kind == ItemKind::TableColumn && name == "field") {
        if (parentKind != ItemKind::StandardTableView ||
            !isa<StringType>(bind.getInput().getType()) ||
            !bind.getInput().getDefiningOp<LiteralOp>())
          return child.emitOpError("field requires a constant string on a StandardTableView column");
        ++columnFields;
      }
      if (textCell && bind.getName() == "text") {
        if (!isa<StringType>(bind.getInput().getType()))
          return child.emitOpError("cell text requires a string value");
        ++cellTextBindings;
      }
      if (table && (name == "can-undo" || name == "can-redo"))
        return child.emitOpError("table history state is read-only");
      if (table && (name == "current-sort-column" || name == "current-sort-descending" ||
                    name == "current-column" || name == "selection-count" || name == "has-selection" ||
                    name == "selection-active" || name == "selection-dragging"))
        return child.emitOpError("table sorting state is read-only");
      if (isRowSelectionView(kind) && (name == "selection-count" || name == "has-selection"))
        return child.emitOpError("list selection state is read-only");
      if ((isRowSelectionView(kind) || table) && name == "selected-keys")
        return child.emitOpError("selected-keys is read-only");
      if (name == "drag-select" && (!table || !isa<BoolType>(bind.getInput().getType())))
        return child.emitOpError("drag-select requires a bool value on a table");
      if (name == "selection-gesture" &&
          (!table || !isa<SelectionGestureType>(bind.getInput().getType())))
        return child.emitOpError("selection-gesture requires a SelectionGesture on a table");
      if (name == "selection-hold-interval" &&
          (!table || !isa<IntType>(bind.getInput().getType())))
        return child.emitOpError("selection-hold-interval requires an int on a table");
      if (((table && (bind.getName() == "resizable-columns" ||
                      bind.getName() == "multi-select")) ||
           (kind == ItemKind::TableColumn &&
            (bind.getName() == "resizable" || bind.getName() == "sortable"))) &&
          !isa<BoolType>(bind.getInput().getType()))
        return child.emitOpError(
            "table interaction flags require a bool value");
      if ((tree || isSelectionList(kind)) && bind.getName() == "multi-select" &&
          !isa<BoolType>(bind.getInput().getType()))
        return child.emitOpError("multi-select requires a bool value");
      if (kind == ItemKind::TreeView && name == "root-key" &&
          !isa<IntType>(bind.getInput().getType()))
        return child.emitOpError("TreeView root-key requires an integer");
      if (kind == ItemKind::DialogButton && bind.getName() == "role" &&
          !isa<DialogRoleType>(bind.getInput().getType()))
        return child.emitOpError("role requires a DialogRole value");
      if (kind == ItemKind::StandardButton && name == "kind" &&
          !isa<StandardButtonKindType>(bind.getInput().getType()))
        return child.emitOpError("kind requires a StandardButtonKind value");
      if ((pushButton || kind == ItemKind::DelayButton ||
           kind == ItemKind::StandardButton ||
           kind == ItemKind::DialogButton) &&
          (name == "primary" || name == "flat") &&
          !isa<BoolType>(bind.getInput().getType()))
        return child.emitOpError("button appearance flags require bool values");
      if (kind == ItemKind::DialogButtonBox &&
          (name == "enabled" || name == "wrap") &&
          !isa<BoolType>(bind.getInput().getType()))
        return child.emitOpError("button box state requires a bool value");
      if (kind == ItemKind::SwipeDelegate &&
          ((name == "open-side" &&
            !isa<SwipeSideType>(bind.getInput().getType())) ||
           (name == "enabled" && !isa<BoolType>(bind.getInput().getType()))))
        return child.emitOpError("incorrect SwipeDelegate property type");
      if ((name == "full-swipe-left" || name == "full-swipe-right") &&
          (kind != ItemKind::SwipeDelegate || !isa<BoolType>(bind.getInput().getType())))
        return child.emitOpError("full-swipe flags require bool values on SwipeDelegate");
      if (isWindowOverlay(kind) &&
          (bind.getName() == "open" || bind.getName() == "close-on-escape" ||
           bind.getName() == "close-on-outside") &&
          !isa<BoolType>(bind.getInput().getType()))
        return child.emitOpError("dialog state requires a bool value");
      if (kind == ItemKind::PopupWindow) {
        auto type = bind.getInput().getType();
        if ((name == "placement" && !isa<PopupPlacementType>(type)) ||
            (name == "anchor-gap" && !isa<LengthType>(type)) ||
            ((name == "modal" || name == "focus" || name == "dim" || name == "enabled") && !isa<BoolType>(type)))
          return child.emitOpError("incorrect PopupWindow property type");
      }
      if (kind == ItemKind::Drawer &&
          ((name == "edge" &&
            !isa<DrawerEdgeType>(bind.getInput().getType())) ||
           (name == "drag-margin" &&
            !isa<LengthType>(bind.getInput().getType()))))
        return child.emitOpError("incorrect Drawer property type");
    }
    if (textCell) {
      if (!isa<BindOp, RowLinkOp, AnimateOp, StateSelectOp, StateSetOp, StateTimingOp, ShowIfOp, EndOp>(child) &&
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
    if ((kind == ItemKind::Loader || kind == ItemKind::Loader3D) && isa<ElementOp, InstanceOp>(child)) {
      auto instance = dyn_cast<InstanceOp>(child);
      if (!instance || instance.getBody().empty() ||
          instance.getBody().front().getOps<RepeatOp>().empty())
        return child.emitOpError("Loader requires a repeated component candidate");
    }
    if (kind == ItemKind::StackLayout && isa<ElementOp, InstanceOp>(child)) {
      auto item = dyn_cast<ElementOp>(child);
      auto repeatedItem = !child.getRegion(0).front().getOps<RepeatOp>().empty();
      if ((hasNavigationValue(*this) || repeatedItem) &&
          (!item || item.getItemKind() != ItemKind::StackItem))
        return child.emitOpError("StackLayout requires StackItem children for repetition or current-value");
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
    if (isa<PropertyOp, CallbackOp>(child) && (root || getKey().value_or(getId()).empty()))
      return child.emitOpError("requires a keyed non-root element");
    if (kind == ItemKind::HoverHandler && isa<RepeatOp>(child))
      return child.emitOpError("repeated hover handlers require a component delegate");
    if (kind == ItemKind::ScaleRotateGestureHandler ||
        kind == ItemKind::SwipeGestureHandler) {
      if (isa<RepeatOp>(child))
        return child.emitOpError("repeated gesture handlers require a component delegate");
      if (auto bind = dyn_cast<BindOp>(child)) {
        auto name = bind.getName();
        if (kind == ItemKind::SwipeGestureHandler
                ? swipeType(getContext(), name)
                : scaleRotateType(getContext(), name))
          return bind.emitOpError("gesture metrics are read-only");
        if ((name == "enabled" || name.starts_with("handle-swipe-")) && !isa<BoolType>(bind.getInput().getType()))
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
    if (!isa<BindOp, ActionRefOp, RadioGroupRefOp, CheckGroupRefOp, ScrollTargetOp, SplitFillOp, AnimateOp, ShowIfOp, RepeatOp, ControlLinkOp,
             RowLinkOp, HandlerOp, CallbackOp, ElementOp, InstanceOp, PropertyOp, StateSelectOp,
             StateSetOp, StateTimingOp, FocusTargetOp, EndOp>(child) &&
        !isExpression(child))
      return child.emitOpError("is not valid in an element body");
    if (auto name = child.getAttrOfType<StringAttr>("name")) {
      if (isa<BindOp, ControlLinkOp, RowLinkOp>(child) &&
          !visualBindings.insert(name.getValue()).second)
        return child.emitOpError("duplicate visual binding ") << name.getValue();
      if (isa<HandlerOp>(child) && !eventHandlers.insert(name.getValue()).second)
        return child.emitOpError("duplicate event handler ") << name.getValue();
    }
  }
  if (repeated && options != 1 && kind != ItemKind::RadioGroup)
    return emitOpError() << "a repeated " << childKind
                         << " must be the only option";
  if (usesListTemplate(kind) && listChildren != 1)
    return emitOpError() << kind << " requires exactly one for element";
  if (isSelectionList(kind)) {
    if (visualBindings.contains("row-key-field") && visualBindings.contains("current-index"))
      return emitOpError("current-index cannot be bound when row-key-field is present");
    if (visualBindings.contains("current-key") && !visualBindings.contains("row-key-field"))
      return emitOpError("current-key requires row-key-field");
  }
  if (tree && listChildren != 1)
    return emitOpError("TreeView requires exactly one repeated TreeRow");
  if (kind == ItemKind::StackView && options == 0)
    return emitOpError("StackView requires at least one named StackPage");
  if (kind == ItemKind::SwipeDelegate &&
      (swipeSlots.size() < 2 || !swipeSlots.contains(ItemKind::SwipeContent)))
    return emitOpError("SwipeDelegate requires SwipeContent and at least one action slot");
  if (standardTable && (columns == 0 || tableModels != 1))
    return emitOpError("StandardTableView requires one record model and at least one TableColumn");
  if (kind == ItemKind::TableColumn &&
      parentKind == ItemKind::StandardTableView && columnFields != 1)
    return emitOpError("StandardTableView column requires exactly one field");
  if (kind == ItemKind::TableView && (columns == 0 || cells != columns))
    return emitOpError("TableView requires columns and one cell per column in "
                       "the repeated TableRow");
  if (kind == ItemKind::ContextMenuArea && contextMenus != 1)
    return emitOpError("ContextMenuArea requires one direct Menu");
  if (kind == ItemKind::SystemTrayIcon && contextMenus > 1)
    return emitOpError("SystemTrayIcon accepts at most one Menu");
  if (tooltips > 1)
    return emitOpError("an element can contain at most one Tooltip");
  if (tooltipChildren > 1 || (tooltipChildren == 1 && tooltipText))
    return emitOpError("Tooltip requires text or a single content child");
  if (cellTextBindings > 1)
    return emitOpError("requires a single cell text binding");
  return success();
}
} // namespace xrack::dialect
