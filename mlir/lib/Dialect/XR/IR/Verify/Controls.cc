#include "Controls.h"
#include "mlir/IR/Builders.h"
#include "mlir/IR/OpImplementation.h"
#include "xrack/Dialect/XR/IR/XrackDialect.h"
#include "llvm/ADT/STLExtras.h"
#include "llvm/ADT/SmallVector.h"
#include "llvm/ADT/StringSet.h"
#include "llvm/ADT/StringSwitch.h"
#include "llvm/ADT/TypeSwitch.h"
#include "llvm/Support/JSON.h"
#include <initializer_list>
#include <utility>

namespace xrack::dialect {
using namespace ::mlir;
using namespace verification;

bool verification::isSceneTextureSize(llvm::StringRef name) {
  return name == "effective-texture-width" || name == "effective-texture-height";
}

bool verification::spatialPoseOwner(ItemKind kind) {
  switch (kind) {
    case ItemKind::Node3D:
    case ItemKind::Model3D:
    case ItemKind::Camera3D:
    case ItemKind::Item2D:
    case ItemKind::Light3D:
    case ItemKind::ReflectionProbe3D:
    case ItemKind::FogVolume3D:
    case ItemKind::SectionPlane3D:
    case ItemKind::Path3D:
    case ItemKind::PathFollower3D:
    case ItemKind::Decal3D:
    case ItemKind::PlanarReflection3D:
    case ItemKind::RigidBody3D:
    case ItemKind::CharacterController3D:
    case ItemKind::Trigger3D:
    case ItemKind::ParticleSystem3D:
    case ItemKind::ParticleEmitter3D:
    case ItemKind::ParticleAffector3D:
      return true;
    default:
      return false;
  }
}

Type verification::spatialPoseType(llvm::StringRef property, MLIRContext *ctx) {
  if (property == "bounds" || property == "world-bounds")
    return Bounds3DType::get(ctx);
  if (property == "node-reference")
    return StringType::get(ctx);
  if (property == "world-position")
    return Point3DType::get(ctx);
  if (property == "world-orientation")
    return Quaternion3DType::get(ctx);
  if (property == "world-transform")
    return Transform3DType::get(ctx);
  if (property == "world-pose-ready")
    return BoolType::get(ctx);
  if (llvm::StringSwitch<bool>(property)
          .Cases({"world-scale", "world-basis-x", "world-basis-y", "world-basis-z",
                  "forward", "right", "up"}, true)
          .Default(false))
    return Vector3DType::get(ctx);
  return {};
}

Type verification::characterStateType(llvm::StringRef name, MLIRContext *ctx) {
  if (name == "grounded")
    return BoolType::get(ctx);
  if (name == "carried-motion")
    return Vector3DType::get(ctx);
  if (name == "body-handle" || name == "collisions" || name == "support-body" ||
      name == "air-jumps-left" || name == "air-jump-count")
    return IntType::get(ctx);
  return {};
}

bool verification::isSpatialPoseProperty(ItemKind kind, llvm::StringRef name, MLIRContext *ctx) {
  if (name == "screen-center")
    return kind == ItemKind::Camera2D;
  if (auto type = characterStateType(name, ctx))
    return kind == ItemKind::CharacterController3D;
  return spatialPoseOwner(kind) && (name != "bounds" || kind == ItemKind::Model3D) &&
         bool(spatialPoseType(name, ctx));
}

Type verification::sceneMountPropertyType(llvm::StringRef name, MLIRContext *ctx) {
  if (name == "position" || name == "pivot")
    return Point3DType::get(ctx);
  if (name == "orientation")
    return Quaternion3DType::get(ctx);
  if (name == "scale")
    return Vector3DType::get(ctx);
  if (name == "opacity")
    return FloatType::get(ctx);
  if (name == "visible")
    return BoolType::get(ctx);
  return {};
}

bool verification::validSceneMountPlacement(Operation *op) {
  return op->getNumOperands() == 6 &&
         isa<Point3DType>(op->getOperand(0).getType()) &&
         isa<Quaternion3DType>(op->getOperand(1).getType()) &&
         isa<Vector3DType>(op->getOperand(2).getType()) &&
         isa<Point3DType>(op->getOperand(3).getType()) &&
         isa<FloatType>(op->getOperand(4).getType()) &&
         isa<BoolType>(op->getOperand(5).getType());
}

bool verification::geometryProperty(llvm::StringRef name) {
  return isSceneTextureSize(name) || llvm::StringSwitch<bool>(name)
      .Cases({"layout-x", "layout-y", "layout-width", "layout-height", "layout-ready", "preload-ready", "baseline-offset",
              "window-bounds-x", "window-bounds-y", "window-bounds-width", "window-bounds-height",
              "available-width", "available-height"}, true)
      .Default(false);
}

bool verification::isPane(ItemKind kind) {
  return kind == ItemKind::Pane || kind == ItemKind::ControlFrame;
}

bool verification::isTextSubmissionRule(ItemKind kind, llvm::StringRef name) {
  bool singleLine = kind == ItemKind::TextInput || kind == ItemKind::LineEdit;
  return ((singleLine || kind == ItemKind::TextEdit ||
           kind == ItemKind::TextArea) &&
          (name == "minimum-length" || name == "submit-when")) ||
         (singleLine && (name == "minimum-value" || name == "maximum-value" ||
                         name == "decimals"));
}

bool verification::validTextEditorAppearance(ItemKind kind, llvm::StringRef name,
                                      Type type) {
  if (name == "placeholder-text-color")
    return isTextEditor(kind) && isa<ColorType>(type);
  if (isTextEditor(kind) &&
      llvm::StringSwitch<bool>(name)
          .Cases({"padding", "padding-left", "padding-right", "padding-top",
                  "padding-bottom"}, true)
          .Default(false))
    return isa<LengthType>(type);
  return true;
}

bool verification::isTextCommandProperty(ItemKind kind, llvm::StringRef name) {
  if (kind == ItemKind::StyledText)
    return name == "can-copy";
  return isTextEditor(kind) &&
         llvm::StringSwitch<bool>(name)
             .Cases({"can-undo", "can-redo", "can-copy", "can-cut"}, true)
             .Default(false);
}

bool verification::isTextSelectionProperty(ItemKind kind, llvm::StringRef name) {
  return (isTextEditor(kind) || kind == ItemKind::StyledText) &&
         llvm::StringSwitch<bool>(name)
             .Cases({"cursor-offset", "selection-start-offset",
                     "selection-end-offset", "selected-text"},
                    true)
             .Default(false);
}

bool verification::validApplicationWindowBinding(ItemKind kind, llvm::StringRef name,
                                          Type type) {
  return kind != ItemKind::ApplicationWindow ||
         !llvm::StringSwitch<bool>(name)
              .Cases({"padding", "padding-left", "padding-right", "padding-top",
                      "padding-bottom", "spacing"},
                     true)
              .Default(false) ||
         isa<LengthType>(type);
}

bool verification::validButtonGeometryBinding(ItemKind kind, llvm::StringRef name,
                                       Type type) {
  if (name == "radius")
    return (kind == ItemKind::RoundButton && isa<LengthType>(type)) ||
           (kind == ItemKind::CharacterController3D && isa<FloatType>(type));
  if (kind != ItemKind::ToolSeparator)
    return true;
  if (name == "orientation")
    return isa<OrientationType>(type);
  if (name == "stroke-width" || name == "padding")
    return isa<LengthType>(type);
  if (name == "color")
    return isa<ColorType>(type);
  return true;
}

bool verification::validPaneBinding(ItemKind kind, llvm::StringRef name, Type type) {
  if (!isPane(kind))
    return true;
  if (name == "background" || name == "border-color")
    return isa<BrushType, ColorType>(type);
  if (name == "enabled")
    return isa<BoolType>(type);
  return !llvm::StringSwitch<bool>(name)
              .Cases({"content-width", "content-height", "padding", "padding-left", "padding-right",
                      "padding-top", "padding-bottom", "border-width", "border-radius",
                      "border-top-left-radius", "border-top-right-radius",
                      "border-bottom-left-radius", "border-bottom-right-radius"}, true)
              .Default(false) ||
         isa<LengthType>(type);
}

bool verification::windowStatusProperty(llvm::StringRef name) {
  return llvm::StringSwitch<bool>(name)
      .Cases({"window-active", "minimized", "minimized-known", "maximized", "full-screen"}, true)
      .Default(false);
}

bool verification::windowGeometryLength(llvm::StringRef name) {
  return llvm::StringSwitch<bool>(name)
      .Cases({"content-width", "content-height", "safe-area-left", "safe-area-top",
              "safe-area-right", "safe-area-bottom", "keyboard-x", "keyboard-y",
              "keyboard-width", "keyboard-height"}, true)
      .Default(false);
}

LogicalResult SceneViewQueryOp::verify() {
  auto *context = getContext();
  auto point = Point2DType::get(context);
  auto world = Point3DType::get(context);
  auto number = FloatType::get(context);
  auto integer = IntType::get(context);
  auto integers = IntListType::get(context);
  auto string = StringType::get(context);
  auto strings = StringListType::get(context);
  auto hit = Hit3DType::get(context);
  auto hits = Hit3DListType::get(context);
  llvm::SmallVector<Type, 4> inputs;
  Type output;
  auto method = getValue();
  if (method == "prepared-model") {
    output = SceneModel3DType::get(context);
  } else if (method == "render-stats") {
    output = RenderStats3DType::get(context);
  } else if (method == "has-active-camera") {
    output = BoolType::get(context);
  } else if (method == "active-camera") {
    output = StringType::get(context);
  } else if (method == "active-camera-row" || method == "active-camera-node") {
    output = integer;
  } else if (method == "project") {
    inputs = {world};
    output = ProjectedPoint3DType::get(context);
  } else if (method == "surface-anchor" || method == "resolve-surface-anchor") {
    auto anchor = SurfaceAnchor3DType::get(context);
    inputs = {method == "surface-anchor" ? Type(point) : Type(anchor)};
    output = anchor;
  } else if (method == "project-bounds") {
    inputs = {Bounds3DType::get(context)};
    output = Bounds2DType::get(context);
  } else if (method == "screen-ray" || method == "input-ray") {
    inputs = {point};
    output = ViewRay3DType::get(context);
  } else if (method == "world-units-per-pixel" ||
             method == "input-world-units-per-pixel") {
    inputs = {world};
    output = number;
  } else if (method == "point-visible") {
    inputs = {world, number};
    output = BoolType::get(context);
  } else if (method == "unproject") {
    inputs = {point, number, world};
    output = world;
  } else if (method == "pick" || method == "pick-node" || method == "pick-instance-reference") {
    inputs = {point};
    output = string;
  } else if (method == "resolve-instance-reference") {
    inputs = {string};
    output = Instance3DType::get(context);
  } else if (method == "hit" || method == "hit-item" ||
             method == "hit-scene" || method == "hit-scene-all" || method == "hit-all") {
    inputs = {point};
    output = method == "hit-all" || method == "hit-scene-all" ? Type(hits) : Type(hit);
  } else if (method == "hit-row") {
    inputs = {point, integer};
    output = hit;
  } else if (method == "hit-subset") {
    inputs = {point, integers};
    output = hits;
  } else if (method == "hit-node" || method == "hit-instance-reference") {
    inputs = {point, string};
    output = hit;
  } else if (method == "hit-node-subset") {
    inputs = {point, strings};
    output = hits;
  } else if (method == "hit-instance") {
    inputs = {point, integer, integer, integer};
    output = hit;
  } else if (method == "ray-hit" || method == "ray-hit-item" || method == "ray-hit-scene" ||
             method == "ray-hit-scene-all" || method == "ray-hit-all" || method == "ray-hit-row" ||
             method == "ray-hit-subset" || method == "ray-hit-instance" ||
             method == "ray-hit-node" || method == "ray-hit-node-subset" ||
             method == "ray-pick-instance-reference" || method == "ray-hit-instance-reference") {
    inputs = {world, Vector3DType::get(context), number};
    if (method == "ray-hit-row")
      inputs.push_back(integer);
    else if (method == "ray-hit-subset")
      inputs.push_back(integers);
    else if (method == "ray-hit-node" || method == "ray-hit-instance-reference")
      inputs.push_back(string);
    else if (method == "ray-hit-node-subset")
      inputs.push_back(strings);
    else if (method == "ray-hit-instance")
      inputs.append(3, integer);
    if (method == "ray-pick-instance-reference")
      output = string;
    else
      output = method == "ray-hit-all" || method == "ray-hit-scene-all" || method == "ray-hit-subset" ||
                       method == "ray-hit-node-subset" ? Type(hits) : Type(hit);
  } else if (method == "closest-point" || method == "closest-point-row" ||
             method == "closest-point-node") {
    inputs = {world, number};
    if (method == "closest-point-row")
      inputs.push_back(integer);
    else if (method == "closest-point-node")
      inputs.push_back(string);
    output = hit;
  } else if (method == "pick-in-rect" || method == "pick-nodes-in-rect" ||
             method == "pick-visible-in-rect" || method == "pick-visible-nodes-in-rect" ||
             method == "pick-scene-nodes-in-rect" || method == "pick-visible-scene-nodes-in-rect") {
    inputs = {point, point};
    output = method == "pick-in-rect" || method == "pick-visible-in-rect"
                 ? Type(integers) : Type(StringListType::get(context));
  } else {
    return emitOpError("unknown SceneView3D query");
  }
  if (!llvm::equal(getInputs().getTypes(), inputs) || output != getResult().getType() ||
      getOwner().empty())
    return emitOpError("incorrect SceneView3D query signature");
  return success();
}

LogicalResult SpatialPoseQueryOp::verify() {
  const auto method = getValue();
  Type type = llvm::StringSwitch<Type>(method)
      .Cases({"map-position-to-world", "map-position-from-world", "map-to-viewport",
              "map-from-viewport"}, Point3DType::get(getContext()))
      .Cases({"map-vector-to-world", "map-vector-from-world", "map-direction-to-world",
              "map-direction-from-world"}, Vector3DType::get(getContext()))
      .Default(Type{});
  if (!type)
    return emitOpError("unknown spatial coordinate conversion");
  if (getOwner().empty() || getInputs().empty() || getInputs().size() > 2 ||
      getResult().getType() != type ||
      llvm::any_of(getInputs().getTypes(), [&](Type operand) { return operand != type; }))
    return emitOpError("incorrect spatial coordinate conversion signature");
  return success();
}

LogicalResult GameActionReadOp::verify() {
  const auto method = getValue();
  const auto type = getResult().getType();
  const bool signature = method == "action-pressed" ? isa<BoolType>(type)
      : (method == "action-axis" || method == "action-press-count" ||
         method == "action-release-count") && isa<IntType>(type);
  if (!signature || getOwner().empty() || getInputs().size() != (method == "action-axis" ? 2 : 1))
    return emitOpError("incorrect game action query signature");
  return success();
}

static bool selectionFormatting(llvm::StringRef name) {
  return name == "selection-bold" || name == "selection-italic" ||
         name == "selection-underline" || name == "selection-strikethrough" ||
         name == "selection-overline" ||
         name == "selection-monospace" || name == "selection-superscript" ||
         name == "selection-subscript" || name == "selection-font-family-state" ||
         name == "selection-font-size-state" || name == "selection-text-color-state" ||
         name == "selection-text-background-state";
}

bool verification::supportsTextQuery(ItemKind kind, llvm::StringRef name) {
  bool editor = isTextEditor(kind);
  bool styled = kind == ItemKind::StyledText;
  bool label = kind == ItemKind::Text || kind == ItemKind::Label;
  if (name == "link-at" || name == "hovered-link" || selectionFormatting(name) ||
      name == "selection-link" || name == "selection-font-family" ||
      name == "selection-font-size" || name == "selection-text-color" ||
      name == "selection-text-background" ||
      name == "paragraph-alignment" || name == "heading-level" ||
      name == "paragraph-direction" ||
      name == "table-row" || name == "table-column" || name == "table-rows" ||
      name == "table-columns" || name == "table-header" ||
      name == "paragraph-margin-left" ||
      name == "paragraph-margin-right" ||
      name == "first-line-indent" ||
      name == "paragraph-line-height" ||
      name == "paragraph-line-height-factor" ||
      name == "quote-depth" ||
      name == "paragraph-background" ||
      name == "horizontal-rule" ||
      name == "table-depth" || name == "table-cell-vertical-alignment" ||
      name == "table-row-span" ||
      name == "table-column-span" ||
      name == "table-width-percent" ||
      name == "table-preferred-width" ||
      name == "table-column-width" ||
      name == "table-column-width-percent" ||
      name == "table-cell-spacing" ||
      name == "selection-font-weight" ||
      name == "selection-font-weight-state" ||
      name == "selection-letter-spacing" ||
      name == "selection-letter-spacing-state" ||
      name == "selection-word-spacing" ||
      name == "selection-word-spacing-state" ||
      name == "selection-font-features" ||
      name == "selection-font-features-state" ||
      name == "selection-font-variations" ||
      name == "selection-font-variations-state" ||
      name == "paragraph-space-before" || name == "paragraph-space-after" ||
      name == "list-depth" || name == "list-marker" || name == "task-checked")
    return styled || kind == ItemKind::TextArea || kind == ItemKind::TextEdit;
  if (name == "truncated")
    return styled || label;
  if (name == "preedit-text" || name == "display-text")
    return editor;
  if (name == "content-width" || name == "content-height" ||
      name == "line-count" || name == "text-length")
    return editor || styled || label;
  return (editor || styled) &&
         (name == "cursor-rectangle" || name == "position-at" ||
          name == "position-to-rectangle" || name == "get-text" ||
          name == "get-formatted-text" || name == "is-right-to-left");
}

LogicalResult TextQueryOp::verify() {
  auto name = getValue();
  auto type = getResult().getType();
  auto inputs = getInputs();
  if (getOwner().empty())
    return emitOpError("requires a text owner");
  if (inputs.empty()) {
    if (((name == "line-count" || name == "text-length" || name == "heading-level") && isa<IntType>(type)) ||
        ((name == "paragraph-margin-left" ||
          name == "paragraph-margin-right" ||
          name == "first-line-indent" ||
          name == "paragraph-line-height") && isa<LengthType>(type)) ||
        ((name == "paragraph-line-height-factor") && isa<FloatType>(type)) ||
        ((name == "quote-depth") && isa<IntType>(type)) ||
        ((name == "paragraph-background") && isa<ColorType>(type)) ||
        ((name == "horizontal-rule") && isa<BoolType>(type)) ||
        (name == "table-cell-vertical-alignment" && isa<TextVerticalAlignmentType>(type)) ||
        ((name == "table-depth" || name == "table-row-span" ||
          name == "table-column-span") && isa<IntType>(type)) ||
        ((name == "table-width-percent" ||
          name == "table-column-width-percent") && isa<FloatType>(type)) ||
        ((name == "table-preferred-width" ||
          name == "table-column-width" ||
          name == "table-cell-spacing") && isa<LengthType>(type)) ||
        ((name == "selection-font-weight") && isa<IntType>(type)) ||
        ((name == "selection-font-weight-state" ||
          name == "selection-letter-spacing-state" ||
          name == "selection-word-spacing-state" ||
          name == "selection-font-features-state" ||
          name == "selection-font-variations-state") && isa<CheckStateType>(type)) ||
        ((name == "selection-letter-spacing" ||
          name == "selection-word-spacing") && isa<LengthType>(type)) ||
        ((name == "selection-font-features" ||
          name == "selection-font-variations") && isa<StringType>(type)) ||
        (name == "paragraph-alignment" && isa<TextHorizontalAlignmentType>(type)) ||
        (name == "paragraph-direction" && isa<LayoutDirectionType>(type)) ||
        ((name == "paragraph-space-before" || name == "paragraph-space-after") &&
         isa<LengthType>(type)) ||
        (name == "list-depth" && isa<IntType>(type)) ||
        ((name == "table-row" || name == "table-column" || name == "table-rows" ||
          name == "table-columns") && isa<IntType>(type)) ||
        (name == "table-header" && isa<BoolType>(type)) ||
        (name == "list-marker" && isa<StringType>(type)) ||
        ((name == "selection-link" || name == "selection-font-family") &&
         isa<StringType>(type)) ||
        (name == "selection-font-size" && isa<LengthType>(type)) ||
        ((name == "selection-text-color" || name == "selection-text-background") &&
         isa<ColorType>(type)) ||
        (name == "task-checked" && isa<BoolType>(type)) ||
        ((name == "content-width" || name == "content-height") && isa<LengthType>(type)) ||
        ((name == "display-text" || name == "preedit-text" || name == "hovered-link") &&
         isa<StringType>(type)) ||
        (name == "cursor-rectangle" && isa<Bounds2DType>(type)) ||
        (selectionFormatting(name) && isa<CheckStateType>(type)) ||
        (name == "truncated" && isa<BoolType>(type)))
      return success();
  } else if (inputs.size() == 1 && name == "position-to-rectangle" &&
             isa<IntType>(inputs[0].getType()) && isa<Bounds2DType>(type)) {
    return success();
  } else if (inputs.size() == 2 && inputs[0].getType() == inputs[1].getType()) {
    if ((isa<IntType>(inputs[0].getType()) &&
         ((name == "get-text" && isa<StringType>(type)) ||
          (name == "get-formatted-text" && isa<StyledTextType>(type)) ||
          (name == "is-right-to-left" && isa<BoolType>(type)))) ||
        (isa<LengthType>(inputs[0].getType()) &&
         ((name == "position-at" && isa<IntType>(type)) ||
          (name == "link-at" && isa<StringType>(type)))))
      return success();
  }
  return emitOpError("invalid text query signature");
}

LogicalResult Camera2DQueryOp::verify() {
  if (getOwner().empty() || (getValue() != "map-to-world" && getValue() != "map-from-world") ||
      getInputs().empty() || getInputs().size() > 2)
    return emitOpError("incorrect Camera2D coordinate conversion signature");
  return success();
}

LogicalResult GeometryReadOp::verify() {
  auto type = getResult().getType();
  const auto property = getValue();
  if (property == "screen-center" && isa<Point2DType>(type))
    return success();
  if (auto state = characterStateType(property, getContext())) {
    if (state == type)
      return success();
    return emitOpError("requires the declared character state property type");
  }
  if (auto pose = spatialPoseType(property, getContext())) {
    if (pose == type)
      return success();
    return emitOpError("requires the declared 3D pose property type");
  }
  if (isSceneTextureSize(property)) {
    if (isa<IntType>(type))
      return success();
    return emitOpError("requires an int for a SceneView3D texture size");
  }
  if (geometryProperty(property) &&
      ((property == "layout-ready" || property == "preload-ready") ? isa<BoolType>(type) : isa<LengthType>(type)))
    return success();
  return emitOpError("requires a typed layout geometry property");
}

LogicalResult PropertyOp::verify() {
  auto mode = getMode().value_or("");
  if (!mode.empty() && mode != "stored" && mode != "formula" &&
      mode != "once" && mode != "bound-input")
    return emitOpError("unknown property mode ") << mode;
  if (mode == "bound-input" &&
      ((getVisibility() != "in-out" && getVisibility() != "out" &&
        getVisibility() != "private") || !isa<ElementOp>((*this)->getParentOp())))
    return emitOpError("bound-input requires composed writable storage");
  if (mode == "formula" && getVisibility() == "in-out")
    return emitOpError("in-out property requires writable storage");
  if (getAlias() && (mode == "formula" || mode == "once" || mode == "bound-input"))
    return emitOpError("an alias cannot supply its own initializer");
  if (!getAlias())
    return success();
  if (getAlias().value_or("") != "true" ||
      (!getInitial().getDefiningOp<ReadOp>() && !getInitial().getDefiningOp<ControlReadOp>()))
    return emitOpError("property alias requires a writable property reference");
  return success();
}

LogicalResult ControlReadOp::verify() {
  for (Operation *user : getResult().getUsers()) {
    auto alias = dyn_cast<PropertyOp>(user);
    if (!alias || alias.getAlias().value_or("") != "true")
      return emitOpError("is only valid as the target of a property alias");
  }
  return success();
}

LogicalResult ImageDimensionOp::verify() {
  return getValue() == "width" || getValue() == "height"
      ? success() : emitOpError("image dimension must be width or height");
}

LogicalResult NineSliceOp::verify() {
  auto image = getInput().getDefiningOp<ImageUrlOp>();
  if (!image || image.getValue().empty())
    return emitOpError("nine-slice requires a nonempty image URL");
  for (Value edge : {getTop(), getRight(), getBottom(), getLeft()}) {
    auto literal = edge.getDefiningOp<LiteralOp>();
    uint32_t pixels;
    if (!literal || literal.getValue().getAsInteger(10, pixels))
      return emitOpError("nine-slice edges must be nonnegative integer literals");
  }
  return success();
}

LogicalResult KeyFieldOp::verify() {
  auto field = getValue();
  auto input = getInput().getType();
  auto result = getResult().getType();
  bool valid = isa<KeyEventType>(input)
      ? ((field == "key" || field == "text") && isa<StringType>(result)) ||
        (field == "repeat" && isa<BoolType>(result)) ||
        (field == "modifiers" && isa<KeyModifiersType>(result))
      : llvm::StringSwitch<bool>(field).Cases({"control", "shift", "alt", "meta", "primary"}, true).Default(false)
        && isa<BoolType>(result);
  return valid ? success() : emitOpError("incorrect key event field or type");
}

LogicalResult HoverReadOp::verify() {
  auto property = getValue();
  auto type = getResult().getType();
  if ((property == "hovered" && isa<BoolType>(type)) ||
      ((property == "hover-x" || property == "hover-y") && isa<LengthType>(type)))
    return success();
  return emitOpError("incorrect hover metric or type");
}

Type verification::touchAreaType(MLIRContext *context, StringRef property) {
  if (property == "touch-points")
    return TouchPointsType::get(context);
  if (property == "active-touch-count")
    return IntType::get(context);
  if (property == "pressed" || property == "contains-press" || property == "has-hover")
    return BoolType::get(context);
  if (property == "mouse-x" || property == "mouse-y" || property == "pressed-x" ||
      property == "pressed-y")
    return LengthType::get(context);
  return {};
}

LogicalResult TouchAreaReadOp::verify() {
  if (touchAreaType(getContext(), getValue()) == getResult().getType())
    return success();
  return emitOpError("incorrect TouchArea state property or type");
}

LogicalResult WheelFieldOp::verify() {
  auto field = getValue();
  auto type = getResult().getType();
  if (((field == "x" || field == "y" || field == "delta-x" || field == "delta-y") &&
       isa<LengthType>(type)) ||
      ((field == "lines-x" || field == "lines-y") && isa<FloatType>(type)) ||
      (field == "is-line" && isa<BoolType>(type)) ||
      (field == "modifiers" && isa<KeyModifiersType>(type)))
    return success();
  return emitOpError("incorrect wheel event field or type");
}

LogicalResult PointerFieldOp::verify() {
  auto field = getValue();
  auto type = getResult().getType();
  if (((field == "x" || field == "y") && isa<LengthType>(type)) ||
      ((field == "inside" || field == "is-touch") && isa<BoolType>(type)) ||
      (field == "kind" && isa<PointerEventKindType>(type)) ||
      (field == "button" && isa<PointerButtonType>(type)) ||
      (field == "touch-finger-id" && isa<IntType>(type)) ||
      (field == "modifiers" && isa<KeyModifiersType>(type)))
    return success();
  return emitOpError("incorrect pointer event field or type");
}

LogicalResult TouchPointFieldOp::verify() {
  auto field = getValue();
  auto type = getResult().getType();
  if (((field == "x" || field == "y" || field == "start-x" || field == "start-y") &&
       isa<LengthType>(type)) || (field == "id" && isa<IntType>(type)) ||
      (field == "inside" && isa<BoolType>(type)))
    return success();
  return emitOpError("incorrect touch point field or type");
}

LogicalResult DateFieldOp::verify() {
  auto field = getValue();
  return field == "year" || field == "month" || field == "day"
             ? success()
             : emitOpError("requires year, month, or day");
}

LogicalResult TimeFieldOp::verify() {
  auto field = getValue();
  return field == "hour" || field == "minute" || field == "second"
             ? success()
             : emitOpError("requires hour, minute, or second");
}

LogicalResult FontFieldOp::verify() {
  auto result = getResult().getType();
  bool valid = llvm::StringSwitch<bool>(getValue())
      .Case("family", isa<StringType>(result))
      .Case("size", isa<LengthType>(result))
      .Case("weight", isa<IntType>(result))
      .Case("italic", isa<BoolType>(result))
      .Default(false);
  return valid ? success() : emitOpError("incorrect font field or type");
}

bool verification::usesListTemplate(ItemKind kind) {
  return kind == ItemKind::ListView || kind == ItemKind::GridView;
}

bool verification::isSwipeSlot(ItemKind kind) {
  return kind == ItemKind::SwipeContent || kind == ItemKind::SwipeLeft ||
         kind == ItemKind::SwipeRight;
}

bool verification::isKeyedRowView(ElementOp view) {
  return view && isRowKeyView(view.getItemKind()) &&
         llvm::any_of(view.getBody().front().getOps<BindOp>(),
                      [](BindOp binding) {
                        return binding.getName() == "row-key-field";
                      });
}

bool verification::isSelectedIndexProperty(ItemKind kind, llvm::StringRef name) {
  return isSelectionList(kind) && name == "selected-view-index";
}

bool verification::isContentViewport(ItemKind kind) {
  return kind == ItemKind::ScrollView || kind == ItemKind::Flickable;
}

bool verification::isViewCountProperty(ItemKind kind, llvm::StringRef name) {
  return isVirtualView(kind) && (name == "row-count" || name == "source-row-count");
}

bool verification::isViewport(ItemKind kind) {
  return isVirtualView(kind) || isContentViewport(kind);
}

bool verification::isScrollControl(ItemKind kind) {
  return kind == ItemKind::ScrollBar || kind == ItemKind::ScrollIndicator;
}

bool verification::isScrollThumbMetric(llvm::StringRef name) {
  return name == "visual-position" || name == "visual-size";
}

bool verification::isScrollStateMetric(ItemKind kind, llvm::StringRef name) {
  return (isScrollControl(kind) && name == "active") ||
         (kind == ItemKind::ScrollBar &&
          (name == "pressed" || name == "hovered"));
}

Type verification::scaleRotateType(MLIRContext *context, llvm::StringRef name) {
  return llvm::StringSwitch<Type>(name)
      .Case("active", BoolType::get(context))
      .Cases({"scale", "rotation"}, FloatType::get(context))
      .Cases({"center-x", "center-y"}, LengthType::get(context))
      .Default({});
}

Type verification::swipeType(MLIRContext *context, llvm::StringRef name) {
  return llvm::StringSwitch<Type>(name)
      .Case("swiping", BoolType::get(context))
      .Cases({"pressed-x", "pressed-y", "current-x", "current-y"}, LengthType::get(context))
      .Default({});
}

bool verification::isScrollBarExtent(llvm::StringRef name) {
  return name == "effective-scroll-bar-width" || name == "effective-scroll-bar-height";
}

bool verification::isViewportProperty(llvm::StringRef name) {
  return name == "content-x" || name == "content-y" ||
         name == "visible-width" || name == "visible-height" || isScrollBarExtent(name);
}

bool verification::isViewportOffset(ItemKind kind, llvm::StringRef name) {
  return (name == "content-y" && isViewport(kind)) ||
         (name == "content-x" && (isContentViewport(kind) || isTableView(kind)));
}

bool verification::isStaticViewport(ElementOp target) {
  for (auto current = target; current; current = current->getParentOfType<ElementOp>())
    if (!current.getBody().front().getOps<RepeatOp>().empty())
      return false;
  return true;
}

ReadOp verification::writableNavigationModelRead(ElementOp target) {
  auto kind = target.getItemKind();
  const auto templateKind = kind == ItemKind::TabBar      ? ItemKind::TabButton
                            : kind == ItemKind::TabWidget ? ItemKind::Tab
                            : kind == ItemKind::SwipeView ? ItemKind::SwipePage
                                                          : ItemKind::Invalid;
  if (templateKind == ItemKind::Invalid)
    return {};
  for (auto item : target.getBody().front().getOps<ElementOp>()) {
    if (item.getItemKind() != templateKind)
      continue;
    auto repeats = item.getBody().front().getOps<RepeatOp>();
    if (!llvm::hasSingleElement(repeats))
      continue;
    auto source = (*repeats.begin()).getInput();
    if (isa<IntListType, DateListType, StringListType, RecordListType, Hit3DListType, PhysicsContact3DListType, PhysicsHit3DListType>(source.getType()))
      return source.getDefiningOp<ReadOp>();
  }
  return {};
}

bool verification::isTimePicker(ItemKind kind) {
  return kind == ItemKind::TimePicker || kind == ItemKind::TimePickerPopup;
}

bool verification::isPickerPopup(ItemKind kind) {
  return kind == ItemKind::TimePickerPopup ||
         kind == ItemKind::DatePickerPopup ||
         kind == ItemKind::ColorPickerPopup ||
         kind == ItemKind::FontPickerPopup;
}

bool verification::isWindowOverlay(ItemKind kind) {
  return kind == ItemKind::Dialog || kind == ItemKind::Drawer ||
         kind == ItemKind::PopupWindow || isPickerPopup(kind);
}

bool verification::isNativeDialog(ItemKind kind) {
  return kind == ItemKind::FileDialog || kind == ItemKind::MessageDialog;
}

llvm::StringRef verification::comboValueTypeName(Type type) {
  return llvm::TypeSwitch<Type, llvm::StringRef>(type)
      .Case<StringType>([](auto) { return "string"; })
      .Case<IntType>([](auto) { return "int"; })
      .Case<FloatType>([](auto) { return "float"; })
      .Case<BoolType>([](auto) { return "bool"; })
      .Case<DateType>([](auto) { return "Date"; })
      .Case<TimeType>([](auto) { return "Time"; })
      .Default(llvm::StringRef{});
}

LogicalResult verification::verifyStackRoute(Operation *op, ElementOp view,
                                      Value input,
                                      llvm::StringSet<> *seen) {
  auto literal = input.getDefiningOp<LiteralOp>();
  if (!literal)
    return success();
  auto parsed = llvm::json::parse(literal.getValue());
  if (!parsed) {
    llvm::consumeError(parsed.takeError());
    return op->emitOpError("invalid StackPage route literal");
  }
  auto route = parsed->getAsString();
  if (route)
    for (auto page : view.getBody().front().getOps<ElementOp>())
      if (page.getItemKind() == ItemKind::StackPage && page.getId() == *route) {
        if (seen && !seen->insert(*route).second)
          return op->emitOpError("duplicate StackPage route ") << *route;
        return success();
      }
  return op->emitOpError("unknown StackPage route ") << literal.getValue();
}
} // namespace xrack::dialect
