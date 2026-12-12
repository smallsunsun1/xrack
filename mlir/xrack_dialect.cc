#include "mlir/xrack_dialect.h"

#include <utility>

#include "mlir/IR/Builders.h"
#include "mlir/IR/DialectImplementation.h"
#include "mlir/IR/OpImplementation.h"
#include "llvm/ADT/DenseSet.h"
#include "llvm/ADT/SmallVector.h"
#include "llvm/ADT/StringExtras.h"
#include "llvm/ADT/StringMap.h"
#include "llvm/ADT/StringSet.h"
#include "llvm/ADT/StringSwitch.h"
#include "llvm/ADT/TypeSwitch.h"
#include "llvm/Support/JSON.h"
#include "llvm/Support/raw_ostream.h"
#include <algorithm>
#include <cmath>
#include <optional>

#include "mlir/XrackDialect.cpp.inc"

#define GET_TYPEDEF_CLASSES
#include "mlir/XrackTypes.cpp.inc"

#include "mlir/XrackEnums.cpp.inc"

#define GET_ATTRDEF_CLASSES
#include "mlir/XrackAttrs.cpp.inc"

#define GET_OP_CLASSES
#include "mlir/XrackOps.cpp.inc"

namespace xrack::dialect {
using namespace ::mlir;

void XrackDialect::initialize() {
  addAttributes<
#define GET_ATTRDEF_LIST
#include "mlir/XrackAttrs.cpp.inc"
      >();
  addTypes<
#define GET_TYPEDEF_LIST
#include "mlir/XrackTypes.cpp.inc"
      >();
  addOperations<
#define GET_OP_LIST
#include "mlir/XrackOps.cpp.inc"
      >();
}

bool isExpression(Operation &op) {
  return isa<LiteralOp, ReadOp, DynamicActionOp, DynamicReadOp, LoaderMountedOp, LoaderExternalStatusOp, LoaderSceneOp, LoaderExternalSceneOp, Loader3DSceneOp, Loader3DExternalSceneOp, Loader3DProgressOp, Repeater3DSceneOp, ControlReadOp, GeometryReadOp, SceneViewQueryOp, SpatialPoseQueryOp, Camera2DQueryOp, StackReadOp, TreeQueryOp, TreeSelectionKeysOp, ListSelectionKeysOp, ViewIndexOp, ViewCountOp, ListSelectionReadOp, TableSortReadOp, TableSelectionReadOp, TableHistoryReadOp, SplitStateReadOp, SplitResizingOp, ImagePlaybackReadOp, MediaReadOp, TextAcceptsOp, TextValidityOp, WindowReadOp, WindowGeometryReadOp, WindowApplicationStateOp, CheckGroupReadOp, ActionGroupReadOp, NativeDialogReadOp, MeshLoaderReadOp, FocusReadOp, GameActionReadOp, TextSelectionReadOp, TextCommandAvailableOp, ViewportReadOp, FlickMotionReadOp, ScrollControlReadOp, ScaleRotateReadOp, SwipeReadOp, HoverReadOp, TouchAreaReadOp, ButtonPressedOp, ButtonCheckedOp, RadioCheckedOp, NavigationActiveOp, NavigationIndexOp, NavigationCountOp, ToggleStateReadOp, NumericValueReadOp, ComboStateReadOp, ComboPopupReadOp, RangePositionReadOp, ParamOp, UnaryOp, CastOp,
             Area2DReadOp, Trigger3DReadOp, GameClockReadOp, ListRowSelectedOp, StringifyOp, BinaryOp, ConcatOp, SelectOp, SolidBrushOp, GradientStopOp,
             LinearGradientOp, RadialGradientOp, ImageUrlOp, MeshUrlOp, MeshLodUrlOp, MeshLightmapUrlOp, MeshLodLightmapUrlOp, TextureUrlOp, TextureMipUrlOp, ShaderUrlOp, MaterialShaderUrlOp, SkyShaderUrlOp, InstanceTableUrlOp, ParticleShapeUrlOp, TextFileOp, EnvironmentUrlOp, ImageDimensionOp, NineSliceOp, MarkdownOp, TranslateOp, SourceDirectoryOp, LocaleOp, SystemColorSchemeOp, SystemLayoutDirectionOp, SystemIncreasedContrastOp, SystemReduceMotionOp, FormatNumberOp, ParseNumberOp, ArrayOp, IntArrayOp, DateArrayOp, Hit3DArrayOp, PointerButtonsOp, CallOp,
             RoundOp, MathFunctionOp, GeometryFunctionOp, PhysicsFunctionOp, Point2DFieldOp, Point3DFieldOp,
             ProjectedPoint3DFieldOp, SurfaceAnchor3DFieldOp, ViewRay3DFieldOp, Bounds2DFieldOp, RenderStats3DFieldOp, Bounds3DFieldOp, MeshAsset3DFieldOp, MeshNode3DFieldOp, MeshMaterial3DFieldOp, WalkResult3DOp, WalkResult3DFieldOp, Hit3DFieldOp, Instance3DFieldOp, InstanceTable3DFieldOp, TextureData2DFieldOp, TextureData3DFieldOp,
             PhysicsContact3DFieldOp, PhysicsContact3DArrayOp, PhysicsHit3DFieldOp, PhysicsHit3DArrayOp,
             Vector3DFieldOp, Vector2DFieldOp, Transform3DFieldOp, Quaternion3DFieldOp, RotationTrack3DFieldOp,
             StringFunctionOp, StringSplitOp, StringJoinOp, ColorFunctionOp, ModelCountOp, ModelIsEmptyOp, ModelAtOp, ModelSumPrefixOp, ModelNumericBoundOp, ModelNearestIndexOp, ModelIndexOfOp, FormatFixedOp, ToRatioOp, MakeRecordOp, UpdateRecordOp, DefaultRecordOp, RecordArrayOp,
             GetFieldOp, LoopParamOp, MatchEnumOp, EnumConstructOp, EnumMatchOp, EnumParameterOp, ModelFilterOp, ModelLookupOp, ModelSortByOp, SceneMeasurePathOp, KeyFieldOp, WheelFieldOp, PointerFieldOp, TouchPointFieldOp, MakeDateOp, DateFieldOp,
             DateIsValidOp, DateAddDaysOp, DateAddMonthsOp, DateWeekdayOp, DateMonthsOp, DateMonthIndexOp, DateParseIsoOp, DateIsSelectableOp,
             MakeTimeOp, TimeFieldOp, TimeParseIsoOp, TimeIsValidIsoOp, TimeFormatIsoOp, TimeInRangeOp, MakeFontOp, FontFieldOp>(op);
}

LogicalResult MeshUrlOp::verify() {
  if (getValue().empty())
    return emitOpError("requires a nonempty mesh path");
  return success();
}

LogicalResult MeshLodUrlOp::verify() {
  if (getValue().empty())
    return emitOpError("requires a nonempty mesh path");
  return success();
}

LogicalResult MeshLightmapUrlOp::verify() {
  if (getValue().empty())
    return emitOpError("requires a nonempty mesh path");
  return success();
}

LogicalResult MeshLodLightmapUrlOp::verify() {
  if (getValue().empty())
    return emitOpError("requires a nonempty mesh path");
  return success();
}

static LogicalResult verifyTextureUrl(Operation *op, llvm::StringRef value) {
  if (value.empty())
    return op->emitOpError("requires a nonempty texture path");
  if (value.contains(';')) {
    llvm::SmallVector<llvm::StringRef, 6> faces;
    value.split(faces, ';');
    if (faces.size() != 6)
      return op->emitOpError("a cubemap requires exactly six image paths");
    for (llvm::StringRef face : faces)
      if (face.empty() || face.contains("%p"))
        return op->emitOpError("cubemap face paths must be nonempty and cannot contain %p");
  }
  return success();
}

LogicalResult TextureUrlOp::verify() {
  return verifyTextureUrl(getOperation(), getValue());
}

LogicalResult TextureMipUrlOp::verify() {
  return verifyTextureUrl(getOperation(), getValue());
}

LogicalResult ShaderUrlOp::verify() {
  if (getValue().empty())
    return emitOpError("requires a nonempty shader path");
  return success();
}

LogicalResult ParticleShapeUrlOp::verify() {
  if (getValue().empty())
    return emitOpError("requires a nonempty particle shape path");
  return success();
}

LogicalResult TextFileOp::verify() {
  if (getValue().empty())
    return emitOpError("requires a nonempty text file path");
  return success();
}

LogicalResult InstanceTableUrlOp::verify() {
  if (getValue().empty())
    return emitOpError("requires a nonempty instance table path");
  return success();
}

LogicalResult MaterialShaderUrlOp::verify() {
  if (getValue().empty())
    return emitOpError("requires a nonempty material shader path");
  return success();
}

LogicalResult SkyShaderUrlOp::verify() {
  if (getValue().empty())
    return emitOpError("requires a nonempty sky shader path");
  return success();
}

LogicalResult EnvironmentUrlOp::verify() {
  if (getValue().empty())
    return emitOpError("requires a nonempty environment path");
  return success();
}

LogicalResult TranslateOp::verify() {
  if (getValue().empty() || getArgNames().size() != getArgs().size())
    return emitOpError("requires a message ID and a name for each operand");
  llvm::StringSet<> names;
  for (auto attr : getArgNames()) {
    auto name = cast<StringAttr>(attr).getValue();
    if (name.empty() || !names.insert(name).second)
      return emitOpError("translation argument names must be nonempty and unique");
  }
  return success();
}

static bool isSceneTextureSize(llvm::StringRef name) {
  return name == "effective-texture-width" || name == "effective-texture-height";
}

static bool spatialPoseOwner(ItemKind kind) {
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

static Type spatialPoseType(llvm::StringRef property, MLIRContext *ctx) {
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

static Type characterStateType(llvm::StringRef name, MLIRContext *ctx) {
  if (name == "grounded")
    return BoolType::get(ctx);
  if (name == "carried-motion")
    return Vector3DType::get(ctx);
  if (name == "body-handle" || name == "collisions" || name == "support-body" ||
      name == "air-jumps-left" || name == "air-jump-count")
    return IntType::get(ctx);
  return {};
}

static bool isSpatialPoseProperty(ItemKind kind, llvm::StringRef name, MLIRContext *ctx) {
  if (name == "screen-center")
    return kind == ItemKind::Camera2D;
  if (auto type = characterStateType(name, ctx))
    return kind == ItemKind::CharacterController3D;
  return spatialPoseOwner(kind) && (name != "bounds" || kind == ItemKind::Model3D) &&
         bool(spatialPoseType(name, ctx));
}

static Type sceneMountPropertyType(llvm::StringRef name, MLIRContext *ctx) {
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

static bool validSceneMountPlacement(Operation *op) {
  return op->getNumOperands() == 6 &&
         isa<Point3DType>(op->getOperand(0).getType()) &&
         isa<Quaternion3DType>(op->getOperand(1).getType()) &&
         isa<Vector3DType>(op->getOperand(2).getType()) &&
         isa<Point3DType>(op->getOperand(3).getType()) &&
         isa<FloatType>(op->getOperand(4).getType()) &&
         isa<BoolType>(op->getOperand(5).getType());
}

static bool geometryProperty(llvm::StringRef name) {
  return isSceneTextureSize(name) || llvm::StringSwitch<bool>(name)
      .Cases({"layout-x", "layout-y", "layout-width", "layout-height", "layout-ready", "preload-ready", "baseline-offset",
              "window-bounds-x", "window-bounds-y", "window-bounds-width", "window-bounds-height",
              "available-width", "available-height"}, true)
      .Default(false);
}

static bool isPane(ItemKind kind) {
  return kind == ItemKind::Pane || kind == ItemKind::ControlFrame;
}

static bool isTextSubmissionRule(ItemKind kind, llvm::StringRef name) {
  bool singleLine = kind == ItemKind::TextInput || kind == ItemKind::LineEdit;
  return ((singleLine || kind == ItemKind::TextEdit ||
           kind == ItemKind::TextArea) &&
          (name == "minimum-length" || name == "submit-when")) ||
         (singleLine && (name == "minimum-value" || name == "maximum-value" ||
                         name == "decimals"));
}

static bool isTextEditor(ItemKind kind) {
  return llvm::is_contained(
      std::initializer_list<ItemKind>{ItemKind::TextInput, ItemKind::LineEdit,
                            ItemKind::TextEdit, ItemKind::TextArea,
                            ItemKind::SearchField, ItemKind::ComboBox},
      kind);
}

static bool validTextEditorAppearance(ItemKind kind, llvm::StringRef name,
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

static bool isTextCommandProperty(ItemKind kind, llvm::StringRef name) {
  if (kind == ItemKind::StyledText)
    return name == "can-copy";
  return isTextEditor(kind) &&
         llvm::StringSwitch<bool>(name)
             .Cases({"can-undo", "can-redo", "can-copy", "can-cut"}, true)
             .Default(false);
}

static bool isTextSelectionProperty(ItemKind kind, llvm::StringRef name) {
  return (isTextEditor(kind) || kind == ItemKind::StyledText) &&
         llvm::StringSwitch<bool>(name)
             .Cases({"cursor-offset", "selection-start-offset",
                     "selection-end-offset", "selected-text"},
                    true)
             .Default(false);
}

static bool isWindow(ItemKind kind) {
  return kind == ItemKind::Window || kind == ItemKind::ApplicationWindow;
}

static bool validApplicationWindowBinding(ItemKind kind, llvm::StringRef name,
                                          Type type) {
  return kind != ItemKind::ApplicationWindow ||
         !llvm::StringSwitch<bool>(name)
              .Cases({"padding", "padding-left", "padding-right", "padding-top",
                      "padding-bottom", "spacing"},
                     true)
              .Default(false) ||
         isa<LengthType>(type);
}

static bool isPushButton(ItemKind kind) {
  return kind == ItemKind::Button || kind == ItemKind::ToolButton ||
         kind == ItemKind::RoundButton;
}

static bool validButtonGeometryBinding(ItemKind kind, llvm::StringRef name,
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

static bool validPaneBinding(ItemKind kind, llvm::StringRef name, Type type) {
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

static bool windowStatusProperty(llvm::StringRef name) {
  return llvm::StringSwitch<bool>(name)
      .Cases({"window-active", "minimized", "minimized-known", "maximized", "full-screen"}, true)
      .Default(false);
}

static bool windowGeometryLength(llvm::StringRef name) {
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

static Type touchAreaType(MLIRContext *context, StringRef property) {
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

static bool usesListTemplate(ItemKind kind) {
  return kind == ItemKind::ListView || kind == ItemKind::GridView;
}

static bool isSwipeSlot(ItemKind kind) {
  return kind == ItemKind::SwipeContent || kind == ItemKind::SwipeLeft ||
         kind == ItemKind::SwipeRight;
}

static bool isTableView(ItemKind kind) {
  return kind == ItemKind::TableView || kind == ItemKind::StandardTableView;
}

static bool isSelectionList(ItemKind kind) {
  return usesListTemplate(kind) || kind == ItemKind::StandardListView;
}

static bool isRowSelectionView(ItemKind kind) {
  return isSelectionList(kind) || kind == ItemKind::TreeView;
}

static bool isRowKeyView(ItemKind kind) {
  return isSelectionList(kind) || isTableView(kind);
}

static bool isKeyedRowView(ElementOp view) {
  return view && isRowKeyView(view.getItemKind()) &&
         llvm::any_of(view.getBody().front().getOps<BindOp>(),
                      [](BindOp binding) {
                        return binding.getName() == "row-key-field";
                      });
}

static bool isSelectedIndexProperty(ItemKind kind, llvm::StringRef name) {
  return isSelectionList(kind) && name == "selected-view-index";
}

static bool isVirtualView(ItemKind kind) {
  return usesListTemplate(kind) || kind == ItemKind::StandardListView ||
         isTableView(kind) || kind == ItemKind::TreeView;
}

static bool isContentViewport(ItemKind kind) {
  return kind == ItemKind::ScrollView || kind == ItemKind::Flickable;
}

static bool isViewCountProperty(ItemKind kind, llvm::StringRef name) {
  return isVirtualView(kind) && (name == "row-count" || name == "source-row-count");
}

static bool isViewport(ItemKind kind) {
  return isVirtualView(kind) || isContentViewport(kind);
}

static bool isScrollControl(ItemKind kind) {
  return kind == ItemKind::ScrollBar || kind == ItemKind::ScrollIndicator;
}

static bool isScrollThumbMetric(llvm::StringRef name) {
  return name == "visual-position" || name == "visual-size";
}

static bool isScrollStateMetric(ItemKind kind, llvm::StringRef name) {
  return (isScrollControl(kind) && name == "active") ||
         (kind == ItemKind::ScrollBar &&
          (name == "pressed" || name == "hovered"));
}

static Type scaleRotateType(MLIRContext *context, llvm::StringRef name) {
  return llvm::StringSwitch<Type>(name)
      .Case("active", BoolType::get(context))
      .Cases({"scale", "rotation"}, FloatType::get(context))
      .Cases({"center-x", "center-y"}, LengthType::get(context))
      .Default({});
}

static Type swipeType(MLIRContext *context, llvm::StringRef name) {
  return llvm::StringSwitch<Type>(name)
      .Case("swiping", BoolType::get(context))
      .Cases({"pressed-x", "pressed-y", "current-x", "current-y"}, LengthType::get(context))
      .Default({});
}

static bool isScrollBarExtent(llvm::StringRef name) {
  return name == "effective-scroll-bar-width" || name == "effective-scroll-bar-height";
}

static bool isViewportProperty(llvm::StringRef name) {
  return name == "content-x" || name == "content-y" ||
         name == "visible-width" || name == "visible-height" || isScrollBarExtent(name);
}

static bool isViewportOffset(ItemKind kind, llvm::StringRef name) {
  return (name == "content-y" && isViewport(kind)) ||
         (name == "content-x" && (isContentViewport(kind) || isTableView(kind)));
}

static bool isStaticViewport(ElementOp target) {
  for (auto current = target; current; current = current->getParentOfType<ElementOp>())
    if (!current.getBody().front().getOps<RepeatOp>().empty())
      return false;
  return true;
}

static ReadOp writableNavigationModelRead(ElementOp target) {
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

static bool isTimePicker(ItemKind kind) {
  return kind == ItemKind::TimePicker || kind == ItemKind::TimePickerPopup;
}

static bool isPickerPopup(ItemKind kind) {
  return kind == ItemKind::TimePickerPopup ||
         kind == ItemKind::DatePickerPopup ||
         kind == ItemKind::ColorPickerPopup ||
         kind == ItemKind::FontPickerPopup;
}

static bool isWindowOverlay(ItemKind kind) {
  return kind == ItemKind::Dialog || kind == ItemKind::Drawer ||
         kind == ItemKind::PopupWindow || isPickerPopup(kind);
}

static bool isNativeDialog(ItemKind kind) {
  return kind == ItemKind::FileDialog || kind == ItemKind::MessageDialog;
}

static llvm::StringRef comboValueTypeName(Type type) {
  return llvm::TypeSwitch<Type, llvm::StringRef>(type)
      .Case<StringType>([](auto) { return "string"; })
      .Case<IntType>([](auto) { return "int"; })
      .Case<FloatType>([](auto) { return "float"; })
      .Case<BoolType>([](auto) { return "bool"; })
      .Case<DateType>([](auto) { return "Date"; })
      .Case<TimeType>([](auto) { return "Time"; })
      .Default(llvm::StringRef{});
}

static LogicalResult verifyStackRoute(Operation *op, ElementOp view,
                                      Value input,
                                      llvm::StringSet<> *seen = nullptr) {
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

static bool staticPropertyOwner(Operation *op);

static bool isNavigationGroup(ItemKind kind) {
  return kind == ItemKind::TabBar || kind == ItemKind::TabWidget ||
         kind == ItemKind::SwipeView || kind == ItemKind::StackLayout;
}

static bool hasNavigationValue(ElementOp element) {
  return element && isNavigationGroup(element.getItemKind()) &&
         !element.getBody().empty() &&
         llvm::any_of(element.getBody().front(), [](Operation &child) {
           auto name = child.getAttrOfType<StringAttr>("name");
           return isa<BindOp, ControlLinkOp>(child) && name && name.getValue() == "current-value";
         });
}

static ElementOp enclosingVisualTemplate(Operation *op) {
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

static bool isVirtualItemDelegate(ElementOp element) {
  auto view = dyn_cast<ElementOp>(element->getParentOp());
  return element.getDelegate() && view &&
         (view.getItemKind() == ItemKind::ListView ||
          view.getItemKind() == ItemKind::GridView) &&
         !element.getBody().front().getOps<RepeatOp>().empty();
}

static bool isVirtualSwitchPart(ItemKind owner, ElementOp part) {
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

static ElementOp enclosingTreeRow(ElementOp element) {
  for (auto parent = dyn_cast<ElementOp>(element->getParentOp()); parent;
       parent = dyn_cast<ElementOp>(parent->getParentOp()))
    if (parent.getItemKind() == ItemKind::TreeRow)
      return parent;
  return {};
}

static bool hasStaticEditorPath(ElementOp element, ElementOp row) {
  for (; element != row; element = cast<ElementOp>(element->getParentOp())) {
    if (element.getItemKind() == ItemKind::Tooltip ||
        element.getBody().empty() ||
        !element.getBody().front().getOps<RepeatOp>().empty())
      return false;
  }
  return true;
}

static Value recordFieldBase(Value value) {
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

static bool forbiddenInTooltip(ItemKind kind) {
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

static bool focusTargetKind(ItemKind kind);

static bool validCompositionBinding(ItemKind kind, llvm::StringRef name,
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

static bool validTransformBinding(ItemKind kind, llvm::StringRef name,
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

static bool anchorTargetProperty(llvm::StringRef name) {
  return llvm::StringSwitch<bool>(name)
      .Cases({"anchor-fill", "anchor-center-in", "anchor-left", "anchor-right", "anchor-top",
              "anchor-bottom", "anchor-horizontal-center", "anchor-vertical-center", "anchor-baseline"}, true)
      .Default(false);
}

static bool anchorMarginProperty(llvm::StringRef name) {
  return llvm::StringSwitch<bool>(name)
      .Cases({"anchor-margin", "anchor-left-margin", "anchor-right-margin",
              "anchor-top-margin", "anchor-bottom-margin"}, true)
      .Default(false);
}

static bool validAnchorBinding(llvm::StringRef name, Type type) {
  if (anchorTargetProperty(name))
    return isa<StringType>(type);
  return !anchorMarginProperty(name) || isa<LengthType>(type);
}

static bool validBoxShadowBinding(ItemKind kind, llvm::StringRef name,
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

static bool validImageBinding(ItemKind kind, llvm::StringRef name, Type type) {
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

static bool nonExclusiveGroup(ElementOp element) {
  if (!element)
    return false;
  for (auto bind : element.getBody().front().getOps<BindOp>())
    if (bind.getName() == "exclusive")
      if (auto literal = bind.getInput().getDefiningOp<LiteralOp>())
        return isa<BoolType>(literal.getResult().getType()) && literal.getValue() == "false";
  return false;
}

static bool nonExclusiveButtonGroup(ElementOp element) {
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
          (name == "current-page" || name == "depth" || name == "can-go-back"))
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
      if (!handlers.insert(callback.getName()).second)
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

static RepeatOp instanceRepeat(InstanceOp instance) {
  auto repeats = instance.getBody().front().getOps<RepeatOp>();
  if (llvm::hasSingleElement(repeats))
    return *repeats.begin();
  auto row = enclosingRepeatedElement(instance);
  if (!supportsRepeatedChildInstances(row))
    return {};
  auto rowRepeats = row.getBody().front().getOps<RepeatOp>();
  return llvm::hasSingleElement(rowRepeats) ? *rowRepeats.begin() : RepeatOp{};
}

static ReadOp instanceRowModel(InstanceLinkOp link) {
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

static InstanceLinkOp clipboardTarget(ClipboardPasteOp parser) {
  auto instance = cast<InstanceOp>(parser->getParentOp());
  for (auto link : instance.getBody().front().getOps<InstanceLinkOp>())
    if (link.getName() == parser.getTarget())
      return link;
  return {};
}

static ReturnOp clipboardResult(ClipboardPasteOp parser) {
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
  const bool text =
      (kind == ItemKind::TextInput || kind == ItemKind::LineEdit ||
       kind == ItemKind::SearchField || kind == ItemKind::TextEdit ||
       kind == ItemKind::TextArea) &&
      getName() == "text" && isa<StringType>(type);
  const bool expanded = kind == ItemKind::Expander && getName() == "expanded" &&
                        isa<BoolType>(type);
  const bool checked =
      (isPushButton(kind) || kind == ItemKind::CheckBox ||
       kind == ItemKind::Switch || kind == ItemKind::MenuItem ||
       kind == ItemKind::Action || kind == ItemKind::DelayButton ||
       kind == ItemKind::GroupBox) &&
      getName() == "checked" && isa<BoolType>(type);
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
  const bool opened =
      isWindowOverlay(kind) && getName() == "open" && isa<BoolType>(type);
  const bool range =
      (((kind == ItemKind::Slider || kind == ItemKind::Dial) &&
        getName() == "value") ||
       (kind == ItemKind::ScrollBar && getName() == "position") ||
       (kind == ItemKind::RangeSlider &&
        (getName() == "lower-value" || getName() == "upper-value"))) &&
      isa<FloatType>(type);
  const bool spin = getName() == "value" &&
                    ((kind == ItemKind::SpinBox && isa<IntType>(type)) ||
                     (kind == ItemKind::DoubleSpinBox && isa<FloatType>(type)));
  const bool recordChoice = kind == ItemKind::ComboBox ||
                            kind == ItemKind::Tumbler ||
                            kind == ItemKind::PathView;
  const bool valueChoice = recordChoice || kind == ItemKind::RadioGroup ||
                           kind == ItemKind::ButtonGroup ||
                           isNavigationGroup(kind);
  const bool choice =
      ((valueChoice || kind == ItemKind::TabWidget ||
        kind == ItemKind::TabBar || kind == ItemKind::SwipeView ||
        kind == ItemKind::PageIndicator || usesListTemplate(kind) ||
        kind == ItemKind::StandardListView) &&
       getName() == "current-index" && isa<IntType>(type)) ||
      (valueChoice && getName() == "current-value" &&
       (recordChoice ? !comboValueTypeName(type).empty()
                     : isa<StringType>(type))) ||
      (kind == ItemKind::ActionGroup && getName() == "current-value" &&
       isa<StringType>(type)) ||
      ((kind == ItemKind::TreeView || isSelectionList(kind)) &&
       getName() == "current-key" && isa<IntType>(type)) ||
      (isTableView(kind) && getName() == "current-row" && isa<IntType>(type));
  const bool comboText = kind == ItemKind::ComboBox &&
                         getName() == "edit-text" && isa<StringType>(type);
  const bool calendar =
      (((kind == ItemKind::Calendar || kind == ItemKind::MonthGrid ||
         kind == ItemKind::DatePickerPopup) &&
        getName() == "date") ||
       ((kind == ItemKind::Calendar || kind == ItemKind::MonthGrid) &&
        getName() == "display-month")) &&
      isa<DateType>(type);
  const bool time = isTimePicker(kind) && getName() == "time" && isa<TimeType>(type);
  const bool color = kind == ItemKind::ColorPickerPopup &&
                     getName() == "color" && isa<ColorType>(type);
  const bool font = kind == ItemKind::FontPickerPopup && getName() == "font" &&
                    isa<FontType>(type);
  const bool swipeSide = kind == ItemKind::SwipeDelegate &&
                         getName() == "open-side" && isa<SwipeSideType>(type);
  const bool running =
      (kind == ItemKind::Timer || kind == ItemKind::FrameAnimation ||
       kind == ItemKind::GameClock) &&
      getName() == "running" && isa<BoolType>(type);
  const bool visible = kind == ItemKind::SecondaryWindow &&
                       getName() == "visible" && isa<BoolType>(type);
  const bool viewport = isViewportOffset(kind, getName()) && isa<LengthType>(type) &&
                        isStaticViewport(element);
  if ((!text && !checked && !expanded && !checkState && !range && !spin && !choice && !opened &&
       !comboText && !calendar && !time && !color && !font && !swipeSide && !running && !visible && !viewport) ||
      !getInput().getDefiningOp<ReadOp>())
    return emitOpError(
        "requires a writable property reference for the control");
  return success();
}

LogicalResult NavigateOp::verify() {
  auto *parent = (*this)->getParentOp();
  if (!isa_and_nonnull<HandlerOp, CallbackOp>(parent))
    return emitOpError("requires a handler or callback parent");
  if (auto callback = dyn_cast<CallbackOp>(parent);
      callback && callback.getPure().value_or("false") == "true")
    return emitOpError("stack navigation is not allowed in a pure callback");
  auto method = getMethod();
  const bool page = method == "push" || method == "replace" ||
                    method == "pop-to" || method == "reset";
  const bool path = method == "push-pages" || method == "reset-to";
  auto args = getArgs();
  if ((!page && !path && method != "pop") ||
      args.size() != (page || path ? 1 : 0) ||
      (page && !isa<StringType>(args.front().getType())) ||
      (path && !isa<StringListType>(args.front().getType())))
    return emitOpError("invalid StackView navigation method or arguments");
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
  auto *parent = (*this)->getParentOp();
  if (!isa_and_nonnull<HandlerOp, CallbackOp>(parent))
    return emitOpError("requires a handler or callback parent");
  if (auto callback = dyn_cast<CallbackOp>(parent);
      callback && callback.getPure().value_or("false") == "true")
    return emitOpError("media commands require an impure callback");
  auto method = getMethod();
  if ((method == "seek" && getPosition()) ||
      ((method == "play" || method == "pause" || method == "stop" || method == "go-live") && !getPosition()))
    return success();
  return emitOpError("requires play(), pause(), stop(), go-live(), or seek(float)");
}

LogicalResult PopupCommandOp::verify() {
  auto *parent = (*this)->getParentOp();
  if (!isa_and_nonnull<HandlerOp, CallbackOp>(parent))
    return emitOpError("requires a handler or callback parent");
  if (auto callback = dyn_cast<CallbackOp>(parent);
      callback && callback.getPure().value_or("false") == "true")
    return emitOpError("popup commands are not allowed in a pure callback");
  if (getOpen() != "true" && getOpen() != "false")
    return emitOpError("requires a boolean open value");
  return success();
}

static LogicalResult verifyNativeDialogOpen(Operation *op) {
  auto *parent = op->getParentOp();
  if (!isa_and_nonnull<HandlerOp, CallbackOp>(parent))
    return op->emitOpError("requires a handler or callback parent");
  if (auto callback = dyn_cast<CallbackOp>(parent);
      callback && callback.getPure().value_or("false") == "true")
    return op->emitOpError("native dialogs cannot be opened in a pure callback");
  return success();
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
  if (method == "append-text" && args.size() == 1 && isa<StringType>(args[0].getType()))
    return success();
  if (args.empty() &&
      llvm::StringSwitch<bool>(method)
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
      .Cases({"minimize", "maximize", "restore", "toggle-maximized", "toggle-full-screen"}, true)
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
  return getValue() == "has-focus" || getValue() == "focus-within"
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
        (name == "stack-index" && isa<IntType>(type)))
      return success();
    return emitOpError("requires a typed StackPage state property");
  }
  if ((name == "current-page" && isa<StringType>(type)) ||
      (name == "depth" && isa<IntType>(type)) ||
      (name == "can-go-back" && isa<BoolType>(type)))
    return success();
  return emitOpError("requires a typed StackView state property");
}

static ReadOp editableRowModel(RowLinkOp link) {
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

static LogicalResult verifyStatementBlock(Region &body, bool allowReturn) {
  for (Operation &child : body.front()) {
    if (isa<ReturnOp>(child) &&
        (!allowReturn || !isa_and_nonnull<EndOp>(child.getNextNode())))
      return child.emitOpError("must be immediately before xr.end in a callback");
    if (!isa<IfOp, ForOp, LocalOp, AssignOp, InvokeOp, EvaluateOp, LogOp, NavigateOp, TimerCommandOp, MediaCommandOp, PopupCommandOp,
             FileDialogOpenOp, NativeDialogOpenOp, WindowCloseOp, WindowCommandOp, CheckGroupCommandOp,
             SecondaryWindowCommandOp, FocusCommandOp, ButtonClickOp, ButtonToggleOp, SwipeCancelOp, TextCommandOp, ScrollCommandOp, SceneTouchOp, SceneHitTouchOp, PositionChildOp, SourceSelectionOp, TreeCommandOp, TableSortCommandOp, TableSelectionCommandOp, TableHistoryCommandOp, SplitRestoreOp, CancelFlickOp, ReturnToBoundsOp, MoveColumnOp, MoveRowOp, MoveNavigationItemOp, ModelEditOp,
             SetRowHeightOp, ReturnOp, EndOp>(child) &&
        !isExpression(child))
      return child.emitOpError("is not valid in a callback or event handler");
  }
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
    auto element = cast<ElementOp>(op->getParentOp());
    auto kind = element.getItemKind();
    auto results = body.front().getOps<ReturnOp>();
    if (kind == ItemKind::SystemTrayIcon) {
      if (handler.getName() != "clicked" || !args->empty() || !results.empty())
        return handler.emitOpError("SystemTrayIcon requires clicked() with no parameters");
    } else if (kind == ItemKind::HoverHandler) {
      auto name = handler.getName();
      if ((name != "entered" && name != "moved" && name != "exited") ||
          !args->empty() || !results.empty())
        return handler.emitOpError("requires a zero-argument hover event");
    } else if (kind == ItemKind::SwipeGestureHandler) {
      auto name = handler.getName();
      if ((name != "moved" && name != "swiped" && name != "cancelled") ||
          !args->empty() || !results.empty())
        return handler.emitOpError("requires a zero-argument swipe gesture event");
    } else if (kind == ItemKind::ScaleRotateGestureHandler) {
      auto name = handler.getName();
      if ((name != "started" && name != "updated" && name != "ended" && name != "cancelled") ||
          !args->empty() || !results.empty())
        return handler.emitOpError("requires a zero-argument scale/rotate gesture event");
    } else if (handler.getName() == "current-cell-changed") {
      if (!isTableView(kind) || args->size() != 2 || !results.empty() ||
          !llvm::all_of(*args, [](const llvm::json::Value &value) {
            auto *arg = value.getAsObject();
            return arg && arg->getString("ty") == "int" && arg->getString("name");
          }))
        return handler.emitOpError("requires current-cell-changed(int, int) on a table");
    } else if (handler.getName() == "tab-close-requested") {
      if ((kind != ItemKind::TabBar && kind != ItemKind::TabWidget) ||
          args->size() != 2 || !results.empty())
        return handler.emitOpError("requires tab-close-requested(int, string) on a tab container");
      auto index = (*args)[0].getAsObject();
      auto value = (*args)[1].getAsObject();
      if (!index || index->getString("ty") != "int" || !index->getString("name") ||
          !value || value->getString("ty") != "string" || !value->getString("name"))
        return handler.emitOpError("requires tab-close-requested(int, string) on a tab container");
    } else if (handler.getName() == "tab-moved" ||
               handler.getName() == "page-moved") {
      bool matchingKind =
          handler.getName() == "tab-moved"
              ? kind == ItemKind::TabBar || kind == ItemKind::TabWidget
              : kind == ItemKind::SwipeView;
      if (!matchingKind || args->size() != 2 || !results.empty() ||
          llvm::any_of(*args, [](const llvm::json::Value &arg) {
            auto *item = arg.getAsObject();
            return !item || item->getString("ty") != "int" || !item->getString("name");
          }))
        return handler.emitOpError("requires tab-moved(int, int) on a tab control or page-moved(int, int) on SwipeView");
    } else if (handler.getName() == "column-moved" ||
               handler.getName() == "row-moved") {
      if (!isTableView(kind) || args->size() != (handler.getName() == "row-moved" ? 3 : 2) || !results.empty() ||
          !llvm::all_of(*args, [](const llvm::json::Value &value) {
            auto *arg = value.getAsObject();
            return arg && arg->getString("ty") == "int" && arg->getString("name");
          }))
        return handler.emitOpError(handler.getName() == "row-moved"
            ? "requires row-moved(int, int, int) on a table"
            : "requires column-moved(int, int) on a table");
    } else if (handler.getName() == "scrolled") {
      if (!isViewport(kind) || kind == ItemKind::Flickable || !args->empty() ||
          !results.empty())
        return handler.emitOpError("requires scrolled() on a scrollable element");
    } else if (handler.getName() == "flicked") {
      if (kind != ItemKind::Flickable || !args->empty() || !results.empty())
        return handler.emitOpError("requires flicked() on Flickable");
    } else if (handler.getName() == "refresh-requested") {
      if (!isViewport(kind) || !args->empty() || !results.empty())
        return handler.emitOpError("requires refresh-requested() on a viewport");
    } else if (handler.getName() == "close-requested") {
      if (!isWindow(kind) || !isa<ComponentOp>(element->getParentOp()))
        return handler.emitOpError("close-requested requires the component's root Window");
      if (!args->empty() || !llvm::hasSingleElement(results) ||
          !isa<BoolType>((*results.begin()).getInput().getType()))
        return handler.emitOpError("close-requested requires no parameters and a bool result");
    } else if (handler.getName() == "application-state-changed") {
      auto *state = args->size() == 1 ? args->front().getAsObject() : nullptr;
      if (!isWindow(kind) || !isa<ComponentOp>(element->getParentOp()) ||
          !state || state->getString("ty") != "ApplicationState" ||
          !state->getString("name") || !results.empty())
        return handler.emitOpError("requires application-state-changed(ApplicationState) on the root Window");
    } else if (handler.getName() == "leave-requested") {
      auto *destination = args->size() == 2 ? args->front().getAsObject() : nullptr;
      auto *removing = args->size() == 2 ? args->back().getAsObject() : nullptr;
      if (kind != ItemKind::StackPage || !destination || !removing ||
          destination->getString("ty") != "string" ||
          !destination->getString("name") ||
          removing->getString("ty") != "bool" || !removing->getString("name") ||
          !llvm::hasSingleElement(results) ||
          !isa<BoolType>((*results.begin()).getInput().getType()))
        return handler.emitOpError("StackPage requires leave-requested(string, bool) -> bool");
    } else if (llvm::StringSwitch<bool>(handler.getName())
                   .Cases({"capture-key-pressed", "capture-key-released",
                           "key-pressed", "key-released"},
                          true)
                   .Default(false)) {
      auto *arg = args->size() == 1 ? args->front().getAsObject() : nullptr;
      if ((kind != ItemKind::FocusScope && kind != ItemKind::CustomItem) ||
          !arg || arg->getString("ty") != "KeyEvent" ||
          !arg->getString("name") || !llvm::hasSingleElement(results) ||
          !isa<EventResultType>((*results.begin()).getInput().getType()))
        return handler.emitOpError("FocusScope key handlers require (KeyEvent) -> EventResult");
    } else if (handler.getName() == "pointer-event") {
      auto *arg = args->size() == 1 ? args->front().getAsObject() : nullptr;
      if ((kind != ItemKind::TouchArea && kind != ItemKind::CustomItem) ||
          !arg || arg->getString("ty") != "PointerEvent" ||
          !arg->getString("name") || !results.empty())
        return handler.emitOpError("TouchArea requires pointer-event(PointerEvent)");
    } else if (handler.getName() == "hit-test") {
      auto *arg = args->size() == 1 ? args->front().getAsObject() : nullptr;
      if (kind != ItemKind::TouchArea || !arg ||
          arg->getString("ty") != "point2d" || !arg->getString("name") ||
          !llvm::hasSingleElement(results) ||
          !isa<BoolType>((*results.begin()).getInput().getType()))
        return handler.emitOpError("TouchArea requires hit-test(point2d) -> bool");
    } else if (isPushButton(kind) && (handler.getName() == "pressed" ||
                                      handler.getName() == "released" ||
                                      handler.getName() == "canceled" ||
                                      handler.getName() == "toggled")) {
      if (!args->empty() || !results.empty())
        return handler.emitOpError("requires a zero-argument button event");
    } else if (handler.getName() == "press-and-hold") {
      if ((kind != ItemKind::TouchArea && kind != ItemKind::CustomItem &&
           !isPushButton(kind)) ||
          !args->empty() || !results.empty())
        return handler.emitOpError("requires press-and-hold() on TouchArea or a push button");
    } else if (handler.getName() == "double-clicked") {
      if ((kind != ItemKind::TouchArea && kind != ItemKind::CustomItem &&
           !isPushButton(kind)) ||
          !args->empty() || !results.empty())
        return handler.emitOpError("requires double-clicked() on TouchArea or a push button");
    } else if (handler.getName() == "moved") {
      if ((kind != ItemKind::TouchArea && kind != ItemKind::CustomItem) ||
          !args->empty() || !results.empty())
        return handler.emitOpError("requires a zero-argument TouchArea event");
    } else if (handler.getName() == "wheel" ||
               handler.getName() == "scroll-event") {
      const bool wheel = handler.getName() == "wheel";
      auto *arg = args->size() == 1 ? args->front().getAsObject() : nullptr;
      if ((wheel
               ? kind != ItemKind::WheelHandler
               : kind != ItemKind::TouchArea && kind != ItemKind::CustomItem) ||
          !arg || arg->getString("ty") != "WheelEvent" ||
          !arg->getString("name") || !llvm::hasSingleElement(results) ||
          !isa<EventResultType>((*results.begin()).getInput().getType()))
        return handler.emitOpError(wheel
            ? "WheelHandler requires wheel(WheelEvent) -> EventResult"
            : "TouchArea requires scroll-event(WheelEvent) -> EventResult");
    } else if (!results.empty()) {
      return handler.emitOpError(isWindow(kind)
          ? "only close-requested may return a value on Window"
          : "this event cannot return a value");
    }
    auto argIs = [&](size_t index, llvm::StringRef type) {
      if (index >= args->size()) return false;
      auto *arg = (*args)[index].getAsObject();
      return arg && arg->getString("name") && arg->getString("ty") == type;
    };
    if (llvm::StringSwitch<bool>(handler.getName())
            .Cases({"focus-gained", "focus-lost", "focus-changed-event", "focus-within-changed"}, true)
            .Default(false)) {
      bool within = handler.getName() == "focus-within-changed";
      if ((kind != ItemKind::FocusScope && kind != ItemKind::CustomItem) ||
          args->size() != (within ? 2u : 1u) ||
          !argIs(within ? 1 : 0, "FocusReason") ||
          (within && !argIs(0, "bool")))
        return handler.emitOpError("incorrect FocusScope focus event signature");
    }
    if (kind == ItemKind::StyledText || handler.getName() == "link-activated") {
      auto *arg = args->size() == 1 ? args->front().getAsObject() : nullptr;
      if (kind != ItemKind::StyledText ||
          handler.getName() != "link-activated" || !arg ||
          arg->getString("ty") != "string" || !arg->getString("name"))
        return handler.emitOpError("StyledText requires link-activated(string)");
    }
    if (kind == ItemKind::AnimatedImage &&
        (handler.getName() != "finished" || !args->empty()))
      return handler.emitOpError("AnimatedImage requires finished() without parameters");
    if (handler.getName() == "gamepad-changed") {
      if (!isWindow(kind) || !isa<ComponentOp>(element->getParentOp()))
        return handler.emitOpError("gamepad-changed requires the component's root Window");
      if (args->size() != 7 || !results.empty() || !argIs(0, "int") ||
          !argIs(1, "bool") || !argIs(2, "vector3d") ||
          !argIs(3, "vector3d") || !argIs(4, "int") ||
          !argIs(5, "float") || !argIs(6, "float"))
        return handler.emitOpError("invalid gamepad-changed signature");
    }
    if (kind == ItemKind::Rectangle && handler.getName() == "canvas-frame-result" &&
        (args->size() != 6 || !argIs(0, "int") || !argIs(1, "texturedata2d") ||
         !argIs(2, "string") || !argIs(3, "length") || !argIs(4, "string") || !argIs(5, "image")))
      return handler.emitOpError("Canvas frame result has an invalid signature");
    const bool sensorTransition = handler.getName() == "trigger-entered" ||
                                  handler.getName() == "trigger-exited";
    const bool contactTransition = handler.getName() == "contact-entered" ||
                                   handler.getName() == "contact-exited" ||
                                   handler.getName() == "entered-trigger-body" ||
                                   handler.getName() == "exited-trigger-body";
    if ((sensorTransition || contactTransition) &&
        (args->size() != 1 || !argIs(0, "int") || !results.empty() ||
         (kind != ItemKind::RigidBody3D &&
          !(sensorTransition && kind == ItemKind::Trigger3D) &&
          !(contactTransition && kind == ItemKind::CharacterController3D))))
      return handler.emitOpError("physics transition requires one body handle on a compatible physics node");
    if (handler.getName() == "body-contact" &&
        ((kind != ItemKind::RigidBody3D && kind != ItemKind::CharacterController3D) ||
         args->size() != 2 || !argIs(0, "int") || !argIs(1, "[physicscontact3d]") || !results.empty()))
      return handler.emitOpError("body-contact requires a body handle and a list of contact points");
    if (handler.getName() == "area-entered" || handler.getName() == "area-exited" ||
        handler.getName() == "area-crossed") {
      const bool crossingFraction = handler.getName() == "area-crossed" &&
                                    args->size() == 3 && argIs(2, "float");
      if (kind != ItemKind::Area2D || (args->size() != 2 && !crossingFraction) ||
          !argIs(0, "string") || !argIs(1, "int") || !results.empty())
        return handler.emitOpError("Area2D event requires a tag, an instance handle and an optional crossing fraction");
    }
    if (handler.getName() == "shape-hit" &&
        (kind != ItemKind::CharacterController3D || args->size() != 4 || !argIs(0, "int") ||
         !argIs(1, "point3d") || !argIs(2, "vector3d") || !argIs(3, "vector3d") || !results.empty()))
      return handler.emitOpError("shape-hit requires a character body handle, point, impulse, and normal");
    if (kind == ItemKind::Timer &&
        (handler.getName() != "triggered" || !args->empty()))
      return handler.emitOpError("Timer requires triggered() without parameters");
    if (kind == ItemKind::GameClock &&
        (handler.getName() != "step" || args->size() != 3 || !argIs(0, "float") ||
         !argIs(1, "float") || !argIs(2, "int")))
      return handler.emitOpError("GameClock requires step(float, float, int)");
    if (kind == ItemKind::FrameAnimation &&
        (handler.getName() != "triggered" || args->size() != 3 ||
         !argIs(0, "float") || !argIs(1, "float") || !argIs(2, "int")))
      return handler.emitOpError("FrameAnimation requires triggered(float, float, int)");
    if (kind == ItemKind::SplitView &&
        (!args->empty() || handler.getName() != "resized"))
      return handler.emitOpError(
          "SplitView requires resized() without parameters");
    if (kind == ItemKind::Dialog &&
        (!args->empty() || !llvm::StringSwitch<bool>(handler.getName())
                                .Cases({"accepted", "rejected", "applied",
                                        "reset", "help-requested", "discarded"},
                                       true)
                                .Default(false)))
      return handler.emitOpError(
          "requires a dialog event without parameters");
    if ((kind == ItemKind::Drawer || kind == ItemKind::PopupWindow) &&
        (!args->empty() ||
         (handler.getName() != "opened" && handler.getName() != "closed")))
      return handler.emitOpError(
          "Drawer requires opened() or closed() without parameters");
    if ((kind == ItemKind::MenuItem || kind == ItemKind::Action ||
         kind == ItemKind::DelayButton) &&
        (!args->empty() || handler.getName() != "activated"))
      return handler.emitOpError("requires activated() without parameters");
    if (kind == ItemKind::ActionGroup) {
      auto *arg = args->size() == 1 ? args->front().getAsObject() : nullptr;
      if (handler.getName() != "activated" || !arg || !arg->getString("name") ||
          arg->getString("ty") != "string" || !results.empty())
        return handler.emitOpError("requires activated(string) on an ActionGroup");
    }
    if (kind == ItemKind::Shortcut &&
        (!args->empty() || (handler.getName() != "activated" &&
                            handler.getName() != "activated-ambiguously")))
      return handler.emitOpError("Shortcut requires an activation handler without parameters");
    if (kind == ItemKind::FileDialog) {
      auto name = handler.getName();
      auto *arg = args->size() == 1 ? args->front().getAsObject() : nullptr;
      if (!((name == "canceled" || name == "exported") && args->empty()) &&
          !(arg && arg->getString("name") &&
            ((name == "accepted" && arg->getString("ty") == "[string]") ||
             (name == "failed" && arg->getString("ty") == "string"))))
        return handler.emitOpError("FileDialog requires accepted([string]), exported(), canceled() or failed(string)");
    }
    if (kind == ItemKind::MessageDialog) {
      auto name = handler.getName();
      auto *arg = args->size() == 1 ? args->front().getAsObject() : nullptr;
      if (!((name == "accepted" || name == "rejected") && args->empty()) &&
          !(arg && arg->getString("name") &&
            ((name == "finished" && arg->getString("ty") == "StandardButtonKind") ||
             (name == "failed" && arg->getString("ty") == "string"))))
        return handler.emitOpError("invalid MessageDialog result handler or signature");
    }
    if (kind == ItemKind::Expander) {
      auto *arg = args->size() == 1 ? args->front().getAsObject() : nullptr;
      if (handler.getName() != "expanded-changed" || !arg ||
          arg->getString("ty") != "bool" || !arg->getString("name"))
        return handler.emitOpError("Expander requires expanded-changed(bool)");
    }
    if (kind == ItemKind::GroupBox) {
      auto *arg = args->size() == 1 ? args->front().getAsObject() : nullptr;
      if (handler.getName() != "toggled" || !arg ||
          arg->getString("ty") != "bool" || !arg->getString("name"))
        return handler.emitOpError("GroupBox requires toggled(bool)");
    }
    if (kind == ItemKind::CheckBox) {
      auto name = handler.getName();
      auto *arg = args->size() == 1 ? args->front().getAsObject() : nullptr;
      if (!(name == "toggled" && args->empty()) &&
          !(name == "check-state-changed" && arg &&
            arg->getString("ty") == "CheckState" && arg->getString("name")))
        return handler.emitOpError("CheckBox requires toggled() or check-state-changed(CheckState)");
    }
    const bool multiline =
        kind == ItemKind::TextEdit || kind == ItemKind::TextArea;
    const bool table = isTableView(kind);
    const bool tree = kind == ItemKind::TreeView;
    if (kind == ItemKind::RangeSlider) {
      auto valid = [](const llvm::json::Value &value) {
        auto *arg = value.getAsObject();
        return arg && arg->getString("ty") == "float" && arg->getString("name");
      };
      if ((handler.getName() != "changed" && handler.getName() != "released") ||
          args->size() != 2 || !llvm::all_of(*args, valid))
        return handler.emitOpError("RangeSlider requires two float parameters");
    }
    if (kind == ItemKind::DynamicContainer &&
        (handler.getName() != "mounted" || !args->empty()))
      return handler.emitOpError("DynamicContainer requires mounted()");
    if ((kind == ItemKind::Loader || kind == ItemKind::Loader3D) &&
        (handler.getName() != "loaded" || !args->empty()))
      return handler.emitOpError("Loader requires loaded()");
    if (kind == ItemKind::StackPage && handler.getName() != "leave-requested" &&
        (!llvm::StringSwitch<bool>(handler.getName())
              .Cases({"activated", "deactivated", "removed"}, true)
              .Default(false) ||
         !args->empty()))
      return handler.emitOpError("invalid StackPage lifecycle event or signature");
    if (kind == ItemKind::StackView) {
      auto *page = args->size() == 2 ? args->front().getAsObject() : nullptr;
      auto *depth = args->size() == 2 ? args->back().getAsObject() : nullptr;
      if (handler.getName() != "changed" || !page || !depth ||
          page->getString("ty") != "string" ||
          depth->getString("ty") != "int" || !page->getString("name") ||
          !depth->getString("name"))
        return handler.emitOpError("StackView requires changed(string, int)");
    }
    if (kind == ItemKind::SwipeDelegate) {
      auto *arg = args->size() == 1 ? args->front().getAsObject() : nullptr;
      if (!(handler.getName() == "clicked" && args->empty()) &&
          !((handler.getName() == "changed" || handler.getName() == "full-swiped") &&
            arg && arg->getString("ty") == "SwipeSide" && arg->getString("name")))
        return handler.emitOpError("SwipeDelegate requires clicked(), changed(SwipeSide), or full-swiped(SwipeSide)");
    }
    if (handler.getName() == "full-swiped" && kind != ItemKind::SwipeDelegate)
      return handler.emitOpError("full-swiped requires a SwipeDelegate");
    if (handler.getName() == "files-failed" && kind != ItemKind::DropArea)
      return handler.emitOpError("files-failed requires a DropArea");
    if (kind == ItemKind::DragArea || kind == ItemKind::DropArea) {
      auto name = handler.getName();
      auto argIs = [&](size_t index, llvm::StringRef type) {
        if (index >= args->size())
          return false;
        auto *arg = (*args)[index].getAsObject();
        return arg && arg->getString("ty") == type && arg->getString("name");
      };
      bool valid =
          kind == ItemKind::DragArea
              ? (name == "drag-started" && args->empty()) ||
                    (name == "drag-finished" && args->size() == 1 &&
                     argIs(0, "DragAction"))
              : (name == "exited" && args->empty()) ||
                    ((name == "entered" || name == "dropped") &&
                     args->size() == 2 && argIs(0, "string") &&
                     argIs(1, "DragAction")) ||
                    ((name == "files-entered" || name == "files-dropped") &&
                     args->size() == 1 && argIs(0, "[string]")) ||
                    (name == "files-failed" && args->size() == 1 &&
                     argIs(0, "string")) ||
                    (name == "position-changed" && args->size() == 2 &&
                     argIs(0, "length") && argIs(1, "length"));
      if (!valid)
        return handler.emitOpError("invalid drag-and-drop event or signature");
    }
    if (kind == ItemKind::TimePicker || isPickerPopup(kind)) {
      auto name = handler.getName();
      auto *arg = args->size() == 1 ? args->front().getAsObject() : nullptr;
      auto type = ([&]() -> llvm::StringRef {
        switch (kind) {
        case ItemKind::DatePickerPopup:
          return "Date";
        case ItemKind::ColorPickerPopup:
          return "color";
        case ItemKind::FontPickerPopup:
          return "Font";
        default:
          return "Time";
        }
      })();
      if (!(isPickerPopup(kind) && name == "canceled" && args->empty()) &&
          !((kind == ItemKind::TimePicker ? name == "changed"
                                          : name == "accepted") &&
            arg && arg->getString("ty") == type && arg->getString("name")))
        return handler.emitOpError("invalid picker event or signature");
    }
    if (handler.getName() == "editing-finished") {
      auto *text = args->size() == 2 ? (*args)[0].getAsObject() : nullptr;
      auto *acceptable = args->size() == 2 ? (*args)[1].getAsObject() : nullptr;
      if (!(kind == ItemKind::TextInput || kind == ItemKind::LineEdit ||
            kind == ItemKind::ComboBox || multiline) ||
          !text || text->getString("ty") != "string" ||
          !text->getString("name") || !acceptable ||
          acceptable->getString("ty") != "bool" ||
          !acceptable->getString("name"))
        return handler.emitOpError("editing-finished requires (string, bool) on a text editor");
    }
    const bool scalarRange = kind == ItemKind::Slider ||
                             kind == ItemKind::Dial ||
                             kind == ItemKind::ScrollBar;
    const bool calendar =
        kind == ItemKind::Calendar || kind == ItemKind::MonthGrid;
    const bool search = kind == ItemKind::SearchField;
    const bool spin =
        kind == ItemKind::SpinBox || kind == ItemKind::DoubleSpinBox;
    const bool indexView =
        kind == ItemKind::TabWidget || kind == ItemKind::TabBar ||
        kind == ItemKind::SwipeView || kind == ItemKind::PageIndicator ||
        usesListTemplate(kind) || kind == ItemKind::StandardListView ||
        kind == ItemKind::Tumbler || kind == ItemKind::PathView;
    if (handler.getName() != "scrolled" &&
        handler.getName() != "refresh-requested" &&
        handler.getName() != "editing-finished" &&
        handler.getName() != "column-moved" &&
        !((kind == ItemKind::Tumbler || kind == ItemKind::PathView) &&
          handler.getName() == "value-selected") &&
        handler.getName() != "tab-close-requested" &&
        handler.getName() != "tab-moved" && handler.getName() != "page-moved" &&
        handler.getName() != "row-moved" &&
        handler.getName() != "current-cell-changed" &&
        (scalarRange || spin ||
         (kind == ItemKind::ComboBox &&
          handler.getName() != "value-selected") ||
         table || kind == ItemKind::RadioGroup ||
         kind == ItemKind::ButtonGroup || indexView || multiline || tree ||
         calendar || search)) {
      auto *arg = args->size() == 1 ? args->front().getAsObject() : nullptr;
      auto name = handler.getName();
      auto type = calendar                                           ? "Date"
                  : (scalarRange || kind == ItemKind::DoubleSpinBox) ? "float"
                  : (kind == ItemKind::SpinBox || indexView || table || tree)
                      ? "int"
                      : "string";
      const bool known =
          calendar ? name == "changed" || name == "month-changed" ||
                         (kind == ItemKind::MonthGrid && name == "activated")
          : search ? name == "accepted" || name == "edited" ||
                         name == "selected" || name == "search-triggered"
          : scalarRange ? name == "changed" || (kind != ItemKind::ScrollBar &&
                                                name == "released")
          : (spin || multiline) ? name == "edited"
          : kind == ItemKind::ComboBox
              ? name == "selected" || name == "edited" || name == "accepted"
          : indexView ? name == "changed" || (isSelectionList(kind) &&
                                              name == "selection-changed")
          : tree      ? name == "changed" || name == "expanded" ||
                       name == "collapsed" || name == "selection-changed"
          : table
              ? name == "current-row-changed" || name == "selection-changed" ||
                    name == "sort-ascending" || name == "sort-descending"
              : name == "selected";
      if (!known || !arg || arg->getString("ty") != type ||
          !arg->getString("name"))
        return handler.emitOpError("control event requires one ")
               << type << " parameter";
    }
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

LogicalResult MathFunctionOp::verify() {
  auto operation = getValue();
  bool scalar = llvm::StringSwitch<bool>(operation)
                    .Cases({"sign", "sqrt", "pow", "exp", "ln", "log", "sin",
                            "cos", "tan", "asin", "acos", "atan", "atan2",
                            "hypot", "to-radians", "to-degrees", "is-finite"}, true)
                    .Default(false);
  unsigned arity = llvm::StringSwitch<unsigned>(operation)
                       .Case("clamp", 3)
                       .Cases({"min", "max", "mod", "pow", "log", "atan2", "hypot",
                               "bit-and", "bit-or"}, 2)
                       .Cases({"abs", "floor", "ceil"}, 1)
                       .Default(scalar ? 1 : 0);
  if (!arity || getInputs().size() != arity)
    return emitOpError("unknown math function or wrong argument count");
  Type input = getInputs().front().getType();
  Type result = getResult().getType();
  if (!llvm::all_of(getInputs(), [&](Value value) { return value.getType() == input; }))
    return emitOpError("expected matching argument types");
  if (operation == "floor" || operation == "ceil") {
    if (!isa<FloatType>(input) || !isa<IntType>(result))
      return emitOpError("expected float input and int result");
  } else if (operation == "bit-and" || operation == "bit-or") {
    if (!isa<IntType>(input) || !isa<IntType>(result))
      return emitOpError("expected int inputs and result");
  } else if (scalar) {
    if (!isa<FloatType>(input) ||
        (operation == "is-finite" ? !isa<BoolType>(result) : input != result))
      return emitOpError("invalid scalar math argument or result type");
  } else if (input != result) {
    return emitOpError("expected matching argument and result types");
  }
  return success();
}

void GeometryFunctionOp::getEffects(
    llvm::SmallVectorImpl<MemoryEffects::EffectInstance> &effects) {
  // Asset catalogs and navigation paths return editable, detached model snapshots.
  if (isa<StringListType>(getResult().getType()) || getValue() == "tile-find-path" ||
      getValue() == "tile-find-linked-path" || getValue() == "tile-find-stage-route" ||
      getValue() == "tile-flow-field" || getValue() == "tile-plan-traffic" ||
      getValue() == "tile-reach-costs" ||
      getValue() == "tile-visible-cells" ||
      getValue() == "find-navigation-path-3d")
    effects.emplace_back(MemoryEffects::Allocate::get(), cast<OpResult>(getResult()));
  if (getValue() == "tile-visibility-path" || getValue() == "tile-visible-cells" ||
      getValue() == "tile-fog-texture" || getValue() == "tile-line-of-sight" ||
      getValue() == "canvas-text-width" || getValue() == "canvas-text-outline" ||
      getValue() == "canvas-image-data" || getValue() == "canvas-image-url" ||
      getValue() == "canvas-frame-timestamp" || getValue() == "canvas-frame-cutoff" ||
      getValue() == "canvas-pin-source" || getValue() == "canvas-source-item-size")
    effects.emplace_back(MemoryEffects::Read::get());
  if (getValue() == "canvas-save" || getValue() == "canvas-frame-handle" ||
      getValue() == "canvas-pin-source")
    effects.emplace_back(MemoryEffects::Write::get());
  if (getValue() == "canvas-image-data" || getValue() == "texture-transparent" ||
      getValue() == "canvas-put-image-region")
    effects.emplace_back(MemoryEffects::Allocate::get(), cast<OpResult>(getResult()));
  // Scene queries read mutable models, including nested vertex and index
  // tables. An unchanged SSA model handle does not imply unchanged geometry.
  if (llvm::any_of(getInputs(), [](Value input) {
        return isa<RecordListType, IntListType, PhysicsWorld3DType>(input.getType());
      }))
    effects.emplace_back(MemoryEffects::Read::get());
}

static bool physicsUsesShapeList(llvm::StringRef operation) {
  return operation == "add-body" || operation == "add-kinematic-body" ||
         operation == "add-trigger" || operation == "shape-cast" ||
         operation == "shape-cast-all" || operation == "shape-overlap";
}

static bool physicsSyncsJoints(llvm::StringRef operation) {
  return operation == "sync-scene" || operation == "sync-owned-scene";
}

static bool physicsSyncsBodies(llvm::StringRef operation) {
  return operation == "sync-bodies" || operation == "sync-owned-bodies" ||
         physicsSyncsJoints(operation);
}

static bool writesPhysics(llvm::StringRef operation) {
  return llvm::StringSwitch<bool>(operation)
             .Cases({"add-box", "add-sphere", "add-kinematic-box", "add-box-trigger",
                     "add-body", "add-kinematic-body", "add-trigger", "sync-bodies", "sync-owned-bodies",
                     "sync-scene", "sync-owned-scene",
                     "set-kinematic-target", "set-kinematic-target-with-pivot", "set-kinematic",
                     "set-collision-filter", "set-contact-reports", "set-contact-events", "set-kinematic-contact-reports",
                     "add-fixed-joint", "add-spherical-joint", "add-revolute-joint",
                     "add-prismatic-joint", "add-distance-joint", "set-joint-limits",
                     "set-joint-motor", "set-joint-position-motor", "set-joint-break-impulse",
                     "remove-joint", "step",
                     "apply-impulse", "remove", "clear",
                     "advance", "advance-realtime", "set-running", "set-time-scale", "set-pose-interpolation",
                     "set-ccd-substeps", "set-body-ccd", "set-soft-ccd", "set-length-unit",
                     "set-gravity", "use-character-world-gravity",
                     "apply-force", "apply-force-at", "apply-buoyancy", "set-force-fields", "apply-torque", "set-continuous-load",
                     "clear-forces", "apply-impulse-at", "apply-torque-impulse",
                     "set-linear-velocity", "set-angular-velocity", "reset-body", "restore-motion",
                     "restore-group-motion", "warp-body",
                     "set-gravity-scale", "set-damping", "set-axis-locks", "set-material",
                     "set-mass", "set-density", "use-default-density", "set-default-density",
                     "set-mass-properties", "set-inertia-matrix",
                     "add-character", "set-character-movement", "set-character-gravity",
                     "set-character-mid-air-control", "set-character-inherit-platform-velocity",
                     "set-character-shape", "set-character-climbing", "set-character-options", "set-character-wall-options",
                     "jump-character", "request-character-jump", "release-character-jump",
                     "set-character-air-jumps",
                     "teleport-character", "set-character-hit-reports"}, true)
             .Default(false);
}

void PhysicsFunctionOp::getEffects(
    llvm::SmallVectorImpl<MemoryEffects::EffectInstance> &effects) {
  if (getValue() == "new")
    effects.emplace_back(MemoryEffects::Allocate::get(), cast<OpResult>(getResult()));
  else if (writesPhysics(getValue())) {
    if (physicsUsesShapeList(getValue()) || physicsSyncsBodies(getValue()) ||
        getValue() == "apply-buoyancy" ||
        getValue() == "set-force-fields" || getValue() == "restore-motion" ||
        getValue() == "restore-group-motion" || getValue() == "warp-body")
      effects.emplace_back(MemoryEffects::Read::get());
    effects.emplace_back(MemoryEffects::Write::get());
  } else
    effects.emplace_back(MemoryEffects::Read::get());
}

LogicalResult PhysicsFunctionOp::verify() {
  auto operation = getValue();
  Type world = PhysicsWorld3DType::get(getContext());
  Type point = Point3DType::get(getContext());
  Type vector = Vector3DType::get(getContext());
  Type number = FloatType::get(getContext());
  Type integer = IntType::get(getContext());
  Type result = BoolType::get(getContext());
  SmallVector<Type> expected;
  if (operation == "new") {
    expected = {vector, number};
    result = world;
  } else if (operation == "add-box" || operation == "add-sphere") {
    expected = {world, point, operation == "add-box" ? vector : number, number, number, number};
    result = integer;
  } else if (operation == "add-kinematic-box") {
    expected = {world, point, vector, vector, number, number};
    result = integer;
  } else if (operation == "add-box-trigger") {
    expected = {world, point, vector, vector};
    result = integer;
  } else if (operation == "add-character") {
    expected = {world, point, number, number};
    result = integer;
  } else if (operation == "body-by-id" || operation == "joint-by-id") {
    expected = {world, StringType::get(getContext())};
    if (getInputs().size() == 3)
      expected.push_back(StringType::get(getContext()));
    result = integer;
  } else if (operation == "sync-bodies" || operation == "sync-owned-bodies") {
    if (getInputs().size() < 2 || !isa<RecordListType>(getInputs()[1].getType()))
      return emitOpError("expected a body declaration record list");
    expected = {world, getInputs()[1].getType()};
    if (operation == "sync-owned-bodies" || getInputs().size() == 3)
      expected.push_back(StringType::get(getContext()));
  } else if (operation == "restore-motion") {
    if (getInputs().size() != 2 || !isa<RecordListType>(getInputs()[1].getType()))
      return emitOpError("expected a rigid body motion record list");
    expected = {world, getInputs()[1].getType()};
  } else if (operation == "capture-group-motion") {
    expected = {world, StringType::get(getContext())};
    result = StringListType::get(getContext());
  } else if (operation == "restore-group-motion") {
    expected = {world, StringType::get(getContext()), StringListType::get(getContext())};
  } else if (physicsSyncsJoints(operation)) {
    if (getInputs().size() < 3 || !isa<RecordListType>(getInputs()[1].getType()) ||
        !isa<RecordListType>(getInputs()[2].getType()))
      return emitOpError("expected body and joint declaration record lists");
    expected = {world, getInputs()[1].getType(), getInputs()[2].getType()};
    if (operation == "sync-owned-scene" || getInputs().size() == 4)
      expected.push_back(StringType::get(getContext()));
  } else if (physicsUsesShapeList(operation)) {
    if (getInputs().size() < 4 || !isa<RecordListType>(getInputs()[3].getType()))
      return emitOpError("expected a collision shape record list");
    expected = {world, point, vector, getInputs()[3].getType()};
    if (operation == "shape-cast" || operation == "shape-cast-all") {
      expected.append({vector, number, integer, integer, result});
      result = operation == "shape-cast"
                   ? Type(PhysicsHit3DType::get(getContext()))
                   : Type(PhysicsHit3DListType::get(getContext()));
    } else if (operation == "shape-overlap") {
      expected.append({integer, integer, result});
      result = IntListType::get(getContext());
    } else {
      if (operation == "add-body")
        expected.push_back(number);
      if (operation != "add-trigger")
        expected.append({number, number});
      result = integer;
    }
  } else if (operation == "trigger-overlaps") {
    expected = {world, integer, integer};
  } else if (operation == "set-collision-filter" || operation == "set-axis-locks") {
    expected = {world, integer, integer, integer};
  } else if (operation == "set-contact-reports") {
    expected = {world, integer, result, result};
  } else if (operation == "set-kinematic-contact-reports") {
    expected = {world, result, result};
  } else if (operation == "set-character-mid-air-control" || operation == "set-character-inherit-platform-velocity" ||
             operation == "set-character-climbing" || operation == "set-character-hit-reports" ||
             operation == "set-contact-events" || operation == "set-kinematic" || operation == "set-pose-interpolation" ||
             operation == "set-body-ccd") {
    expected = {world, integer, result};
  } else if (operation == "set-character-options") {
    expected = {world, integer, number, number, number, number};
  } else if (operation == "set-character-wall-options") {
    expected = {world, integer, number, number, number};
  } else if (operation == "sight-exposure") {
    if (getInputs().size() != 9 || !isa<RecordListType>(getInputs()[5].getType()))
      return emitOpError("expected a sight sample record list");
    expected = {world, point, vector, number, number, getInputs()[5].getType(),
                integer, integer, integer};
    result = number;
  } else if (operation == "apply-buoyancy") {
    if (getInputs().size() != 8 || !isa<RecordListType>(getInputs()[7].getType()))
      return emitOpError("expected a buoyancy sample record list");
    expected = {world, integer, point, vector, number, number, vector, getInputs()[7].getType()};
    result = number;
  } else if (operation == "set-force-fields") {
    if (getInputs().size() != 2 || !isa<RecordListType>(getInputs()[1].getType()))
      return emitOpError("expected a force field record list");
    expected = {world, getInputs()[1].getType()};
  } else if (operation == "ray-cast" || operation == "ray-cast-all") {
    expected = {world, point, vector, number, integer, integer, result};
    if (operation == "ray-cast")
      result = PhysicsHit3DType::get(getContext());
    else
      result = PhysicsHit3DListType::get(getContext());
  } else if (operation == "contacts" || operation == "character-hits") {
    expected = {world, integer};
    result = PhysicsContact3DListType::get(getContext());
  } else if (operation == "add-fixed-joint" || operation == "add-spherical-joint") {
    expected = {world, integer, integer, point};
    result = integer;
  } else if (operation == "add-revolute-joint" || operation == "add-prismatic-joint") {
    expected = {world, integer, integer, point, vector, number, number};
    result = integer;
  } else if (operation == "add-distance-joint") {
    expected = {world, integer, integer, point, point, number, number};
    result = integer;
  } else if (operation == "set-joint-limits" || operation == "set-joint-motor" ||
             operation == "set-joint-break-impulse" || operation == "set-damping" || operation == "set-character-shape") {
    expected = {world, integer, number, number};
  } else if (operation == "set-joint-position-motor") {
    expected = {world, integer, number, number, number, number};
  } else if (operation == "set-material") {
    expected = {world, integer, number, number, number};
  } else if (operation == "set-ccd-substeps") {
    expected = {world, integer};
  } else if (operation == "ccd-substeps") {
    expected = {world};
    result = integer;
  } else if (operation == "set-gravity") {
    expected = {world, vector};
  } else if (operation == "gravity") {
    expected = {world};
    result = vector;
  } else if (operation == "set-default-density" || operation == "set-time-scale" ||
             operation == "set-length-unit") {
    expected = {world, number};
  } else if (operation == "set-running") {
    expected = {world, result};
  } else if (operation == "default-density" || operation == "time-scale" ||
             operation == "simulation-time" || operation == "timestep" || operation == "dropped-time" ||
             operation == "interpolation-alpha" || operation == "length-unit") {
    expected = {world};
    result = number;
  } else if (operation == "set-mass-properties" || operation == "set-inertia-matrix") {
    expected = {world, integer, number, point, vector, vector};
    if (operation == "set-inertia-matrix")
      expected.push_back(vector);
  } else if (operation == "inertia-column") {
    expected = {world, integer, integer};
    result = vector;
  } else if (operation == "joint-position" || operation == "joint-linear-impulse" ||
             operation == "joint-angular-impulse" || operation == "static-friction" ||
             operation == "dynamic-friction" || operation == "restitution" ||
             operation == "mass" || operation == "soft-ccd") {
    expected = {world, integer};
    result = number;
  } else if (operation == "joint-anchor") {
    expected = {world, integer, integer};
    result = point;
  } else if (operation == "remove-joint" || operation == "joint-broken" ||
             operation == "joint-active" || operation == "use-default-density" ||
             operation == "use-character-world-gravity" || operation == "body-ccd") {
    expected = {world, integer};
  } else if (operation == "broken-joints") {
    expected = {world};
    result = IntListType::get(getContext());
  } else if (operation == "trigger-count" || operation == "trigger-bodies" || operation == "trigger-entered" ||
             operation == "trigger-exited" || operation == "trigger-events" || operation == "contact-bodies" ||
             operation == "contact-entered" || operation == "contact-exited" || operation == "contact-events") {
    expected = {world, integer};
    result = operation == "trigger-count" ? integer : Type(IntListType::get(getContext()));
  } else if (operation == "warp-body") {
    expected = {world, integer, point, Quaternion3DType::get(getContext())};
    if (getInputs().size() == 5)
      expected.push_back(point);
  } else if (operation == "set-kinematic-target" || operation == "reset-body") {
    expected = {world, integer, point, vector};
  } else if (operation == "set-kinematic-target-with-pivot") {
    expected = {world, integer, point, vector, vector};
  } else if (operation == "advance") {
    expected = {world, number, integer};
    result = integer;
  } else if (operation == "advance-realtime") {
    expected = {world, integer};
    result = integer;
  } else if (operation == "step-count" || operation == "step-batch-id") {
    expected = {world};
    result = integer;
  } else if (operation == "step" || operation == "clear" || operation == "is-running" ||
             operation == "report-static-kinematic-collisions" ||
             operation == "report-kinematic-kinematic-collisions") {
    expected = {world};
  } else if (operation == "apply-impulse" || operation == "apply-force" ||
             operation == "apply-torque" || operation == "apply-torque-impulse" ||
             operation == "set-linear-velocity" || operation == "set-angular-velocity" ||
             operation == "set-character-movement" || operation == "set-character-gravity") {
    expected = {world, integer, vector};
  } else if (operation == "apply-force-at" || operation == "apply-impulse-at") {
    expected = {world, integer, vector, point};
  } else if (operation == "set-continuous-load") {
    expected = {world, integer, vector, vector};
  } else if (operation == "request-character-jump") {
    expected = {world, integer, number, number, number};
  } else if (operation == "release-character-jump") {
    expected = {world, integer, number};
  } else if (operation == "set-character-air-jumps") {
    expected = {world, integer, integer, number};
  } else if (operation == "set-gravity-scale" || operation == "jump-character" ||
             operation == "set-mass" || operation == "set-density" || operation == "set-soft-ccd") {
    expected = {world, integer, number};
  } else if (operation == "teleport-character") {
    expected = {world, integer, point};
  } else if (operation == "orientation") {
    expected = {world, integer};
    result = Quaternion3DType::get(getContext());
  } else if (operation == "position" || operation == "interpolated-position" ||
             operation == "interpolated-rotation" || operation == "center-of-mass" ||
             operation == "local-center-of-mass" || operation == "principal-inertia" ||
             operation == "character-gravity" ||
             operation == "rotation" || operation == "velocity" ||
             operation == "angular-velocity" || operation == "remove" ||
             operation == "clear-forces" || operation == "is-sleeping" || operation == "is-kinematic" ||
             operation == "is-dynamic" ||
             operation == "character-climbing" || operation == "character-grounded" || operation == "character-hit-wall" ||
             operation == "character-hit-ceiling" || operation == "character-collisions" ||
             operation == "character-support" || operation == "character-carried-motion" ||
             operation == "character-jump-count" ||
             operation == "character-air-jumps-left" || operation == "character-air-jump-count" ||
             operation == "character-wall-normal" || operation == "character-wall-sliding" ||
             operation == "character-wall-jump-count") {
    expected = {world, integer};
    if (operation == "position" || operation == "interpolated-position" ||
        operation == "center-of-mass" || operation == "local-center-of-mass")
      result = point;
    else if (operation == "rotation" || operation == "velocity" ||
             operation == "angular-velocity" || operation == "principal-inertia" ||
             operation == "interpolated-rotation" || operation == "character-gravity" ||
             operation == "character-wall-normal" || operation == "character-carried-motion")
      result = vector;
    else if (operation == "character-collisions" || operation == "character-support" ||
             operation == "character-jump-count" || operation == "character-wall-jump-count" ||
             operation == "character-air-jumps-left" || operation == "character-air-jump-count")
      result = integer;
  } else {
    return emitOpError("unknown physics function");
  }
  if (writesPhysics(operation)) {
    auto callback = (*this)->getParentOfType<CallbackOp>();
    if ((callback && callback.getPure().value_or("false") == "true") ||
        (!callback && !(*this)->getParentOfType<HandlerOp>()))
      return emitOpError("physics mutation requires an impure callback");
  }
  if (!llvm::equal(getInputs().getTypes(), expected) || getResult().getType() != result)
    return emitOpError("invalid physics function signature");
  return success();
}

LogicalResult GeometryFunctionOp::verify() {
  Type point = Point2DType::get(getContext());
  Type worldPoint = Point3DType::get(getContext());
  Type worldVector = Vector3DType::get(getContext());
  Type hit = Hit3DType::get(getContext());
  Type hitList = Hit3DListType::get(getContext());
  Type projection = ProjectedPoint3DType::get(getContext());
  Type vector = Vector2DType::get(getContext());
  Type transform = Transform2DType::get(getContext());
  Type length = LengthType::get(getContext());
  Type number = FloatType::get(getContext());
  llvm::SmallVector<Type, 2> inputs;
  Type output = transform;
  auto operation = getValue();
  if (operation == "point" || operation == "vector") {
    inputs = {length, length};
    output = operation == "point" ? point : vector;
  } else if (operation == "matrix-2d")
    inputs = {number, number, number, number, length, length};
  else if (operation == "identity-transform-3d" || operation == "basis-transform-3d" ||
           operation == "trs-transform-3d" || operation == "compose-transform-3d" ||
           operation == "inverse-transform-3d" || operation == "invertible-transform-3d" ||
           operation == "determinant-transform-3d" || operation == "map-point-transform-3d" ||
           operation == "map-vector-transform-3d" || operation == "map-normal-transform-3d" ||
           operation == "node-transform-3d") {
    Type affine = Transform3DType::get(getContext());
    output = affine;
    if (operation == "basis-transform-3d")
      inputs = {worldPoint, worldVector, worldVector, worldVector};
    else if (operation == "trs-transform-3d")
      inputs = {worldPoint, Quaternion3DType::get(getContext()), worldVector};
    else if (operation == "compose-transform-3d" || operation == "inverse-transform-3d")
      inputs = {affine, affine};
    else if (operation == "invertible-transform-3d" || operation == "determinant-transform-3d") {
      inputs = {affine};
      output = operation == "determinant-transform-3d" ? number : Type(BoolType::get(getContext()));
    } else if (operation == "map-point-transform-3d") {
      inputs = {affine, worldPoint};
      output = worldPoint;
    } else if (operation == "map-vector-transform-3d") {
      inputs = {affine, worldVector};
      output = worldVector;
    } else if (operation == "map-normal-transform-3d") {
      inputs = {affine, worldVector, worldVector};
      output = worldVector;
    } else if (operation == "node-transform-3d") {
      inputs = {SceneModel3DType::get(getContext()), StringType::get(getContext()), affine};
    }
  } else if (operation == "translation")
    inputs = {length, length};
  else if (operation == "rotation")
    inputs = {number};
  else if (operation == "scale")
    inputs = {number, number};
  else if (operation == "compose")
    inputs = {transform, transform};
  else if (operation == "around")
    inputs = {transform, point};
  else if (operation == "map-point") {
    inputs = {transform, point};
    output = point;
  } else if (operation == "inverse-2d") {
    inputs = {transform};
    output = transform;
  } else if (operation == "is-invertible-2d" ||
             operation == "is-nonsingular-2d") {
    inputs = {transform};
    output = BoolType::get(getContext());
  } else if (operation == "map-vector" || operation == "unmap-direction-2d") {
    inputs = {transform, vector};
    output = vector;
  } else if (operation == "point-3d" || operation == "vector-3d") {
    inputs = {number, number, number};
    output = operation == "point-3d" ? worldPoint : worldVector;
  } else if (operation == "project-3d") {
    inputs = {number, number, number, point, worldPoint};
    output = projection;
  } else if (operation == "unproject-3d") {
    inputs = {number, number, number, point, point, number, worldPoint};
    output = worldPoint;
  } else if (operation.starts_with("quaternion-")) {
    Type rotation = Quaternion3DType::get(getContext());
    output = rotation;
    if (operation == "quaternion-new")
      inputs = {number, number, number, number};
    else if (operation == "quaternion-axis-angle")
      inputs = {worldVector, number};
    else if (operation == "quaternion-euler")
      inputs = {worldVector};
    else if (operation == "quaternion-look-rotation" || operation == "quaternion-look-at") {
      if (operation == "quaternion-look-rotation")
        inputs = {worldVector};
      else
        inputs = {worldPoint, worldPoint};
      if (getInputs().size() == inputs.size() + 1)
        inputs.push_back(worldVector);
    } else if (operation == "quaternion-compose")
      inputs = {rotation, rotation};
    else if (operation == "quaternion-inverse")
      inputs = {rotation};
    else if (operation == "quaternion-slerp")
      inputs = {rotation, rotation, number};
    else if (operation == "quaternion-track") {
      if (getInputs().size() != 1 || !isa<RecordListType>(getInputs().front().getType()))
        return emitOpError("rotation track requires a key record list");
      inputs = {getInputs().front().getType()};
      output = RotationTrack3DType::get(getContext());
    } else if (operation == "quaternion-track-keys") {
      auto keys = getInputs();
      if (keys.empty() || keys.size() % 2 != 0)
        return emitOpError("requires time/rotation key pairs");
      double previous = -1.0;
      for (unsigned i = 0; i < keys.size(); i += 2) {
        auto time = keys[i].getDefiningOp<LiteralOp>();
        auto seconds = time ? parseFloatLiteral(time.getValue()) : std::nullopt;
        if (!isa<FloatType>(keys[i].getType()) || !isa<Quaternion3DType>(keys[i + 1].getType()) ||
            !seconds || *seconds < 0.0 || *seconds <= previous)
          return emitOpError("requires finite, increasing float times and quaternion3d rotations");
        previous = *seconds;
        inputs.append({number, rotation});
      }
      output = RotationTrack3DType::get(getContext());
    } else if (operation == "quaternion-sample") {
      inputs = {RotationTrack3DType::get(getContext()), number};
    } else if (operation == "quaternion-rotate") {
      inputs = {rotation, worldVector};
      output = worldVector;
    } else if (operation != "quaternion-identity") {
      return emitOpError("unknown quaternion function");
    }
  } else if (operation == "mesh-node-3d" || operation == "mesh-node-indices-3d" ||
             operation == "mesh-material-slots-3d" || operation == "mesh-material-variants-3d" ||
             operation == "mesh-material-3d" ||
             operation == "mesh-animation-clips-3d" || operation == "mesh-animation-duration-3d" ||
             operation == "mesh-animation-node-3d" ||
             operation == "mesh-textures-3d" || operation == "mesh-texture-3d") {
    auto args = getInputs().getTypes();
    if (args.empty() || !isa<MeshAsset3DType, StringType>(args.front()))
      return emitOpError("expected a meshasset3d or asset key string");
    inputs = {args.front()};
    if (operation == "mesh-node-3d") {
      if (args.size() != 2 || !isa<IntType, StringType>(args[1]))
        return emitOpError("expected an integer node index or string selector");
      inputs.push_back(args[1]);
      output = MeshNode3DType::get(getContext());
    } else if (operation == "mesh-material-3d") {
      auto string = StringType::get(getContext());
      inputs.push_back(string);
      if (args.size() == 3)
        inputs.push_back(string);
      output = MeshMaterial3DType::get(getContext());
    } else if (operation == "mesh-animation-duration-3d") {
      inputs.push_back(StringType::get(getContext()));
      output = number;
    } else if (operation == "mesh-animation-node-3d") {
      auto string = StringType::get(getContext());
      inputs.append({string, number, string});
      output = MeshNode3DType::get(getContext());
    } else if (operation == "mesh-texture-3d") {
      inputs.push_back(StringType::get(getContext()));
      output = TextureData2DType::get(getContext());
    } else if (operation == "mesh-node-indices-3d") {
      if (args.size() == 2)
        inputs.push_back(StringType::get(getContext()));
      output = IntListType::get(getContext());
    } else {
      if (operation == "mesh-material-slots-3d" && args.size() == 2)
        inputs.push_back(StringType::get(getContext()));
      output = StringListType::get(getContext());
    }
  } else if (operation == "material-maps-3d" || operation == "material-map-3d") {
    inputs = {MeshMaterial3DType::get(getContext())};
    if (operation == "material-map-3d") {
      inputs.push_back(StringType::get(getContext()));
      output = TextureData2DType::get(getContext());
    } else {
      output = StringListType::get(getContext());
    }
  } else if (operation == "with-material-map-3d" || operation == "without-material-map-3d") {
    auto material = MeshMaterial3DType::get(getContext());
    inputs = {material, StringType::get(getContext())};
    if (operation == "with-material-map-3d")
      inputs.push_back(TextureData2DType::get(getContext()));
    output = material;
  } else if (operation == "material-3d" || operation == "with-material-3d") {
    auto args = getInputs().getTypes();
    auto material = MeshMaterial3DType::get(getContext());
    const unsigned recordIndex = operation == "with-material-3d" ? 1 : 0;
    if (args.size() != recordIndex + 1 || !isa<RecordType>(args[recordIndex]))
      return emitOpError("3D material properties require a record");
    if (recordIndex != 0)
      inputs.push_back(material);
    inputs.push_back(args[recordIndex]);
    output = material;
  } else if (operation == "grid-indices-3d") {
    auto integer = IntType::get(getContext());
    inputs = {integer, integer};
    output = IntListType::get(getContext());
  } else if (operation == "vector-dot-3d" || operation == "vector-cross-3d" ||
             operation == "vector-angle-3d") {
    inputs = {worldVector, worldVector};
    output = operation == "vector-cross-3d" ? worldVector : number;
  } else if (operation == "vector-normalized-3d") {
    inputs = {worldVector};
    output = worldVector;
  } else if (operation == "plane-hit-3d") {
    inputs = {ViewRay3DType::get(getContext()), worldPoint, worldVector};
    output = hit;
  } else if (operation == "scene-node-3d") {
    auto args = getInputs().getTypes();
    if (args.size() != 3 || !isa<RecordListType, SceneModel3DType>(args[0]) ||
        !isa<StringType>(args[1]) || !isa<IntType, StringType>(args[2]))
      return emitOpError("expected a scene, object id and integer node index or string selector");
    inputs.assign(args.begin(), args.end());
    output = MeshNode3DType::get(getContext());
  } else if (operation == "geometry-status-3d" || operation == "geometry-error-3d") {
    inputs = {SceneModel3DType::get(getContext()), StringType::get(getContext())};
    output = StringType::get(getContext());
  } else if (operation == "bounds-3d" || operation == "subtree-bounds-3d") {
    if (getInputs().empty() || !isa<RecordListType, SceneModel3DType>(getInputs().front().getType()))
      return emitOpError("bounds requires a scene or scene object record list");
    inputs = {getInputs().front().getType()};
    if (operation == "subtree-bounds-3d")
      inputs.push_back(StringType::get(getContext()));
    if (getInputs().size() == inputs.size() + 1)
      inputs.push_back(IntType::get(getContext()));
    output = Bounds3DType::get(getContext());
  } else if (operation == "prepare-3d") {
    if (getInputs().empty() || !isa<RecordListType>(getInputs().front().getType()))
      return emitOpError("scene preparation requires a scene object record list");
    inputs = {getInputs().front().getType()};
    if (getInputs().size() == 2)
      inputs.push_back(PhysicsWorld3DType::get(getContext()));
    output = SceneModel3DType::get(getContext());
  } else if (operation == "combine-3d") {
    auto scene = SceneModel3DType::get(getContext());
    inputs = {scene, scene};
    output = scene;
  } else if (operation == "fragment-3d") {
    if (getInputs().size() != 1 || !isa<RecordListType>(getInputs().front().getType()))
      return emitOpError("scene fragment requires a scene object record list");
    inputs = {getInputs().front().getType()};
    output = SceneModel3DType::get(getContext());
  } else if (operation == "mount-3d") {
    auto scene = SceneModel3DType::get(getContext());
    inputs = {scene, StringType::get(getContext()), Point3DType::get(getContext())};
    if (getInputs().size() >= 4)
      inputs.push_back(BoolType::get(getContext()));
    if (getInputs().size() >= 5)
      inputs.push_back(Quaternion3DType::get(getContext()));
    if (getInputs().size() >= 6)
      inputs.push_back(Vector3DType::get(getContext()));
    output = scene;
  } else if (operation == "attach-3d") {
    auto scene = SceneModel3DType::get(getContext());
    auto string = StringType::get(getContext());
    inputs = {scene, string, scene, string};
    if (getInputs().size() == 5)
      inputs.push_back(BoolType::get(getContext()));
    output = scene;
  } else if (operation == "repeat-3d") {
    auto scene = SceneModel3DType::get(getContext());
    inputs = {scene, StringListType::get(getContext()), InstanceTable3DType::get(getContext())};
    output = scene;
  } else if (operation == "repeat-rows-3d") {
    if (getInputs().size() != 2 || !isa<RecordListType>(getInputs()[1].getType()))
      return emitOpError("scene repetition requires a fragment and a placement record list");
    auto scene = SceneModel3DType::get(getContext());
    inputs = {scene, getInputs()[1].getType()};
    output = scene;
  } else if (operation == "node-reference-3d") {
    inputs = {SceneModel3DType::get(getContext()), IntType::get(getContext())};
    output = StringType::get(getContext());
  } else if (operation == "resolve-node-3d") {
    inputs = {SceneModel3DType::get(getContext()), StringType::get(getContext())};
    output = IntType::get(getContext());
  } else if (operation == "resolve-surface-anchor-3d") {
    auto anchor = SurfaceAnchor3DType::get(getContext());
    inputs = {SceneModel3DType::get(getContext()), anchor};
    output = anchor;
  } else if (operation == "volume-rgba8") {
    auto integer = IntType::get(getContext());
    inputs = {integer, integer, integer, IntListType::get(getContext())};
    output = TextureData3DType::get(getContext());
  } else if (operation == "path-contains") {
    inputs = {StringType::get(getContext()), Point2DType::get(getContext()), BoolType::get(getContext())};
    output = BoolType::get(getContext());
  } else if (operation == "canvas-gradient-empty" || operation == "canvas-gradient-stop") {
    output = BrushType::get(getContext());
    if (operation == "canvas-gradient-stop")
      inputs = {output, number, ColorType::get(getContext())};
  } else if (operation == "texture-transparent") {
    auto integer = IntType::get(getContext());
    inputs = {integer, integer};
    output = TextureData2DType::get(getContext());
  } else if (operation == "canvas-frame-handle" || operation == "canvas-frame-timestamp" ||
             operation == "canvas-frame-cutoff" || operation == "canvas-pin-source" ||
             operation == "canvas-source-item-size") {
    auto callback = (*this)->getParentOfType<CallbackOp>();
    if ((callback && callback.getPure().value_or("false") == "true") ||
        (!callback && !(*this)->getParentOfType<HandlerOp>()))
      return emitOpError("Canvas frame operations require an effectful callback");
    if (operation == "canvas-pin-source" || operation == "canvas-source-item-size") {
      if (getInputs().size() != 1 || !isa<RecordType>(getInputs()[0].getType()))
        return emitOpError("Canvas source operations require a snapshot source");
      inputs = {getInputs()[0].getType()};
      output = operation == "canvas-source-item-size" ? point : Type(BoolType::get(getContext()));
    } else {
      output = IntType::get(getContext());
    }
  } else if (operation == "canvas-image-url") {
    auto string = StringType::get(getContext());
    inputs = {string, string};
    output = string;
  } else if (operation == "canvas-image-data") {
    auto callback = (*this)->getParentOfType<CallbackOp>();
    if ((callback && callback.getPure().value_or("false") == "true") ||
        (!callback && !(*this)->getParentOfType<HandlerOp>()))
      return emitOpError("Canvas image decoding requires an effectful callback");
    inputs = {ImageType::get(getContext())};
    output = TextureData2DType::get(getContext());
  } else if (operation == "canvas-put-image-region") {
    output = TextureData2DType::get(getContext());
    inputs = {output, number, number, number, number};
  } else if (operation == "canvas-read-pixels" ||
             operation == "canvas-read-viewport-pixels" ||
             operation == "canvas-data-url" || operation == "canvas-save") {
    const bool viewport = operation == "canvas-read-viewport-pixels";
    const bool read = viewport || operation == "canvas-read-pixels";
    const bool save = operation == "canvas-save";
    auto callback = (*this)->getParentOfType<CallbackOp>();
    if ((callback && callback.getPure().value_or("false") == "true") ||
        (!callback && !(*this)->getParentOfType<HandlerOp>()))
      return emitOpError() << (read ? "Canvas pixel reads" : "Canvas exports")
                           << " require an effectful callback";
    const unsigned arity = viewport ? 6 : (read ? 7 : (save ? 5 : 3));
    if (getInputs().size() != arity)
      return emitOpError("invalid Canvas pixel operation signature");
    auto record = dyn_cast<RecordType>(getInputs()[0].getType());
    auto sources = dyn_cast<RecordListType>(getInputs()[1].getType());
    if (!record || !sources)
      return emitOpError("Canvas pixel operations require a snapshot source and a source model");
    auto integer = IntType::get(getContext());
    auto string = StringType::get(getContext());
    if (read) {
      inputs = {record, sources, integer, integer, integer, integer};
      if (!viewport)
        inputs.push_back(BoolType::get(getContext()));
      output = TextureData2DType::get(getContext());
    } else if (save) {
      inputs = {record, sources, string, integer, integer};
      output = BoolType::get(getContext());
    } else {
      inputs = {record, sources, string};
      output = string;
    }
  } else if (operation == "canvas-text-width" || operation == "canvas-text-outline") {
    auto callback = (*this)->getParentOfType<CallbackOp>();
    if ((callback && callback.getPure().value_or("false") == "true") ||
        (!callback && !(*this)->getParentOfType<HandlerOp>()))
      return emitOpError("Canvas text queries require an effectful callback");
    inputs = {StringType::get(getContext()), FontType::get(getContext())};
    if (getInputs().size() >= 3)
      inputs.push_back(BoolType::get(getContext()));
    if (getInputs().size() == 4)
      inputs.push_back(BoolType::get(getContext()));
    output = operation == "canvas-text-width" ? length : StringType::get(getContext());
  } else if (operation == "path-transform") {
    inputs = {StringType::get(getContext()), Transform2DType::get(getContext())};
    if (getInputs().size() == 3)
      inputs.push_back(BoolType::get(getContext()));
    output = StringType::get(getContext());
  } else if (operation == "path-arc") {
    inputs = {point, length, number, number, BoolType::get(getContext()), BoolType::get(getContext())};
    output = StringType::get(getContext());
  } else if (operation == "path-tangent-arc") {
    inputs = {point, point, point, length};
    output = StringType::get(getContext());
  } else if (operation == "path-last-point") {
    inputs = {StringType::get(getContext())};
    output = point;
  } else if (operation == "texture-rgba-bytes") {
    inputs = {TextureData2DType::get(getContext())};
    output = IntListType::get(getContext());
  } else if (operation == "texture-pixel") {
    inputs = {TextureData2DType::get(getContext()), IntType::get(getContext()), IntType::get(getContext())};
    output = ColorType::get(getContext());
  } else if (operation == "tile-cell") {
    inputs = {IntListType::get(getContext()), IntType::get(getContext()),
              IntType::get(getContext()), IntType::get(getContext())};
    output = IntType::get(getContext());
  } else if (operation == "tile-cell-index") {
    inputs = {IntListType::get(getContext()), IntType::get(getContext()),
              LengthType::get(getContext()), LengthType::get(getContext()),
              Point2DType::get(getContext())};
    output = IntType::get(getContext());
  } else if (operation == "tile-visibility-path" || operation == "tile-visible-cells") {
    inputs = {IntListType::get(getContext()), IntType::get(getContext()),
              length, length, point, length, IntListType::get(getContext())};
    output = operation == "tile-visibility-path" ? Type(StringType::get(getContext())) : Type(IntListType::get(getContext()));
  } else if (operation == "tile-fog-texture") {
    inputs = {IntListType::get(getContext()), IntType::get(getContext()), ColorType::get(getContext()), ColorType::get(getContext())};
    output = TextureData2DType::get(getContext());
  } else if (operation == "tile-line-of-sight") {
    inputs = {IntListType::get(getContext()), IntType::get(getContext()),
              length, length, point, point, IntListType::get(getContext())};
    output = BoolType::get(getContext());
  } else if (operation == "tile-find-path" || operation == "tile-flow-field") {
    auto list = IntListType::get(getContext());
    auto integer = IntType::get(getContext());
    inputs = {list, integer};
    if (operation == "tile-find-path")
      inputs.append({integer, integer});
    else
      inputs.push_back(list);
    inputs.push_back(list);
    auto required = inputs.size();
    if (getInputs().size() > required)
      inputs.push_back(BoolType::get(getContext()));
    if (getInputs().size() == required + 2)
      inputs.push_back(list);
    output = list;
  } else if (operation == "tile-find-linked-path") {
    auto list = IntListType::get(getContext());
    auto integer = IntType::get(getContext());
    inputs = {list, integer, integer, integer, list, list};
    if (getInputs().size() >= 7)
      inputs.push_back(list);
    if (getInputs().size() >= 8)
      inputs.push_back(BoolType::get(getContext()));
    output = list;
  } else if (operation == "tile-check-stage-route" || operation == "tile-find-stage-route") {
    auto list = IntListType::get(getContext());
    auto integer = IntType::get(getContext());
    inputs = {list, integer, integer, integer, list, list, list};
    output = operation == "tile-find-stage-route" ? Type(list) : Type(integer);
  } else if (operation == "tile-plan-traffic") {
    auto list = IntListType::get(getContext());
    auto integer = IntType::get(getContext());
    inputs = {list, integer, list, list, list, integer};
    if (getInputs().size() >= 7)
      inputs.push_back(integer);
    output = list;
  } else if (operation == "tile-reach-costs") {
    auto list = IntListType::get(getContext());
    auto integer = IntType::get(getContext());
    inputs = {list, integer, integer, integer, list};
    if (getInputs().size() >= 6)
      inputs.push_back(list);
    if (getInputs().size() >= 7)
      inputs.push_back(list);
    output = list;
  } else if (operation == "tile-move-box" || operation == "tile-contact-cell") {
    inputs = {IntListType::get(getContext()), IntType::get(getContext()),
              LengthType::get(getContext()), LengthType::get(getContext()),
              Point2DType::get(getContext()), Vector2DType::get(getContext()),
              Vector2DType::get(getContext()), IntListType::get(getContext())};
    if (getInputs().size() >= 9)
      inputs.push_back(IntListType::get(getContext()));
    if (getInputs().size() >= 10)
      inputs.push_back(IntType::get(getContext()));
    if (getInputs().size() >= 11)
      inputs.push_back(IntListType::get(getContext()));
    if (getInputs().size() >= 12)
      inputs.push_back(IntListType::get(getContext()));
    output = operation == "tile-move-box" ? Type(Point2DType::get(getContext()))
                                         : Type(IntType::get(getContext()));
  } else if (operation == "tile-box-clear") {
    auto list = IntListType::get(getContext());
    inputs = {list, IntType::get(getContext()), LengthType::get(getContext()),
              LengthType::get(getContext()), Point2DType::get(getContext()),
              Vector2DType::get(getContext()), list};
    if (getInputs().size() >= 8)
      inputs.push_back(list);
    if (getInputs().size() >= 9)
      inputs.push_back(list);
    output = BoolType::get(getContext());
  } else if (operation == "find-navigation-path-3d" ||
             operation == "nearest-reachable-waypoint-3d") {
    bool nearest = operation == "nearest-reachable-waypoint-3d";
    if (getInputs().size() != (nearest ? 5u : 4u) ||
        !isa<RecordListType>(getInputs()[0].getType()) ||
        !isa<RecordListType>(getInputs()[1].getType()))
      return emitOpError("navigation query requires point and link record lists");
    inputs = {getInputs()[0].getType(), getInputs()[1].getType(),
              IntType::get(getContext())};
    if (nearest) {
      inputs.append({Point3DType::get(getContext()), FloatType::get(getContext())});
      output = IntType::get(getContext());
    } else {
      inputs.push_back(IntType::get(getContext()));
      output = IntListType::get(getContext());
    }
  } else if (operation == "texture-rgba8") {
    inputs = {IntType::get(getContext()), IntType::get(getContext()), IntListType::get(getContext())};
    output = TextureData2DType::get(getContext());
  } else if (operation == "prepare-instance-table-3d") {
    if (getInputs().size() != 1 || !isa<RecordListType>(getInputs().front().getType()))
      return emitOpError("instance table preparation requires a record list");
    inputs = {getInputs().front().getType()};
    output = InstanceTable3DType::get(getContext());
  } else if (operation == "slice-instance-table-3d") {
    inputs = {InstanceTable3DType::get(getContext()), IntType::get(getContext()),
              IntType::get(getContext())};
    output = InstanceTable3DType::get(getContext());
  } else if (operation == "table-instance-3d") {
    inputs = {InstanceTable3DType::get(getContext()), IntType::get(getContext())};
    output = Instance3DType::get(getContext());
  } else if (operation == "random-instance-table-3d") {
    if (getInputs().size() != 1 || !isa<RecordType>(getInputs().front().getType()))
      return emitOpError("random instance table preparation requires a settings record");
    inputs = {getInputs().front().getType()};
    output = InstanceTable3DType::get(getContext());
  } else if (operation == "path-length-3d" || operation == "path-position-3d" ||
             operation == "path-tangent-3d") {
    inputs = {SceneModel3DType::get(getContext()), StringType::get(getContext())};
    if (operation == "path-length-3d") {
      output = number;
    } else {
      output = operation == "path-position-3d" ? worldPoint : worldVector;
      inputs.append({number, output});
    }
  } else if (operation == "pick-3d" || operation == "pick-camera-3d" ||
             operation == "pick-in-rect-3d" || operation == "pick-in-rect-camera-3d" ||
             operation == "hit-row-3d" || operation == "hit-row-camera-3d" || operation == "ray-hit-row-3d" ||
             operation == "hit-instance-3d" || operation == "hit-instance-camera-3d" ||
             operation == "ray-hit-instance-3d" ||
             operation == "hit-subset-3d" || operation == "hit-subset-camera-3d" || operation == "ray-hit-subset-3d" ||
             operation == "project-camera-3d" || operation == "unproject-camera-3d" ||
             operation == "map-position-3d" || operation == "map-direction-3d" ||
             operation == "map-vector-3d" || operation == "node-position-3d" ||
             operation == "node-orientation-3d" || operation == "node-scale-3d" ||
             operation == "scene-instance-3d" || operation == "scene-instance-camera-3d" ||
             operation == "scene-instance-orbit-3d" ||
             operation == "hit-3d" || operation == "hit-camera-3d" || operation == "ray-hit-3d" ||
             operation == "hit-all-3d" || operation == "hit-all-camera-3d" || operation == "ray-hit-all-3d" ||
             operation == "closest-point-3d" || operation == "closest-point-on-3d" ||
             operation == "sphere-cast-3d" || operation == "sphere-overlap-3d" || operation == "sphere-slide-3d" || operation == "sphere-walk-3d" ||
             operation == "capsule-cast-3d" || operation == "capsule-supports-3d" || operation == "capsule-overlap-3d" ||
             operation == "capsule-slide-3d" || operation == "capsule-walk-3d" ||
             operation == "capsule-trigger-overlap-3d" || operation == "capsule-trigger-crossings-3d" ||
             operation == "capsule-walk-result-3d" || operation == "capsule-walk-with-contacts-3d") {
    if (getInputs().empty() || !isa<RecordListType, SceneModel3DType>(getInputs().front().getType()))
      return emitOpError("3D query requires scene object records or a prepared scene model");
    auto model = getInputs().front().getType();
    auto string = StringType::get(getContext());
    if (operation == "hit-3d" || operation == "hit-all-3d") {
      inputs = {model, number, number, number, point, point};
      output = operation == "hit-3d" ? hit : hitList;
    } else if (operation == "hit-camera-3d" || operation == "hit-all-camera-3d") {
      inputs = {model, string, point, point};
      output = operation == "hit-camera-3d" ? hit : hitList;
    } else if (operation == "ray-hit-3d" || operation == "ray-hit-all-3d") {
      inputs = {model, worldPoint, worldVector, number};
      output = operation == "ray-hit-3d" ? hit : hitList;
    } else if (operation == "hit-row-3d" || operation == "hit-subset-3d" ||
               operation == "hit-row-camera-3d" || operation == "hit-subset-camera-3d" ||
               operation == "ray-hit-row-3d" || operation == "ray-hit-subset-3d" ||
               operation == "hit-instance-3d" || operation == "hit-instance-camera-3d" ||
               operation == "ray-hit-instance-3d") {
      bool subset = operation.contains("-subset-");
      Type selector = subset ? Type(IntListType::get(getContext())) : Type(IntType::get(getContext()));
      if (operation.starts_with("ray-"))
        inputs = {model, worldPoint, worldVector, number, selector};
      else if (operation.ends_with("-camera-3d"))
        inputs = {model, string, point, point, selector};
      else
        inputs = {model, number, number, number, point, point, selector};
      if (operation.contains("-instance-"))
        inputs.append(2, IntType::get(getContext()));
      output = subset ? hitList : hit;
    } else if (operation == "pick-in-rect-3d" || operation == "pick-in-rect-camera-3d") {
      if (operation == "pick-in-rect-3d")
        inputs = {model, number, number, number, point, point, point};
      else
        inputs = {model, string, point, point, point};
      output = IntListType::get(getContext());
    } else if (operation == "closest-point-3d") {
      inputs = {model, worldPoint, number};
      output = hit;
    } else if (operation == "closest-point-on-3d") {
      inputs = {model, string, worldPoint, number};
      output = hit;
    } else if (operation == "sphere-cast-3d" || operation == "capsule-cast-3d") {
      inputs = {model, worldPoint, worldVector, number, number};
      output = hit;
    } else if (operation == "capsule-supports-3d") {
      inputs = {model, worldPoint, number, number, number, number, IntType::get(getContext())};
      output = hitList;
    } else if (operation == "sphere-overlap-3d" || operation == "capsule-overlap-3d" ||
               operation == "capsule-trigger-overlap-3d") {
      inputs = {model, worldPoint, number};
      output = hitList;
    } else if (operation == "capsule-trigger-crossings-3d") {
      inputs = {model, worldPoint, worldPoint, number};
      output = hitList;
    } else if (operation == "sphere-slide-3d" || operation == "capsule-slide-3d") {
      inputs = {model, worldPoint, worldVector, number};
      output = worldPoint;
    } else if (operation == "sphere-walk-3d" || operation == "capsule-walk-3d" ||
               operation == "capsule-walk-result-3d" || operation == "capsule-walk-with-contacts-3d") {
      inputs = {model, worldPoint, worldVector, number, number, number, number};
      output = operation == "capsule-walk-result-3d" || operation == "capsule-walk-with-contacts-3d"
                   ? Type(WalkResult3DType::get(getContext()))
                   : worldPoint;
    } else if (operation == "scene-instance-3d" || operation == "scene-instance-camera-3d" ||
               operation == "scene-instance-orbit-3d") {
      inputs = {model};
      if (operation == "scene-instance-camera-3d")
        inputs = {model, string, point};
      else if (operation == "scene-instance-orbit-3d")
        inputs = {model, number, number, number, point};
      inputs.append(3, IntType::get(getContext()));
      output = Instance3DType::get(getContext());
    } else if (operation == "map-position-3d" || operation == "map-direction-3d" ||
               operation == "map-vector-3d") {
      output = operation == "map-position-3d" ? worldPoint : worldVector;
      inputs = {model, string, string, output, output};
    } else if (operation == "node-position-3d" || operation == "node-orientation-3d" ||
               operation == "node-scale-3d") {
      output = operation == "node-position-3d" ? worldPoint
               : operation == "node-scale-3d" ? worldVector
               : Type(Quaternion3DType::get(getContext()));
      inputs = {model, string, output};
    } else if (operation == "project-camera-3d") {
      inputs = {model, string, point, worldPoint};
      output = projection;
    } else if (operation == "unproject-camera-3d") {
      inputs = {model, string, point, point, number, worldPoint};
      output = worldPoint;
    } else {
      output = string;
      if (operation == "pick-camera-3d")
        inputs = {model, string, point, point};
      else
        inputs = {model, number, number, number, point, point};
    }
    if (operation.starts_with("capsule-") && operation != "capsule-supports-3d")
      inputs.push_back(number);
  } else if (operation != "identity") {
    return emitOpError("unknown geometry function");
  }
  if (getInputs().size() == inputs.size() + 1 &&
      llvm::StringSwitch<bool>(operation)
          .Cases({"pick-3d", "pick-camera-3d", "hit-3d", "hit-camera-3d", "hit-all-3d",
                  "hit-all-camera-3d", "ray-hit-3d", "ray-hit-all-3d",
                  "pick-in-rect-3d", "pick-in-rect-camera-3d",
                  "hit-row-3d", "hit-row-camera-3d", "ray-hit-row-3d",
                  "hit-instance-3d", "hit-instance-camera-3d", "ray-hit-instance-3d",
                  "hit-subset-3d", "hit-subset-camera-3d", "ray-hit-subset-3d",
                  "closest-point-3d", "closest-point-on-3d", "sphere-cast-3d", "sphere-overlap-3d", "sphere-slide-3d", "sphere-walk-3d",
                  "capsule-cast-3d", "capsule-supports-3d", "capsule-overlap-3d", "capsule-slide-3d", "capsule-walk-3d",
                  "capsule-trigger-overlap-3d", "capsule-trigger-crossings-3d", "capsule-walk-result-3d",
                  "capsule-walk-with-contacts-3d"}, true)
          .Default(false))
    inputs.push_back(IntType::get(getContext()));
  if (!llvm::equal(getInputs().getTypes(), inputs) || getResult().getType() != output)
    return emitOpError("invalid geometry function signature");
  return success();
}

LogicalResult Point2DFieldOp::verify() {
  if (getValue() != "x" && getValue() != "y")
    return emitOpError("expected a point coordinate x or y");
  return success();
}

LogicalResult Point3DFieldOp::verify() {
  if (getValue() != "x" && getValue() != "y" && getValue() != "z")
    return emitOpError("expected a world coordinate x, y or z");
  return success();
}

LogicalResult Transform3DFieldOp::verify() {
  auto name = getValue();
  auto type = getResult().getType();
  if (name == "origin" ? isa<Point3DType>(type) :
      (name == "basis-x" || name == "basis-y" || name == "basis-z") && isa<Vector3DType>(type))
    return success();
  return emitOpError("unknown or incorrectly typed Transform3D field");
}

LogicalResult Vector3DFieldOp::verify() {
  if (getValue() != "x" && getValue() != "y" && getValue() != "z")
    return emitOpError("expected a vector coordinate x, y or z");
  return success();
}

LogicalResult Quaternion3DFieldOp::verify() {
  auto field = getValue();
  if (field != "x" && field != "y" && field != "z" && field != "w")
    return emitOpError("expected a quaternion component x, y, z or w");
  return success();
}

LogicalResult RotationTrack3DFieldOp::verify() {
  auto type = getResult().getType();
  auto field = getValue();
  if ((field == "count" && isa<IntType>(type)) ||
      (field == "valid" && isa<BoolType>(type)) ||
      (field == "duration" && isa<FloatType>(type)))
    return success();
  return emitOpError("invalid rotation track field or result type");
}

LogicalResult TextureData3DFieldOp::verify() {
  auto type = getResult().getType();
  auto field = getValue();
  if (((field == "width" || field == "height" || field == "depth") && isa<IntType>(type)) ||
      (field == "valid" && isa<BoolType>(type)))
    return success();
  return emitOpError("invalid volume data field or result type");
}

LogicalResult TextureData2DFieldOp::verify() {
  auto type = getResult().getType();
  auto field = getValue();
  if (((field == "width" || field == "height" || field == "uv-set" ||
        field == "max-anisotropy") && isa<IntType>(type)) ||
      ((field == "wrap-u" || field == "wrap-v" || field == "min-filter" ||
        field == "mag-filter" || field == "mip-filter") && isa<StringType>(type)) ||
      (field == "uv-transform" && isa<Transform2DType>(type)) ||
      (field == "valid" && isa<BoolType>(type)))
    return success();
  return emitOpError("invalid texture data field or result type");
}

LogicalResult InstanceTable3DFieldOp::verify() {
  auto type = getResult().getType();
  auto field = getValue();
  if ((field == "count" && isa<IntType>(type)) ||
      (field == "loaded" && isa<BoolType>(type)))
    return success();
  return emitOpError("invalid instance table field or result type");
}

LogicalResult Instance3DFieldOp::verify() {
  auto type = getResult().getType();
  auto field = getValue();
  if (((field == "valid" || field == "decomposable") && isa<BoolType>(type)) ||
      (field == "object-id" && isa<StringType>(type)) ||
      ((field == "row-index" || field == "mesh-node-index" || field == "instance-index") && isa<IntType>(type)) ||
      (field == "color" && isa<ColorType>(type)) ||
      (field == "origin" && isa<Point3DType>(type)) ||
      (field == "orientation" && isa<Quaternion3DType>(type)) ||
      ((field == "scale" || field == "axis-x" || field == "axis-y" || field == "axis-z") && isa<Vector3DType>(type)) ||
      ((field == "data-x" || field == "data-y" || field == "data-z" || field == "data-w") && isa<FloatType>(type)))
    return success();
  return emitOpError("invalid 3D instance field or result type");
}

LogicalResult Hit3DFieldOp::verify() {
  auto type = getResult().getType();
  auto field = getValue();
  if (((field == "valid" || field == "entering" || field == "item-input") && isa<BoolType>(type)) ||
      ((field == "object-id" || field == "item-source" || field == "hit-kind" ||
        field == "item-child-id" || field == "item-child-kind") && isa<StringType>(type)) ||
      ((field == "item-position" || field == "item-child-position") && isa<Point2DType>(type)) ||
      ((field == "row-index" || field == "mesh-node-index" || field == "instance-index" ||
        field == "section-plane-index") &&
       isa<IntType>(type)) ||
      ((field == "distance" || field == "u" || field == "v") && isa<FloatType>(type)) ||
      ((field == "position" || field == "local-position") && isa<Point3DType>(type)) ||
      ((field == "normal" || field == "local-normal") && isa<Vector3DType>(type)))
    return success();
  return emitOpError("invalid hit field or result type");
}

LogicalResult PhysicsContact3DFieldOp::verify() {
  auto type = getResult().getType();
  auto field = getValue();
  if ((field == "body" && isa<IntType>(type)) ||
      (field == "position" && isa<Point3DType>(type)) ||
      ((field == "normal" || field == "impulse") && isa<Vector3DType>(type)) ||
      (field == "normal-impulse" && isa<FloatType>(type)))
    return success();
  return emitOpError("invalid physics contact field or result type");
}

LogicalResult PhysicsHit3DFieldOp::verify() {
  auto type = getResult().getType();
  auto field = getValue();
  if ((field == "body" && isa<IntType>(type)) ||
      (field == "position" && isa<Point3DType>(type)) ||
      (field == "normal" && isa<Vector3DType>(type)) ||
      (field == "distance" && isa<FloatType>(type)) ||
      (field == "sensor" && isa<BoolType>(type)))
    return success();
  return emitOpError("invalid physics hit field or result type");
}

LogicalResult WalkResult3DFieldOp::verify() {
  auto type = getResult().getType();
  if ((getValue() == "position" && isa<Point3DType>(type)) ||
      ((getValue() == "crossings" || getValue() == "contacts") && isa<Hit3DListType>(type)) ||
      (getValue() == "support" && isa<Hit3DType>(type)) ||
      ((getValue() == "grounded" || getValue() == "hit-wall" || getValue() == "hit-ceiling") &&
       isa<BoolType>(type)))
    return success();
  return emitOpError("invalid walk result field or result type");
}

LogicalResult Bounds3DFieldOp::verify() {
  auto type = getResult().getType();
  auto field = getValue();
  if ((field == "valid" && isa<BoolType>(type)) ||
      ((field == "min" || field == "max" || field == "center") && isa<Point3DType>(type)) ||
      (field == "size" && isa<Vector3DType>(type)))
    return success();
  return emitOpError("invalid bounds3d field or result type");
}

LogicalResult MeshNode3DFieldOp::verify() {
  auto field = getValue();
  auto type = getResult().getType();
  if (((field == "valid" || field == "has-mesh" || field == "has-camera" || field == "has-light") && isa<BoolType>(type)) ||
      ((field == "source-index" || field == "parent-index") && isa<IntType>(type)) ||
      ((field == "name" || field == "path") && isa<StringType>(type)) ||
      (field == "origin" && isa<Point3DType>(type)) ||
      ((field == "axis-x" || field == "axis-y" || field == "axis-z") && isa<Vector3DType>(type)))
    return success();
  return emitOpError("invalid meshnode3d field or result type");
}

LogicalResult MeshMaterial3DFieldOp::verify() {
  auto field = getValue();
  auto type = getResult().getType();
  if (((field == "valid" || field == "double-sided") && isa<BoolType>(type)) ||
      (field == "source-index" && isa<IntType>(type)) ||
      ((field == "slot" || field == "name" || field == "workflow" || field == "alpha-mode") &&
       isa<StringType>(type)) ||
      ((field == "base-color" ||
        field == "specular-color" ||
        field == "attenuation-color" ||
        field == "sheen-color" ||
        field == "diffuse-transmission-color") && isa<ColorType>(type)) ||
      (field == "base-color-map" && isa<TextureData2DType>(type)) ||
      ((field == "opacity" || field == "alpha-cutoff" || field == "metalness" ||
        field == "roughness" ||
        field == "glossiness" ||
        field == "normal-strength" ||
        field == "clearcoat-normal-strength" ||
        field == "occlusion-amount" ||
        field == "specular-amount" ||
        field == "specular-tint" ||
        field == "clearcoat" ||
        field == "clearcoat-roughness" ||
        field == "transmission" ||
        field == "index-of-refraction" ||
        field == "thickness" ||
        field == "attenuation-distance" ||
        field == "dispersion" ||
        field == "anisotropy-strength" ||
        field == "anisotropy-rotation" ||
        field == "sheen-roughness" ||
        field == "diffuse-transmission" ||
        field == "iridescence-factor" ||
        field == "iridescence-index-of-refraction" ||
        field == "iridescence-thickness-minimum" ||
        field == "iridescence-thickness-maximum") && isa<FloatType>(type)) ||
      (field == "emissive-factor" && isa<Vector3DType>(type)))
    return success();
  return emitOpError("invalid meshmaterial3d field or result type");
}

LogicalResult MeshAsset3DFieldOp::verify() {
  auto type = getResult().getType();
  if ((getValue() == "loaded" && isa<BoolType>(type)) ||
      (getValue() == "bounds" && isa<Bounds3DType>(type)))
    return success();
  return emitOpError("invalid meshasset3d field or result type");
}

LogicalResult ViewRay3DFieldOp::verify() {
  auto type = getResult().getType();
  auto field = getValue();
  if ((field == "origin" && isa<Point3DType>(type)) ||
      (field == "direction" && isa<Vector3DType>(type)) ||
      ((field == "near-distance" || field == "far-distance") && isa<FloatType>(type)) ||
      (field == "valid" && isa<BoolType>(type)))
    return success();
  return emitOpError("invalid viewray3d field or result type");
}

LogicalResult Bounds2DFieldOp::verify() {
  auto type = getResult().getType();
  auto field = getValue();
  if (((field == "min" || field == "max") && isa<Point2DType>(type)) ||
      ((field == "width" || field == "height") && isa<LengthType>(type)) ||
      (field == "valid" && isa<BoolType>(type)))
    return success();
  return emitOpError("invalid bounds2d field or result type");
}

LogicalResult ProjectedPoint3DFieldOp::verify() {
  auto type = getResult().getType();
  auto field = getValue();
  if ((field == "point" && isa<Point2DType>(type)) ||
      (field == "depth" && isa<FloatType>(type)) ||
      ((field == "valid" || field == "inside") && isa<BoolType>(type)))
    return success();
  return emitOpError("invalid projected point field or result type");
}

LogicalResult SurfaceAnchor3DFieldOp::verify() {
  auto type = getResult().getType();
  auto field = getValue();
  if ((field == "position" && isa<Point3DType>(type)) ||
      (field == "valid" && isa<BoolType>(type)))
    return success();
  return emitOpError("invalid surface anchor field or result type");
}

LogicalResult RenderStats3DFieldOp::verify() {
  auto *context = getContext();
  Type expected = llvm::StringSwitch<Type>(getValue())
      .Cases({"valid",  "commands-complete", "allocator-available", "gpu-supported", "gpu-valid", "gpu-truncated",
              "frame-timing-valid", "frame-timing-truncated", "presentation-timing-valid",
              "presentation-timing-truncated"},
             BoolType::get(context))
      .Cases({"work", "graphics-backend"}, StringType::get(context))
      .Cases({"revision", "frame", "output-width", "output-height", "raster-width",
              "raster-height", "samples", "cpu-micros", "render-passes", "compute-passes",
              "compute-dispatches", "draw-calls", "draw-vertex-references", "mesh-draws", "mesh-vertices",
              "sprite-draws", "sprites", "particle-budget", "particle-candidates",
              "particle-submitted", "particle-prepare-micros", "shadow-passes", "reflection-faces",
              "capture-passes", "depth-prepass-draws", "mesh-upload-bytes", "gpu-nanos",
              "frame-interval-micros", "max-frame-interval-micros", "frames-per-second",
              "presentation-frame", "presentation-interval-micros", "max-presentation-interval-micros",
              "presentations-per-second", "resource-frame", "cached-mesh-buffers", "cached-mesh-bytes", "cached-textures",
              "cached-texture-bytes", "packed-texture-bytes", "viewport-cache-bytes",
              "scene-draw-pipelines", "effect-pipelines", "sky-compute-pipelines",
              "device-allocations", "device-allocated-bytes", "device-reserved-bytes", "gpu-passes"}, IntType::get(context))
      .Default(Type());
  if (expected != getResult().getType())
    return emitOpError("invalid render statistics field or result type");
  return success();
}

LogicalResult Vector2DFieldOp::verify() {
  if (getValue() != "x" && getValue() != "y")
    return emitOpError("expected a vector coordinate x or y");
  return success();
}

LogicalResult StringFunctionOp::verify() {
  auto operation = getValue();
  unsigned arity = llvm::StringSwitch<unsigned>(operation)
                       .Case("replace-all", 3)
                       .Cases({"contains", "starts-with", "ends-with", "to-int", "to-float"}, 2)
                       .Cases({"trim", "is-empty", "character-count", "lowercase",
                               "uppercase", "is-int", "is-float"}, 1)
                       .Default(0);
  if (!arity || getInputs().size() != arity)
    return emitOpError("unknown string function or wrong argument count");
  auto *context = getContext();
  auto string = StringType::get(context);
  Type result = llvm::StringSwitch<Type>(operation)
                    .Cases({"trim", "replace-all", "lowercase", "uppercase"}, string)
                    .Cases({"character-count", "to-int"}, IntType::get(context))
                    .Case("to-float", FloatType::get(context))
                    .Default(BoolType::get(context));
  if (result != getResult().getType())
    return emitOpError("invalid string function result type");
  for (auto [index, input] : llvm::enumerate(getInputs())) {
    bool fallback = index == 1 && (operation == "to-int" || operation == "to-float");
    if (input.getType() != (fallback ? result : Type(string)))
      return emitOpError("invalid string function operand type");
  }
  return success();
}

LogicalResult ColorFunctionOp::verify() {
  auto *context = getContext();
  auto color = ColorType::get(context);
  auto scalar = FloatType::get(context);
  auto integer = IntType::get(context);
  llvm::SmallVector<Type, 4> expected;
  auto operation = getValue();
  if (operation == "rgb")
    expected = {integer, integer, integer};
  else if (operation == "rgba")
    expected = {integer, integer, integer, scalar};
  else if (operation == "with-alpha")
    expected = {color, scalar};
  else if (operation == "mix")
    expected = {color, color, scalar};
  if (expected.empty() || !llvm::equal(getInputs().getTypes(), expected))
    return emitOpError("unknown color function or invalid operands");
  return success();
}

LogicalResult FormatFixedOp::verify() {
  unsigned precision;
  if (getValue().getAsInteger(10, precision) || precision > 20)
    return emitOpError("fixed precision must be between 0 and 20");
  return success();
}

LogicalResult LogOp::verify() {
  if (auto callback = (*this)->getParentOfType<CallbackOp>();
      callback && callback.getPure())
    return emitOpError("logging is not allowed in a pure callback");
  return success();
}

LogicalResult HandlerOp::verify() {
  return verifyCallback(*this, getBody(), getParameters());
}

std::optional<double> parseFloatLiteral(llvm::StringRef spelling) {
  double value;
  if (spelling.getAsDouble(value) || !std::isfinite(value))
    return std::nullopt;
  return value;
}

std::optional<llvm::SmallVector<double, 6>>
parseGeometryLiteral(Type type, llvm::StringRef spelling) {
  unsigned size = isa<Transform3DType>(type) ? 12
                  : isa<Transform2DType>(type) ? 6
                  : isa<Quaternion3DType>(type) ? 4
                  : isa<Point3DType, Vector3DType>(type) ? 3
                  : isa<Point2DType, Vector2DType>(type) ? 2
                                                       : 0;
  if (size == 0)
    return std::nullopt;
  llvm::SmallVector<llvm::StringRef, 6> parts;
  spelling.split(parts, ' ', -1, false);
  if (parts.size() != size)
    return std::nullopt;
  llvm::SmallVector<double, 6> values;
  for (auto part : parts) {
    auto value = parseFloatLiteral(part);
    if (!value)
      return std::nullopt;
    values.push_back(*value);
  }
  return values;
}

std::optional<RotationTrackKeys> parseRotationTrackLiteral(llvm::StringRef spelling) {
  llvm::SmallVector<llvm::StringRef, 10> parts;
  spelling.split(parts, ' ', -1, false);
  if (parts.size() % 5 != 0)
    return std::nullopt;
  RotationTrackKeys keys;
  keys.reserve(parts.size());
  double previous = -1.0;
  for (auto [index, part] : llvm::enumerate(parts)) {
    auto value = parseFloatLiteral(part);
    if (!value)
      return std::nullopt;
    if (index % 5 == 0) {
      if (*value < 0.0 || *value <= previous)
        return std::nullopt;
      previous = *value;
    }
    keys.push_back(*value);
  }
  return keys;
}

LogicalResult LiteralOp::verify() {
  auto type = getResult().getType();
  auto spelling = getValue();
  bool valid = false;
  if (isa<IntType>(type)) {
    int64_t value;
    valid = !spelling.getAsInteger(10, value);
  } else if (isa<FloatType, LengthType, PercentType>(type)) {
    valid = parseFloatLiteral(spelling).has_value();
  } else if (isa<Point2DType, Vector2DType, Transform2DType, Transform3DType, Point3DType, Vector3DType, Quaternion3DType>(type)) {
    valid = parseGeometryLiteral(type, spelling).has_value();
  } else if (isa<TextureData2DType, TextureData3DType>(type)) {
    const bool volume = isa<TextureData3DType>(type);
    const auto [dimensions, hex] = spelling.split(':');
    llvm::SmallVector<llvm::StringRef, 3> fields;
    dimensions.split(fields, 'x', 3);
    size_t bytes = 4;
    const auto limit = volume ? MaxVolumeDataDimension : MaxTextureDataDimension;
    valid = fields.size() == (volume ? 3 : 2) && llvm::all_of(fields, [&](llvm::StringRef field) {
      unsigned side;
      if (field.getAsInteger(10, side) || side == 0 || side > limit ||
          bytes > MaxProceduralTextureBytes / side)
        return false;
      bytes *= side;
      return true;
    });
    valid = spelling.empty() || (valid && bytes <= MaxProceduralTextureBytes &&
        hex.size() == 2 * bytes && llvm::all_of(hex, [](char c) { return llvm::isHexDigit(c); }));
  } else if (isa<RotationTrack3DType>(type)) {
    valid = parseRotationTrackLiteral(spelling).has_value();
  } else if (isa<ProjectedPoint3DType, SurfaceAnchor3DType, ViewRay3DType, Bounds2DType, RenderStats3DType, Hit3DType, Instance3DType, InstanceTable3DType, MeshAsset3DType, MeshNode3DType, MeshMaterial3DType, Bounds3DType, WalkResult3DType, PhysicsWorld3DType, SceneModel3DType, PhysicsContact3DType, PhysicsHit3DType>(type)) {
    valid = spelling.empty();
  } else if (isa<BoolType>(type)) {
    valid = spelling == "true" || spelling == "false";
  } else if (isa<LogLevelType>(type)) {
    valid = llvm::StringSwitch<bool>(spelling)
                .Cases({"trace", "debug", "info", "warn", "error"}, true)
                .Default(false);
  } else if (isa<ImageFitType>(type)) {
    valid = spelling == "fill" || spelling == "contain" ||
            spelling == "cover" || spelling == "preserve";
  } else if (isa<ImageTileModeType>(type)) {
    valid = spelling == "stretch" || spelling == "repeat" || spelling == "round";
  } else if (isa<ImageHorizontalAlignmentType>(type)) {
    valid = spelling == "left" || spelling == "center" || spelling == "right";
  } else if (isa<ImageVerticalAlignmentType>(type)) {
    valid = spelling == "top" || spelling == "center" || spelling == "bottom";
  } else if (isa<ImageRenderingType>(type)) {
    valid = spelling == "smooth" || spelling == "pixelated";
  } else if (isa<ButtonDisplayType>(type)) {
    valid = spelling == "icon-only" || spelling == "text-only" ||
            spelling == "text-beside-icon" || spelling == "text-under-icon";
  } else if (isa<LayoutAlignmentType>(type)) {
    valid = spelling == "stretch" || spelling == "center" ||
            spelling == "start" || spelling == "end" ||
            spelling == "space-between" || spelling == "space-around" ||
            spelling == "space-evenly";
  } else if (isa<CrossAxisAlignmentType>(type)) {
    valid = spelling == "auto" || spelling == "stretch" ||
            spelling == "start" || spelling == "end" || spelling == "center" ||
            spelling == "baseline";
  } else if (isa<OrientationType>(type)) {
    valid = spelling == "horizontal" || spelling == "vertical";
  } else if (isa<FlickDirectionType>(type)) {
    valid = spelling == "both" || spelling == "horizontal" || spelling == "vertical";
  } else if (isa<FlickBoundsBehaviorType>(type)) {
    valid = spelling == "stop-at-bounds" || spelling == "drag-over-bounds" ||
            spelling == "overshoot-bounds" || spelling == "drag-and-overshoot-bounds";
  } else if (isa<FlickBoundsMovementType>(type)) {
    valid = spelling == "follow-bounds-behavior" || spelling == "stop-at-bounds";
  } else if (isa<LayoutDirectionType>(type)) {
    valid = spelling == "left-to-right" || spelling == "right-to-left";
  } else if (isa<FlexboxLayoutDirectionType>(type)) {
    valid = spelling == "row" || spelling == "row-reverse" ||
            spelling == "column" || spelling == "column-reverse";
  } else if (isa<FlexboxLayoutWrapType>(type)) {
    valid = spelling == "wrap" || spelling == "no-wrap" || spelling == "wrap-reverse";
  } else if (isa<DialInputModeType>(type)) {
    valid = spelling == "circular" || spelling == "horizontal" ||
            spelling == "vertical";
  } else if (isa<ScrollBarPolicyType>(type)) {
    valid = spelling == "as-needed" || spelling == "always-on" ||
            spelling == "always-off";
  } else if (isa<ScrollSnapModeType>(type)) {
    valid = spelling == "none" || spelling == "always" || spelling == "on-release";
  } else if (isa<ScrollAlignmentType>(type)) {
    valid = spelling == "beginning" || spelling == "center" ||
            spelling == "end" || spelling == "visible" || spelling == "contain";
  } else if (isa<TextWrapType>(type)) {
    valid = spelling == "word-wrap" || spelling == "no-wrap" ||
            spelling == "char-wrap";
  } else if (isa<MouseSelectionModeType>(type)) {
    valid = spelling == "characters" || spelling == "words" || spelling == "caret";
  } else if (isa<InputValidityType>(type)) {
    valid = spelling == "invalid" || spelling == "intermediate" || spelling == "acceptable";
  } else if (isa<TextHorizontalAlignmentType>(type)) {
    valid = spelling == "start" || spelling == "end" || spelling == "left" ||
            spelling == "center" || spelling == "right";
  } else if (isa<TextVerticalAlignmentType>(type)) {
    valid = spelling == "top" || spelling == "center" || spelling == "bottom";
  } else if (isa<TextOverflowType>(type)) {
    valid = spelling == "clip" || spelling == "elide";
  } else if (isa<CursorShapeType>(type)) {
    valid = llvm::StringSwitch<bool>(spelling)
                .Cases({"auto", "default", "pointer", "text", "crosshair", "move",
                        "grab", "grabbing", "not-allowed", "wait", "help",
                        "resize-horizontal", "resize-vertical", "zoom-in", "zoom-out"}, true)
                .Default(false);
  } else if (isa<InputModeType>(type)) {
    valid = spelling == "text" || spelling == "password" || spelling == "number" ||
            spelling == "decimal" || spelling == "search" || spelling == "email" ||
            spelling == "url" || spelling == "tel";
  } else if (isa<InputPurposeType>(type)) {
    valid = llvm::StringSwitch<bool>(spelling)
                .Cases({"auto", "username", "current-password", "new-password", "one-time-code",
                        "email", "tel", "name", "given-name", "middle-name", "family-name",
                        "street-address", "address-line1", "address-line2", "address-city",
                        "address-region", "postal-code", "country-name", "address-sublocality"},
                       true)
                .Default(false);
  } else if (isa<KeyboardCapitalizationType>(type)) {
    valid = spelling == "auto" || spelling == "none" || spelling == "words" ||
            spelling == "sentences" || spelling == "characters";
  } else if (isa<ReturnKeyType>(type)) {
    valid = spelling == "auto" || spelling == "next" || spelling == "done";
  } else if (isa<AccessibleLiveType>(type)) {
    valid = spelling == "off" || spelling == "polite" || spelling == "assertive";
  } else if (isa<ColorSchemeType>(type)) {
    valid = spelling == "system" || spelling == "light" || spelling == "dark";
  } else if (isa<ApplicationStateType>(type)) {
    valid = spelling == "active" || spelling == "inactive" || spelling == "background";
  } else if (isa<SceneToneMapType>(type)) {
    valid = spelling == "none" || spelling == "linear" || spelling == "reinhard" ||
            spelling == "aces" || spelling == "hejl-dawson" || spelling == "filmic";
  } else if (isa<FileDialogModeType>(type)) {
    valid = spelling == "open-file" || spelling == "open-files" ||
            spelling == "save-file" || spelling == "select-folder" || spelling == "select-folders";
  } else if (isa<MessageLevelType>(type)) {
    valid = spelling == "info" || spelling == "warning" || spelling == "error";
  } else if (isa<MessageButtonsType>(type)) {
    valid = spelling == "ok" || spelling == "ok-cancel" ||
            spelling == "yes-no" || spelling == "yes-no-cancel";
  } else if (isa<CheckStateType>(type)) {
    valid = spelling == "unchecked" || spelling == "partially-checked" ||
            spelling == "checked";
  } else if (isa<DialogRoleType>(type)) {
    valid = spelling == "accept" || spelling == "reject";
  } else if (isa<PointerEventKindType>(type)) {
    valid = spelling == "down" || spelling == "move" || spelling == "up" || spelling == "cancel";
  } else if (isa<PointerButtonType>(type)) {
    valid = spelling == "primary" || spelling == "secondary" || spelling == "middle";
  } else if (isa<KeyEventType, KeyModifiersType, WheelEventType, PointerEventType, TouchPointType, TouchPointsType>(type)) {
    valid = spelling.empty();
  } else if (isa<FocusReasonType>(type)) {
    valid = llvm::StringSwitch<bool>(spelling)
                .Cases({"programmatic", "tab-navigation", "pointer-click", "popup-activation",
                        "window-activation", "accessibility", "layout-change", "keyboard-navigation"}, true)
                .Default(false);
  } else if (isa<EventResultType>(type)) {
    valid = spelling == "accept" || spelling == "reject";
  } else if (isa<DragActionType>(type)) {
    valid = spelling == "none" || spelling == "copy" || spelling == "move" ||
            spelling == "link";
  } else if (isa<SwipeSideType>(type)) {
    valid = spelling == "closed" || spelling == "left" || spelling == "right";
  } else if (isa<StandardButtonKindType>(type)) {
    valid = llvm::StringSwitch<bool>(spelling)
                .Cases({"ok", "open", "save", "save-all", "cancel", "close",
                        "apply", "reset", "restore-defaults", "help", "yes",
                        "yes-to-all", "no", "no-to-all", "abort", "retry",
                        "ignore", "discard"}, true)
                .Default(false);
  } else if (isa<DrawerEdgeType>(type)) {
    valid = spelling == "left" || spelling == "right" || spelling == "top" ||
            spelling == "bottom";
  } else if (isa<PopupPlacementType>(type)) {
    valid = spelling == "below" || spelling == "above" || spelling == "left" ||
            spelling == "right" || spelling == "offset";
  } else if (isa<SelectionTargetType>(type)) {
    valid = spelling == "rows" || spelling == "cells" || spelling == "columns";
  } else if (isa<SelectionGestureType>(type)) {
    valid = spelling == "auto" || spelling == "drag" || spelling == "press-and-hold";
  } else if (isa<StringType>(type)) {
    auto value = llvm::json::parse(spelling);
    if (value)
      valid = value->getAsString().has_value();
    else
      llvm::consumeError(value.takeError());
  } else if (isa<ColorType>(type)) {
    const auto length = spelling.size();
    valid = (length == 4 || length == 5 || length == 7 || length == 9) &&
            spelling.consume_front("#") &&
            spelling.find_first_not_of("0123456789abcdefABCDEF") ==
                llvm::StringRef::npos;
  }
  if (!valid)
    return emitOpError("literal spelling does not match result type ") << type;
  return success();
}

LogicalResult UnaryOp::verify() {
  auto type = getInput().getType();
  auto op = getValue();
  if (op == "!" ? isa<BoolType>(type)
                : (op == "+" || op == "-") && isa<IntType, FloatType, LengthType>(type))
    return success();
  return emitOpError("invalid operand or result type for operator '") << op << "'";
}

LogicalResult BinaryOp::verify() {
  auto left = getLhs().getType(), right = getRhs().getType();
  auto op = getValue();
  Type expected;
  if (op == "==" || op == "!=") {
    if (left == right)
      expected = BoolType::get(getContext());
  } else if (op == "<" || op == "<=" || op == ">" || op == ">=") {
    if (left == right && isa<IntType, FloatType, LengthType, DateType, TimeType>(left))
      expected = BoolType::get(getContext());
  } else if (op == "&&" || op == "||") {
    if (left == right && isa<BoolType>(left))
      expected = left;
  } else if (op == "%") {
    if (left == right && isa<IntType>(left))
      expected = left;
  } else if (op == "+" || op == "-" || op == "*" || op == "/") {
    if (left == right && isa<IntType, FloatType>(left)) {
      expected = left;
    } else if (left == right && isa<LengthType>(left)) {
      if (op == "+" || op == "-")
        expected = left;
      else if (op == "/")
        expected = FloatType::get(getContext());
    } else if ((op == "*" || op == "/") && isa<LengthType>(left) && isa<FloatType>(right)) {
      expected = left;
    } else if (op == "*" && isa<FloatType>(left) && isa<LengthType>(right)) {
      expected = right;
    } else if (op == "+" && left == right && isa<StringType>(left)) {
      expected = left;
    }
  }
  if (expected == getResult().getType())
    return success();
  return emitOpError("invalid operand or result type for operator '") << op << "'";
}

OpFoldResult SelectOp::fold(FoldAdaptor) {
  // The backend evaluates expressions at their use site. Equal arms do not
  // eliminate the need to evaluate a condition that may read or call.
  if (auto constant = getCondition().getDefiningOp<LiteralOp>()) {
    if (constant.getValue() == "true")
      return getOnTrue();
    if (constant.getValue() == "false")
      return getOnFalse();
  }
  return {};
}

static std::optional<double> gradientOffset(GradientStopOp stop) {
  auto literal = stop.getOffset().getDefiningOp<LiteralOp>();
  auto offset = literal ? parseFloatLiteral(literal.getValue()) : std::nullopt;
  if (!offset || *offset < 0.0 || *offset > 1.0)
    return std::nullopt;
  return offset;
}

LogicalResult GradientStopOp::verify() {
  if (!gradientOffset(*this))
    return emitOpError("offset must be a constant between 0 and 1");
  return success();
}

static LogicalResult verifyGradient(Operation *op, ValueRange stops) {
  if (stops.empty())
    return op->emitOpError("requires at least one color stop");
  double previous = 0.0;
  for (Value value : stops) {
    auto stop = value.getDefiningOp<GradientStopOp>();
    auto offset = stop ? gradientOffset(stop) : std::nullopt;
    if (!offset || *offset < previous)
      return op->emitOpError(
          "requires ordered gradient stops with constant offsets");
    previous = *offset;
  }
  return success();
}

LogicalResult LinearGradientOp::verify() {
  return verifyGradient(*this, getStops());
}

LogicalResult RadialGradientOp::verify() {
  return verifyGradient(*this, getStops());
}

using Components = llvm::StringMap<ComponentOp>;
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

static bool staticPropertyOwner(Operation *op) {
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
                "texture-width", "texture-height", "render-scale"}, true)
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

static bool validControlAlias(ElementOp element, llvm::StringRef name, Type type) {
  if (!element || !staticPropertyOwner(element))
    return false;
  auto kind = element.getItemKind();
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

static bool matchesDeclaredType(Type type, llvm::StringRef declared) {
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
  if (auto callback = (*this)->getParentOfType<CallbackOp>();
      callback && callback.getPure().value_or("false") == "true")
    return emitOpError("model edits are not allowed in a pure callback");
  if (!getModel().getDefiningOp<ReadOp>())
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
  while (isa<IfOp, ForOp, EnumMatchOp, EnumCaseOp>(scope))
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
                               handler.getName() == "link-activated") ||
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
  if (callback.getPure() != target.getPure())
    return callback.emitOpError("callback purity must match its target");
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

static bool focusTargetKind(ItemKind kind) {
  return llvm::is_contained(std::initializer_list<ItemKind>{ItemKind::FocusScope,
                                                  ItemKind::Loader,
                                                  ItemKind::TextInput,
                                                  ItemKind::LineEdit,
                                                  ItemKind::TextEdit,
                                                  ItemKind::TextArea,
                                                  ItemKind::SearchField,
                                                  ItemKind::StyledText,
                                                  ItemKind::Button,
                                                  ItemKind::ToolButton,
                                                  ItemKind::RoundButton,
                                                  ItemKind::DelayButton,
                                                  ItemKind::DialogButton,
                                                  ItemKind::StandardButton,
                                                  ItemKind::Slider,
                                                  ItemKind::Dial,
                                                  ItemKind::SpinBox,
                                                  ItemKind::DoubleSpinBox,
                                                  ItemKind::ComboBox,
                                                  ItemKind::Calendar,
                                                  ItemKind::MonthGrid,
                                                  ItemKind::ScrollBar,
                                                  ItemKind::CheckBox,
                                                  ItemKind::Switch,
                                                  ItemKind::RadioButton,
                                                  ItemKind::RadioGroup,
                                                  ItemKind::Tab,
                                                  ItemKind::TabButton,
                                                  ItemKind::SwipeView,
                                                  ItemKind::SwipeDelegate,
                                                  ItemKind::StackView,
                                                  ItemKind::ListView,
                                                  ItemKind::GridView,
                                                  ItemKind::StandardListView,
                                                  ItemKind::TreeView,
                                                  ItemKind::TableView,
                                                  ItemKind::StandardTableView,
                                                  ItemKind::GroupBox,
                                                  ItemKind::Expander,
                                                  ItemKind::PageIndicator,
                                                  ItemKind::Tumbler,
                                                  ItemKind::PathView},
                            kind);
}

using ComboValueTypes = llvm::DenseMap<Operation *, std::string>;

static LogicalResult verifyReferences(ComponentOp component,
                                      const Components &components,
                                      const ComboValueTypes &comboValues) {
  Owners owners;
  owners.try_emplace("root", component.getOperation());
  auto indexed = component.walk([&](Operation *op) -> WalkResult {
    if (auto instance = dyn_cast<InstanceOp>(op)) {
      if (auto target = components.lookup(instance.getComponent()); !target || target.getGlobal()) {
        op->emitOpError("unknown component ") << instance.getComponent();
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

  for (auto &entry : owners) {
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
      if (properties.count(callback.getName()) || !callbacks.insert(callback.getName()).second)
        return callback.emitOpError("duplicate or conflicting callback ") << callback.getName();
    }
  }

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
  llvm::StringMap<llvm::SmallVector<llvm::StringRef>> checkGroupLinks;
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
    } else if (isa<GeometryReadOp, SpatialPoseQueryOp, Camera2DQueryOp, Trigger3DReadOp>(op)) {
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
          (!within && target.getItemKind() == ItemKind::RadioGroup)) {
        result = op->emitOpError("requires a focus state property on its owning element");
      } else {
        for (auto current = target; current; current = current->getParentOfType<ElementOp>())
          if (!current.getBody().front().getOps<RepeatOp>().empty()) {
            result = op->emitOpError("focus bindings on repeated elements require a component delegate");
            break;
          }
      }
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
      if (tableEdit) {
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
    } else if (auto invoke = dyn_cast<InvokeOp>(op))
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
          llvm::StringSet<> seen;
          for (auto item : array.getItems())
            if (failed(verifyStackRoute(op, view, item, &seen)))
              return WalkResult::interrupt();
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

static LogicalResult verifyInstanceTree(ComponentOp component,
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

using Fields = llvm::SmallVector<std::pair<std::string, std::string>>;
using Records = llvm::StringMap<Fields>;

struct EnumVariantLayout {
  bool tuple = false;
  Fields fields;
};
using EnumLayouts = llvm::StringMap<llvm::SmallVector<EnumVariantLayout>>;

static bool recordIdentifier(llvm::StringRef name) {
  if (name.empty() || name.starts_with("__") ||
      llvm::StringSwitch<bool>(name)
          .Cases({"_", "self", "Self", "super", "crate", "root"}, true)
          .Default(false))
    return false;
  return (llvm::isAlpha(name.front()) || name.front() == '_') &&
         llvm::all_of(name, [](char c) {
           return llvm::isAlnum(c) || c == '_' || c == '-';
         });
}

static bool recordScalarType(llvm::StringRef type) {
  return llvm::StringSwitch<bool>(type)
      .Cases({"int", "float", "bool", "string", "styled-text", "length", "color", "brush",
              "point2d", "vector2d", "transform2d", "transform3d", "Point2D", "Vector2D", "Transform2D", "Transform3D",
              "point3d", "Point3D", "vector3d", "Vector3D", "quaternion3d", "Quaternion3D", "rotationtrack3d", "RotationTrack3D", "hit3d", "Hit3D",
              "projectedpoint3d", "ProjectedPoint3D", "surfaceanchor3d", "SurfaceAnchor3D", "viewray3d", "ViewRay3D", "bounds2d", "Bounds2D", "renderstats3d", "RenderStats3D", "instance3d", "Instance3D", "instancetable3d", "InstanceTable3D", "texturedata2d", "TextureData2D", "texturedata3d", "TextureData3D", "meshasset3d", "MeshAsset3D", "meshnode3d", "MeshNode3D", "meshmaterial3d", "MeshMaterial3D", "bounds3d", "Bounds3D", "walkresult3d", "WalkResult3D",
              "physicsworld3d", "PhysicsWorld3D", "scenemodel3d", "SceneModel3D", "physicscontact3d", "PhysicsContact3D",
              "physicshit3d", "PhysicsHit3D",
              "image", "LogLevel", "ImageFit", "ImageTileMode", "ImageHorizontalAlignment", "ImageVerticalAlignment", "ImageRendering", "ButtonDisplay",
              "LayoutAlignment", "CrossAxisAlignment",
              "Orientation", "FlickDirection", "FlickBoundsBehavior", "FlickBoundsMovement", "LayoutDirection", "FlexboxLayoutDirection", "FlexboxLayoutWrap", "DialInputMode", "ScrollBarPolicy", "ScrollSnapMode", "ScrollAlignment", "TextWrap", "MouseSelectionMode", "InputValidity",
              "TextHorizontalAlignment", "TextVerticalAlignment", "TextOverflow", "InputType", "InputPurpose", "KeyboardCapitalization", "ReturnKey", "AccessibleLive", "CursorShape", "ColorScheme", "ApplicationState", "SceneToneMap", "FileDialogMode", "MessageLevel", "MessageButtons",
              "DialogRole", "StandardButtonKind", "SwipeSide", "DragAction", "KeyEvent", "KeyModifiers", "WheelEvent", "PointerEvent", "PointerEventKind", "PointerButton", "PointerButtons", "TouchPoint", "EventResult", "FocusReason", "DrawerEdge", "PopupPlacement", "SelectionTarget", "SelectionGesture", "Date", "Time", "Font", "CheckState"},
             true)
      .Default(false);
}

static std::optional<llvm::StringRef> recordListElement(llvm::StringRef type) {
  if (type.consume_front("[") && type.consume_back("]") && recordIdentifier(type))
    return type;
  return std::nullopt;
}

static bool validRecordFieldType(llvm::StringRef type) {
  if (recordScalarType(type) || recordIdentifier(type))
    return true;
  auto element = recordListElement(type);
  return element && (*element == "int" || *element == "string" || !recordScalarType(*element));
}

static LogicalResult indexRecord(RecordDeclOp record, Records &records, EnumLayouts &enums) {
  if (!recordIdentifier(record.getSymName()) ||
      recordScalarType(record.getSymName()))
    return record.emitOpError("invalid record name");
  auto parsed = llvm::json::parse(record.getFields());
  if (!parsed) {
    llvm::consumeError(parsed.takeError());
    return record.emitOpError("invalid record fields");
  }
  auto *array = parsed->getAsArray();
  if (!array || array->empty())
    return record.emitOpError("requires at least one record field");
  Fields fields;
  llvm::StringSet<> names;
  for (auto &value : *array) {
    auto *object = value.getAsObject();
    auto name = object ? object->getString("name") : std::nullopt;
    auto type = object ? object->getString("ty") : std::nullopt;
    auto rustName = name.value_or("").str();
    std::replace(rustName.begin(), rustName.end(), '-', '_');
    if (!name || !recordIdentifier(*name) || !names.insert(rustName).second ||
        !type || !validRecordFieldType(*type))
      return record.emitOpError(
          "record fields require unique names and supported types");
    fields.emplace_back(name->str(), type->str());
  }
  if (auto variants = record->getAttrOfType<ArrayAttr>("variants")) {
    if (variants.empty() || fields.size() != 1 ||
        fields.front().first != "discriminant" || fields.front().second != "int")
      return record.emitOpError("an enum requires variants and an integer discriminant");
    llvm::StringSet<> variantNames;
    for (Attribute variant : variants) {
      auto name = dyn_cast<StringAttr>(variant);
      if (!name || !recordIdentifier(name.getValue()))
        return record.emitOpError("invalid enum variant name");
      auto normalized = name.getValue().str();
      std::replace(normalized.begin(), normalized.end(), '-', '_');
      if (!variantNames.insert(normalized).second)
        return record.emitOpError("duplicate enum variant ") << name.getValue();
    }
    llvm::SmallVector<EnumVariantLayout> layouts;
    if (auto payloads = record->getAttrOfType<StringAttr>("variant_payloads")) {
      auto parsed = llvm::json::parse(payloads.getValue());
      if (!parsed) {
        llvm::consumeError(parsed.takeError());
        return record.emitOpError("invalid enum payload schema");
      }
      auto *array = parsed->getAsArray();
      if (!array || array->size() != variants.size())
        return record.emitOpError("enum payloads must match the declared variants");
      for (auto [index, value] : llvm::enumerate(*array)) {
        const auto *variant = value.getAsObject();
        auto name = variant ? variant->getString("name") : std::nullopt;
        auto shape = variant ? variant->getString("shape") : std::nullopt;
        const auto *payload = variant ? variant->getArray("fields") : nullptr;
        if (!name || *name != cast<StringAttr>(variants[index]).getValue() ||
            !shape || !payload ||
            (*shape != "unit" && *shape != "tuple" && *shape != "named") ||
            ((*shape == "unit") != payload->empty()))
          return record.emitOpError("invalid variant payload declaration");
        EnumVariantLayout layout;
        layout.tuple = *shape == "tuple";
        llvm::StringSet<> fieldNames;
        for (auto [fieldIndex, value] : llvm::enumerate(*payload)) {
          const auto *field = value.getAsObject();
          auto fieldName = field ? field->getString("name") : std::nullopt;
          auto type = field ? field->getString("ty") : std::nullopt;
          auto normalized = fieldName.value_or("").str();
          std::replace(normalized.begin(), normalized.end(), '-', '_');
          auto positional = ("_" + llvm::Twine(fieldIndex)).str();
          if (!fieldName || !recordIdentifier(*fieldName) ||
              *fieldName == "discriminant" || !fieldNames.insert(normalized).second ||
              (layout.tuple && *fieldName != positional) ||
              !type || !validRecordFieldType(*type))
            return record.emitOpError("invalid enum payload field");
          layout.fields.emplace_back(fieldName->str(), type->str());
        }
        layouts.push_back(std::move(layout));
      }
    } else {
      layouts.resize(variants.size());
    }
    enums.try_emplace(record.getSymName(), std::move(layouts));
  } else if (record->hasAttr("variant_payloads")) {
    return record.emitOpError("payloads require an enum declaration");
  }
  if (!records.try_emplace(record.getSymName(), std::move(fields)).second)
    return record.emitOpError("duplicate record ") << record.getSymName();
  return success();
}

static LogicalResult verifyRecordLayouts(ModuleOp module, const Records &records,
                                         const EnumLayouts &enums) {
  llvm::StringMap<RecordDeclOp> declarations;
  for (auto record : module.getBody()->getOps<RecordDeclOp>())
    declarations.try_emplace(record.getSymName(), record);
  llvm::StringSet<> active, done;
  auto visit = [&](auto &&visit, RecordDeclOp record) -> LogicalResult {
    auto name = record.getSymName();
    if (done.contains(name))
      return success();
    if (!active.insert(name).second)
      return record.emitOpError("cyclic record layout involving ") << name;
    auto visitFields = [&](const Fields &fields) -> LogicalResult {
      for (const auto &field : fields) {
        llvm::StringRef type = field.second;
        if (recordScalarType(type) || type == "[int]" || type == "[string]")
          continue;
        auto target = declarations.find(recordListElement(type).value_or(type));
        if (target == declarations.end())
          return record.emitOpError("unknown record type ") << field.second;
        if (failed(visit(visit, target->second)))
          return failure();
      }
      return success();
    };
    if (failed(visitFields(records.find(name)->second)))
      return failure();
    if (auto found = enums.find(name); found != enums.end())
      for (auto &variant : found->second)
        if (failed(visitFields(variant.fields)))
          return failure();
    active.erase(name);
    done.insert(name);
    return success();
  };
  for (auto record : module.getBody()->getOps<RecordDeclOp>())
    if (failed(visit(visit, record)))
      return failure();
  return success();
}

static std::optional<llvm::StringRef> recordFieldType(
    const Records &records, const EnumLayouts &enums, llvm::StringRef record, llvm::StringRef path) {
  while (!path.empty()) {
    if (enums.contains(record))
      return std::nullopt;
    auto schema = records.find(record);
    if (schema == records.end())
      return std::nullopt;
    auto [name, rest] = path.split('.');
    auto field = llvm::find_if(schema->second, [&](const auto &entry) {
      return entry.first == name;
    });
    if (field == schema->second.end())
      return std::nullopt;
    if (name.size() == path.size())
      return field->second;
    record = field->second;
    path = rest;
  }
  return std::nullopt;
}

static bool numericModelField(const Records &records, const EnumLayouts &enums,
                              llvm::StringRef record, llvm::StringRef path,
                              bool allowNested, bool allowCount) {
  if (auto count = path; count.consume_back("[]")) {
    auto type = recordFieldType(records, enums, record, count);
    return allowCount && type && recordListElement(*type).has_value();
  }
  if (auto split = path.find("[]."); split != llvm::StringRef::npos) {
    if (!allowNested)
      return false;
    auto model = recordFieldType(records, enums, record, path.take_front(split));
    auto row = model ? recordListElement(*model) : std::nullopt;
    if (!row)
      return false;
    record = *row;
    path = path.drop_front(split + 3);
  }
  auto type = recordFieldType(records, enums, record, path);
  return type == "int" || type == "float";
}

static LogicalResult verifyStandardTable(ElementOp table, const Records &records, const EnumLayouts &enums) {
  auto &body = table.getBody().front();
  auto bindings = body.getOps<BindOp>();
  auto model = llvm::find_if(bindings, [](BindOp bind) {
    return bind.getName() == "model";
  });
  if (model == bindings.end())
    return table.emitOpError("missing record model");
  auto record = dyn_cast<RecordListType>((*model).getInput().getType());
  if (!record)
    return (*model).emitOpError("requires a record list");
  if (!records.contains(record.getName()))
    return (*model).emitOpError("unknown record type ") << record.getName();
  auto verifyField = [&](BindOp field) -> LogicalResult {
    auto literal = field.getInput().getDefiningOp<LiteralOp>();
    if (!literal)
      return field.emitOpError("field requires a constant string");
    auto parsed = llvm::json::parse(literal.getValue());
    if (!parsed) {
      llvm::consumeError(parsed.takeError());
      return field.emitOpError("field requires a constant string");
    }
    auto name = parsed->getAsString();
    if (!name)
      return field.emitOpError("field requires a constant string");
    auto type = recordFieldType(records, enums, record.getName(), *name);
    if (!type)
      return field.emitOpError("record has no field ") << *name;
    if (!llvm::StringSwitch<bool>(*type)
             .Cases({"string", "int", "float", "bool", "Date", "Time"}, true)
             .Default(false))
      return field.emitOpError("field requires a string, int, float, bool, Date or Time field");
    return success();
  };
  for (auto bind : bindings)
    if (bind.getName() == "row-header-field" && failed(verifyField(bind)))
      return failure();
  for (auto column : body.getOps<ElementOp>()) {
    if (column.getItemKind() != ItemKind::TableColumn)
      continue;
    auto columnBindings = column.getBody().front().getOps<BindOp>();
    auto role = llvm::find_if(columnBindings, [](BindOp bind) {
      return bind.getName() == "field";
    });
    if (role == columnBindings.end())
      return column.emitOpError("missing record field");
    if (failed(verifyField(*role)))
      return failure();
  }
  return success();
}

static FailureOr<std::string> comboRole(BindOp binding, llvm::StringRef fallback) {
  if (!binding)
    return fallback.str();
  if (auto literal = binding.getInput().getDefiningOp<LiteralOp>()) {
    auto parsed = llvm::json::parse(literal.getValue());
    if (parsed) {
      if (auto role = parsed->getAsString())
        return role->str();
    } else {
      llvm::consumeError(parsed.takeError());
    }
  }
  binding.emitOpError("ComboBox role requires a constant string");
  return failure();
}

static LogicalResult verifyComboModel(ElementOp combo, const Records &records, const EnumLayouts &enums,
                                      ComboValueTypes &comboValues) {
  auto &body = combo.getBody().front();
  auto kind = combo.getItemKind();
  BindOp model, textRole, valueRole, enabledRole;
  for (auto bind : body.getOps<BindOp>()) {
    if (bind.getName() == "model") model = bind;
    if (bind.getName() == "text-role") textRole = bind;
    if (bind.getName() == "value-role") valueRole = bind;
    if (bind.getName() == "enabled-role") enabledRole = bind;
  }
  auto record = model ? dyn_cast<RecordListType>(model.getInput().getType()) : RecordListType();
  if (!record && (textRole || valueRole || enabledRole))
    return combo.emitOpError() << kind << " roles require a record model";

  std::string expected = "string";
  if (record) {
    auto text = comboRole(textRole, "text");
    if (failed(text)) return failure();
    auto value = comboRole(valueRole, *text);
    if (failed(value)) return failure();
    if (!records.contains(record.getName()))
      return model.emitOpError("unknown record type ") << record.getName();
    if (recordFieldType(records, enums, record.getName(), *text) != "string")
      return model.emitOpError() << kind << " text-role requires a string field named " << *text;
    if (enabledRole) {
      auto enabled = comboRole(enabledRole, "");
      if (failed(enabled)) return failure();
      if (recordFieldType(records, enums, record.getName(), *enabled) != "bool")
        return enabledRole.emitOpError("ComboBox enabled-role requires a bool field named ") << *enabled;
    }
    auto type = recordFieldType(records, enums, record.getName(), *value);
    if (!type ||
        !llvm::StringSwitch<bool>(*type).Cases({"string", "int", "float", "bool", "Date", "Time"}, true).Default(false))
      return model.emitOpError() << kind << " value-role requires a scalar field named " << *value;
    expected = type->str();
  }

  if (kind == ItemKind::ComboBox || record)
    comboValues.try_emplace(combo.getOperation(), expected);
  bool byIndex = false;
  bool byValue = false;
  for (Operation &child : body) {
    if (isa<BindOp, ControlLinkOp>(child)) {
      auto name = child.getAttrOfType<StringAttr>("name").getValue();
      byIndex |= name == "current-index";
      byValue |= name == "current-value";
      if (name == "current-value") {
        if ((kind == ItemKind::Tumbler || kind == ItemKind::PathView) &&
            !record)
          return child.emitOpError() << "current-value requires a record " << kind << " model";
        if (comboValueTypeName(child.getOperand(0).getType()) != expected)
          return child.emitOpError() << kind << " current-value requires " << expected;
      }
    }
    if (auto handler = dyn_cast<HandlerOp>(child); handler && handler.getName() == "value-selected") {
      if (!record)
        return handler.emitOpError() << "value-selected requires a record " << kind << " model";
      auto parameters = llvm::json::parse(handler.getParameters());
      if (!parameters) {
        llvm::consumeError(parameters.takeError());
        return handler.emitOpError("value-selected requires one parameter");
      }
      auto *args = parameters->getAsArray();
      auto *arg = args && args->size() == 1 ? args->front().getAsObject() : nullptr;
      if (!arg || !arg->getString("name") || arg->getString("ty") != expected)
        return handler.emitOpError() << kind << " value-selected requires one " << expected << " parameter";
    }
  }
  if ((kind == ItemKind::Tumbler || kind == ItemKind::PathView) && byIndex &&
      byValue)
    return combo.emitOpError() << kind << " selection accepts either current-index or current-value";
  return success();
}

static LogicalResult verifyViewRecordField(ElementOp element, const Records &records, const EnumLayouts &enums,
                                           llvm::StringRef property, llvm::StringRef expected) {
  auto &body = element.getBody().front();
  BindOp role;
  Value model;
  bool hasFilterText = false;
  for (auto bind : body.getOps<BindOp>()) {
    hasFilterText |= bind.getName() == "filter-text";
    if (bind.getName() == property) {
      if (role)
        return bind.emitOpError("duplicate ") << property;
      role = bind;
    } else if (bind.getName() == "model")
      model = bind.getInput();
  }
  if (!role) {
    if (property == "filter-field" && hasFilterText)
      return element.emitOpError()
             << element.getItemKind() << " filter-text requires filter-field";
    return success();
  }
  if (element.getItemKind() != ItemKind::StandardListView &&
      element.getItemKind() != ItemKind::StandardTableView) {
    model = Value{};
    for (auto &child : body)
      if (isa<ElementOp, InstanceOp>(child) && !child.getRegion(0).empty())
        for (auto repeat : child.getRegion(0).front().getOps<RepeatOp>())
          model = repeat.getInput();
  }
  auto record = model ? dyn_cast<RecordListType>(model.getType()) : RecordListType();
  if (!record)
    return role.emitOpError() << property << " requires a record model";
  auto literal = role.getInput().getDefiningOp<LiteralOp>();
  if (!literal)
    return role.emitOpError() << property << " requires a constant string";
  auto parsed = llvm::json::parse(literal.getValue());
  if (!parsed) {
    llvm::consumeError(parsed.takeError());
    return role.emitOpError() << property << " requires a constant string";
  }
  auto name = parsed->getAsString();
  if (!name)
    return role.emitOpError() << property << " requires a constant string";
  if (recordFieldType(records, enums, record.getName(), *name) != expected)
    return role.emitOpError() << property << " requires a " << expected << " field named " << *name;
  return success();
}

static LogicalResult verifyEnumOperations(Operation *op,
                                         const EnumLayouts &enums) {
  if (auto make = dyn_cast<EnumConstructOp>(op)) {
    auto type = cast<RecordType>(make.getResult().getType());
    auto layout = enums.find(type.getName());
    if (layout == enums.end() || make.getTag() >= layout->second.size())
      return op->emitOpError("unknown enum variant");
    const auto &variant = layout->second[make.getTag()];
    if (make.getFields().size() != variant.fields.size() ||
        make.getPayload().size() != variant.fields.size())
      return op->emitOpError("wrong enum payload field count");
    llvm::StringSet<> seen;
    for (auto [index, entry] : llvm::enumerate(llvm::zip(make.getFields(), make.getPayload()))) {
      auto name = dyn_cast<StringAttr>(std::get<0>(entry));
      auto field = llvm::find_if(variant.fields, [&](const auto &field) {
        return name && field.first == name.getValue();
      });
      if (field == variant.fields.end() || !seen.insert(name.getValue()).second ||
          (variant.tuple && field->first != variant.fields[index].first) ||
          !matchesDeclaredType(std::get<1>(entry).getType(), field->second))
        return op->emitOpError("invalid enum payload field or type");
    }
  } else if (auto match = dyn_cast<EnumMatchOp>(op)) {
    auto type = cast<RecordType>(match.getSubject().getType());
    auto layout = enums.find(type.getName());
    if (layout == enums.end() ||
        static_cast<size_t>(std::distance(match.getBody().front().getOps<EnumCaseOp>().begin(),
                                         match.getBody().front().getOps<EnumCaseOp>().end())) !=
            layout->second.size())
      return op->emitOpError("match must cover all variants of its enum type");
  } else if (auto legacy = dyn_cast<MatchEnumOp>(op)) {
    Value tag = legacy.getTag();
    if (auto literal = tag.getDefiningOp<LiteralOp>()) {
      unsigned index;
      if (!literal.getValue().getAsInteger(10, index) &&
          index < legacy.getArms().size())
        return success();
    } else if (auto field = tag.getDefiningOp<GetFieldOp>()) {
      auto type = cast<RecordType>(field.getInput().getType());
      auto layout = enums.find(type.getName());
      if (field.getValue() == "discriminant" && layout != enums.end() &&
          layout->second.size() == legacy.getArms().size())
        return success();
    }
    return op->emitOpError("legacy match requires a valid enum discriminant");
  } else if (auto parameter = dyn_cast<EnumParameterOp>(op)) {
    auto [scope, field] = parameter.getValue().rsplit('_');
    unsigned index;
    if (scope.empty() || field.getAsInteger(10, index))
      return op->emitOpError("invalid enum binding identifier");
    for (auto *parent = op->getParentOp(); parent; parent = parent->getParentOp()) {
      auto arm = dyn_cast<EnumCaseOp>(parent);
      if (!arm || arm.getName() != scope)
        continue;
      auto match = arm->getParentOfType<EnumMatchOp>();
      auto type = cast<RecordType>(match.getSubject().getType());
      auto layout = enums.find(type.getName());
      if (layout == enums.end() || arm.getOrdinal() >= layout->second.size())
        break;
      const auto &fields = layout->second[arm.getOrdinal()].fields;
      if (index >= fields.size() ||
          !matchesDeclaredType(parameter.getResult().getType(), fields[index].second))
        return op->emitOpError("invalid enum binding type or field index");
      return success();
    }
    return op->emitOpError("enum binding has no enclosing matching case");
  } else if (auto make = dyn_cast<MakeRecordOp>(op)) {
    auto type = cast<RecordType>(make.getResult().getType());
    if (auto layout = enums.find(type.getName()); layout != enums.end()) {
      auto literal = make.getFields().size() == 1
                         ? make.getFields().front().getDefiningOp<LiteralOp>()
                         : LiteralOp();
      unsigned index;
      if (!literal || literal.getValue().getAsInteger(10, index) ||
          index >= layout->second.size() || !layout->second[index].fields.empty())
        return op->emitOpError("legacy enum constructor requires a valid constant unit tag");
    }
  } else if (auto update = dyn_cast<UpdateRecordOp>(op)) {
    if (enums.contains(cast<RecordType>(update.getResult().getType()).getName()))
      return op->emitOpError("record updates cannot set an enum discriminant");
  }
  return success();
}

static LogicalResult verifySceneRecordFields(
    Operation *op, llvm::StringRef record, const Records &records, const EnumLayouts &enums,
    llvm::StringRef subject,
    std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>> fields,
    std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>> optionalFields) {
  for (const auto &[field, expected] : fields) {
    if (recordFieldType(records, enums, record, field) != expected)
      return op->emitOpError() << subject << " requires a " << expected << " field named " << field;
  }
  for (const auto &[field, expected] : optionalFields)
    if (auto actual = recordFieldType(records, enums, record, field);
        actual && *actual != expected)
      return op->emitOpError() << subject << " requires a " << expected << " field named " << field;
  return success();
}

static LogicalResult verifySceneRecords(
    Operation *op, Type type, const Records &records, const EnumLayouts &enums,
    llvm::StringRef subject,
    std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>> fields,
    std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>> optionalFields) {
  if (auto model = dyn_cast<RecordListType>(type))
    return verifySceneRecordFields(op, model.getName(), records, enums, subject, fields, optionalFields);
  return success();
}

static LogicalResult verifySceneScissor(BindOp binding, const Records &records,
                                        const EnumLayouts &enums) {
  auto record = dyn_cast<RecordType>(binding.getInput().getType());
  if (!record || !records.contains(record.getName()) || enums.contains(record.getName()))
    return binding.emitOpError("3D viewport scissor requires a rectangle record");
  for (llvm::StringRef field : {"x", "y", "width", "height"})
    if (recordFieldType(records, enums, record.getName(), field) != "length")
      return binding.emitOpError("3D viewport scissor requires a length field named ") << field;
  if (auto enabled = recordFieldType(records, enums, record.getName(), "enabled");
      enabled && *enabled != "bool")
    return binding.emitOpError("3D viewport scissor requires a bool field named enabled");
  return success();
}

static LogicalResult verifySceneSky(BindOp binding, const Records &records,
                                    const EnumLayouts &enums) {
  auto record = dyn_cast<RecordType>(binding.getInput().getType());
  if (!record || !records.contains(record.getName()) || enums.contains(record.getName()))
    return binding.emitOpError("3D sky input requires a sky record");
  for (const auto &[name, expected] :
       std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>>{
           {"enabled", "bool"}, {"resolution", "int"}, {"shader", "string"},
           {"shader-parameters", "vector3d"}, {"ibl-samples", "int"}, {"ibl-render-frames", "int"},
           {"skybox-mode", "string"},
           {"sky-horizon-color", "color"}, {"sky-top-color", "color"},
           {"ground-horizon-color", "color"}, {"ground-bottom-color", "color"},
           {"sky-curve", "float"}, {"ground-curve", "float"},
           {"sky-energy", "float"}, {"ground-energy", "float"},
           {"sun-color", "color"}, {"sun-curve", "float"}, {"sun-energy", "float"},
           {"sun-latitude", "float"}, {"sun-longitude", "float"},
           {"sun-angle-min", "float"}, {"sun-angle-max", "float"}}) {
    if (auto type = recordFieldType(records, enums, record.getName(), name); type && *type != expected)
      return binding.emitOpError("invalid 3D sky field ") << name << ", expected " << expected;
  }
  if (auto uniforms = recordFieldType(records, enums, record.getName(), "shader-uniforms")) {
    auto layout = records.find(*uniforms);
    if (layout == records.end() || enums.contains(*uniforms))
      return binding.emitOpError("3D sky shader-uniforms requires a record");
    for (const auto &[name, type] : layout->second)
      if (!llvm::is_contained(
              std::initializer_list<llvm::StringRef>{
                  "bool", "int", "float", "length", "percent", "point2d", "vector2d",
                  "point3d", "vector3d", "color", "quaternion3d", "transform2d"},
              llvm::StringRef(type)))
        return binding.emitOpError("invalid 3D sky uniform ") << name << " of type " << type;
  }
  if (auto inputs = recordFieldType(records, enums, record.getName(), "shader-textures")) {
    auto element = recordListElement(*inputs);
    if (!element)
      return binding.emitOpError("3D sky shader-textures requires a record list");
    auto data = recordFieldType(records, enums, *element, "data");
    auto texture = recordFieldType(records, enums, *element, "texture");
    if (data && *data != "texturedata2d" && *data != "texturedata3d")
      return binding.emitOpError("3D sky shader texture requires a texturedata2d or texturedata3d field named data");
    if (!data && texture != "string")
      return binding.emitOpError("3D sky shader texture requires a string texture or texture data");
    if (recordFieldType(records, enums, *element, "item") || recordFieldType(records, enums, *element, "capture"))
      return binding.emitOpError("3D sky shader textures use texture assets or direct texture data");
    for (llvm::StringRef name : {"texture", "color-space", "filter", "min-filter", "mag-filter",
                                 "mip-filter", "wrap-u", "wrap-v", "wrap-w"})
      if (auto field = recordFieldType(records, enums, *element, name); field && *field != "string")
        return binding.emitOpError("3D sky shader texture requires a string field named ") << name;
    if (auto enabled = recordFieldType(records, enums, *element, "enabled"); enabled && *enabled != "bool")
      return binding.emitOpError("3D sky shader texture requires a bool field named enabled");
    if (auto anisotropy = recordFieldType(records, enums, *element, "max-anisotropy"); anisotropy && *anisotropy != "int")
      return binding.emitOpError("3D sky shader texture requires an int field named max-anisotropy");
  }
  return success();
}

static LogicalResult verifyPreloadTextures(BindOp binding, const Records &records,
                                           const EnumLayouts &enums) {
  auto list = dyn_cast<RecordListType>(binding.getInput().getType());
  if (!list)
    return binding.emitOpError("preload-textures requires a record list");
  auto row = list.getName();
  auto field = [&](llvm::StringRef name) { return recordFieldType(records, enums, row, name); };
  auto data = field("data");
  auto texture = field("texture");
  auto volume = field("volume-data");
  if (volume && *volume != "texturedata3d")
    return binding.emitOpError("preload-textures volume-data requires texturedata3d");
  if ((data && *data != "texturedata2d" && *data != "texturedata3d") ||
      (!data && !volume && texture != "string"))
    return binding.emitOpError("preload-textures requires texturedata2d or texturedata3d data or a string texture");
  if (field("item") || field("capture"))
    return binding.emitOpError("preload-textures requires static textures");
  return verifySceneRecords(binding, list, records, enums, "3D texture preload", {},
                            {{"texture", "string"}, {"color-space", "string"}, {"filter", "string"},
                             {"wrap-u", "string"}, {"wrap-v", "string"}, {"wrap-w", "string"}, {"min-filter", "string"},
                             {"mag-filter", "string"}, {"mip-filter", "string"}, {"attachment", "string"},
                             {"enabled", "bool"}, {"max-anisotropy", "int"}});
}

static LogicalResult verifySceneMaterial(Operation *op, llvm::StringRef material,
                                         const Records &records, const EnumLayouts &enums) {
  auto style = records.find(material);
    if (style == records.end() || enums.contains(material))
      return op->emitOpError("3D model requires material to be a record");
    for (const auto &[name, expected] :
        std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>>{
          {"enabled", "bool"}, {"source-material", "meshmaterial3d"},
          {"vertex-colors", "bool"}, {"base-color", "color"}, {"metalness", "float"},
          {"material-shader", "string"}, {"light-probe", "string"},
          {"shader-parameters", "vector3d"}, {"shader-displacement", "float"},
          {"roughness", "float"}, {"glossiness", "float"}, {"material-workflow", "string"},
          {"emissive-color", "color"}, {"emissive-factor", "vector3d"}, {"emissive-strength", "float"},
          {"alpha-mode", "string"}, {"blend-mode", "string"}, {"depth-draw-mode", "string"}, {"cull-mode", "string"}, {"alpha-cutoff", "float"}, {"opacity", "float"},
          {"sheen-color", "color"}, {"sheen-roughness", "float"},
          {"diffuse-transmission", "float"}, {"diffuse-transmission-color", "color"},
          {"iridescence-factor", "float"}, {"iridescence-index-of-refraction", "float"},
          {"iridescence-thickness-minimum", "float"}, {"iridescence-thickness-maximum", "float"},
          {"height-amount", "float"}, {"min-height-map-samples", "int"}, {"max-height-map-samples", "int"},
          {"invert-opacity-map-value", "bool"}, {"unlit", "bool"}, {"clearcoat", "float"}, {"clearcoat-roughness", "float"},
          {"transmission", "float"}, {"index-of-refraction", "float"},
          {"occlusion-amount", "float"}, {"specular-amount", "float"}, {"specular-tint", "float"},
          {"specular-color", "color"}, {"thickness", "float"},
          {"attenuation-color", "color"}, {"attenuation-distance", "float"},
          {"dispersion", "float"}, {"anisotropy-strength", "float"},
          {"anisotropy-rotation", "float"},
          {"fresnel-power", "float"}, {"fresnel-scale", "float"},
          {"fresnel-bias", "float"}, {"fresnel-scale-bias-enabled", "bool"},
          {"clearcoat-fresnel-power", "float"}, {"clearcoat-fresnel-scale", "float"},
          {"clearcoat-fresnel-bias", "float"}, {"clearcoat-fresnel-scale-bias-enabled", "bool"},
          {"point-size", "float"}, {"line-width", "float"}, {"normal-strength", "float"}, {"clearcoat-normal-strength", "float"}}) {
      auto field = recordFieldType(records, enums, material, name);
      if (field && *field != expected)
        return op->emitOpError("invalid 3D material field ") << name << ", expected " << expected;
    }
    if (auto inputs = recordFieldType(records, enums, material, "shader-textures")) {
      auto element = recordListElement(*inputs);
      if (!element ||
          (recordFieldType(records, enums, *element, "data") != "texturedata2d" &&
           recordFieldType(records, enums, *element, "data") != "texturedata3d" &&
           recordFieldType(records, enums, *element, "texture") != "string" &&
           recordFieldType(records, enums, *element, "item") != "string" &&
           recordFieldType(records, enums, *element, "capture") != "string"))
        return op->emitOpError("3D material shader-textures requires a record list with texturedata2d or texturedata3d data or a string texture, item or capture");
      if (auto data = recordFieldType(records, enums, *element, "data"); data && *data != "texturedata2d" && *data != "texturedata3d")
        return op->emitOpError("3D material shader texture requires a texturedata2d or texturedata3d field named data");
      for (llvm::StringRef name : {"texture", "item", "capture", "attachment", "filter", "min-filter", "mag-filter", "mip-filter", "wrap-u", "wrap-v", "wrap-w", "color-space"})
        if (auto field = recordFieldType(records, enums, *element, name); field && *field != "string")
          return op->emitOpError("3D material shader texture requires a string field named ") << name;
      if (auto enabled = recordFieldType(records, enums, *element, "enabled"); enabled && *enabled != "bool")
        return op->emitOpError("3D material shader texture requires a bool field named enabled");
    }
    for (llvm::StringRef name : {"base-color-channel", "emissive-channel", "metalness-channel", "roughness-channel", "glossiness-channel", "opacity-channel", "height-channel", "iridescence-channel", "iridescence-thickness-channel", "sheen-roughness-channel", "diffuse-transmission-channel", "occlusion-channel", "specular-channel", "specular-color-channel", "transmission-channel", "thickness-channel", "clearcoat-channel", "clearcoat-roughness-channel"}) {
      if (auto field = recordFieldType(records, enums, material, name);
          field && *field != "string")
        return op->emitOpError("invalid 3D material channel ") << name << ", expected string";
    }
    for (llvm::StringRef name : {
          "vertex-metalness-channel", "vertex-roughness-channel",
          "vertex-occlusion-channel", "vertex-specular-channel",
          "vertex-normal-channel", "vertex-clearcoat-channel",
          "vertex-clearcoat-roughness-channel", "vertex-clearcoat-normal-channel",
          "vertex-transmission-channel", "vertex-thickness-channel"}) {
      if (auto field = recordFieldType(records, enums, material, name);
          field && *field != "string")
        return op->emitOpError("invalid 3D vertex mask channel ") << name << ", expected string";
    }
    for (llvm::StringRef name : {"base-item", "specular-reflection-item", "base-color-map", "opacity-map", "height-map", "iridescence-map", "iridescence-thickness-map",
                               "sheen-color-map", "sheen-roughness-map", "diffuse-transmission-map",
                               "diffuse-transmission-color-map", "metallic-roughness-map", "metalness-map",
                               "roughness-map", "glossiness-map",
                               "emissive-map", "occlusion-map", "normal-map",
                               "clearcoat-map", "clearcoat-roughness-map",
                               "clearcoat-normal-map", "transmission-map",
                               "specular-map", "specular-color-map", "specular-reflection-map", "thickness-map", "anisotropy-map"}) {
    auto texture = recordFieldType(records, enums, material, name);
    bool itemSource = name == "base-item" || name == "specular-reflection-item";
    if (!texture || *texture == "string" || (!itemSource && *texture == "texturedata2d"))
      continue;
    auto schema = records.find(*texture);
    if (schema == records.end() || enums.contains(*texture))
      return op->emitOpError("3D material map requires a texture key, texturedata2d or sampler record");
    auto data = recordFieldType(records, enums, *texture, "data");
    if (data && (*data != "texturedata2d" || itemSource))
      return op->emitOpError("invalid 3D sampler data field, expected texturedata2d on a material map");
    for (const auto &[setting, expected] :
         std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>>{
             {"source", "string"}, {"wrap-u", "string"}, {"wrap-v", "string"},
             {"min-filter", "string"}, {"mag-filter", "string"}, {"mip-filter", "string"},
             {"max-anisotropy", "int"}, {"uv-set", "int"}, {"uv-scale-u", "float"}, {"uv-scale-v", "float"},
             {"uv-pivot-u", "float"}, {"uv-pivot-v", "float"},
             {"uv-offset-u", "float"}, {"uv-offset-v", "float"}, {"uv-rotation", "float"},
             {"uv-flip-u", "bool"}, {"uv-flip-v", "bool"}}) {
      auto field = recordFieldType(records, enums, *texture, setting);
      if (((setting == "source" && !data) || field) && (!field || *field != expected))
        return op->emitOpError("invalid 3D texture field ") << setting << ", expected " << expected;
    }
  }
  return success();
}

static LogicalResult verifyCollisionShapes(Operation *op, llvm::StringRef shape,
                                           const Records &records, const EnumLayouts &enums) {
  if (!records.contains(shape) || enums.contains(shape))
    return op->emitOpError("3D collision-shapes requires a list of shape records");
  for (const auto &[name, expected] :
       std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>>{
           {"shape", "string"}, {"mesh", "string"}, {"position", "point3d"}, {"size", "vector3d"},
           {"yaw", "float"}, {"pitch", "float"}, {"roll", "float"}}) {
    auto field = recordFieldType(records, enums, shape, name);
    if ((name == "shape" || field) && (!field || *field != expected))
      return op->emitOpError("invalid 3D collision-shapes field ") << name << ", expected " << expected;
  }
  return success();
}

static LogicalResult verifyPhysicsBodies(Operation *op, Type type, const Records &records,
                                         const EnumLayouts &enums) {
  if (failed(verifySceneRecords(
          op, type, records, enums, "3D body declarations",
          {{"id", "string"}, {"body-kind", "string"}, {"position", "point3d"}},
          {{"rotation", "vector3d"}, {"orientation", "quaternion3d"}, {"collision-layer", "int"},
           {"collision-mask", "int"}, {"linear-axis-lock", "int"}, {"angular-axis-lock", "int"},
           {"mass", "float"}, {"friction", "float"},
           {"restitution", "float"}})))
    return failure();
  auto bodies = dyn_cast<RecordListType>(type);
  if (!bodies)
    return op->emitOpError("expected a body declaration record list");
  auto shapes = recordFieldType(records, enums, bodies.getName(), "shapes");
  if (!shapes || !shapes->starts_with("[") || !shapes->ends_with("]"))
    return op->emitOpError("3D body declarations require a list of shapes");
  return verifyCollisionShapes(op, shapes->drop_front().drop_back(), records, enums);
}

static LogicalResult verifyInstanceData(Operation *op, llvm::StringRef schema, llvm::StringRef field,
                                        const Records &records, const EnumLayouts &enums) {
  if (!records.contains(schema) || enums.contains(schema))
    return op->emitOpError("3D ") << field << " requires a record";
  for (llvm::StringRef channel : {"x", "y", "z", "w"}) {
    auto type = recordFieldType(records, enums, schema, channel);
    if (!type || *type != "float")
      return op->emitOpError("invalid 3D ") << field << " field " << channel << ", expected float";
  }
  return success();
}

static LogicalResult verifyRandomInstanceSettings(Operation *op, llvm::StringRef schema,
                                                   const Records &records, const EnumLayouts &enums) {
  if (!records.contains(schema) || enums.contains(schema))
    return op->emitOpError("3D random-instances requires a record");
  for (const auto &[field, expected] :
       std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>>{
           {"count", "int"}, {"enabled", "bool"}, {"seed", "int"}, {"position-min", "vector3d"},
           {"position-max", "vector3d"}, {"rotation-min", "vector3d"},
           {"rotation-max", "vector3d"}, {"scale-min", "vector3d"}, {"scale-max", "vector3d"},
           {"proportional-scale", "bool"}, {"color-min", "color"}, {"color-max", "color"},
           {"color-model", "string"}, {"proportional-color", "bool"},
           {"hue-min", "float"}, {"hue-max", "float"},
           {"grid-spacing", "vector3d"}}) {
    auto type = recordFieldType(records, enums, schema, field);
    if ((field == "count" || type) && (!type || *type != expected))
      return op->emitOpError("invalid 3D random-instances field ") << field << ", expected " << expected;
  }
  for (llvm::StringRef field : {"data-min", "data-max"})
    if (auto data = recordFieldType(records, enums, schema, field))
      if (failed(verifyInstanceData(op, *data, field, records, enums)))
        return failure();
  return success();
}

static LogicalResult verifyCameraProjection(Operation *op, llvm::StringRef projection,
                                            const Records &records, const EnumLayouts &enums) {
  if (!records.contains(projection) || enums.contains(projection))
    return op->emitOpError("3D camera-projection requires a matrix record");
  char name[] = "m11";
  for (char row = '1'; row <= '4'; ++row)
    for (char column = '1'; column <= '4'; ++column) {
      name[1] = row;
      name[2] = column;
      if (recordFieldType(records, enums, projection, name) != "float")
        return op->emitOpError("3D camera-projection requires a float field named ") << name;
    }
  return success();
}

static LogicalResult verifyImportedNodeOverrides(Operation *op, llvm::StringRef property,
                                                 llvm::StringRef entry, const Records &records,
                                                 const EnumLayouts &enums) {
  if (!records.contains(entry) || enums.contains(entry))
    return op->emitOpError("3D ") << property << " requires a list of override records";
  using Field = std::pair<llvm::StringRef, llvm::StringRef>;
  const Field camera[] = {
      {"node", "string"}, {"enabled", "bool"}, {"camera-fov", "float"},
      {"camera-fov-axis", "string"}, {"camera-width", "float"}, {"camera-height", "float"},
      {"camera-aspect-ratio", "float"}, {"camera-near", "float"}, {"camera-far", "float"},
      {"camera-reverse-depth", "bool"},
      {"camera-frustum-culling", "bool"},
  };
  const Field light[] = {
      {"node", "string"}, {"enabled", "bool"}, {"intensity-multiplier", "float"},
      {"tint", "color"}, {"casts-shadow", "bool"},
      {"constant-fade", "float"}, {"linear-fade", "float"}, {"quadratic-fade", "float"},
  };
  const auto fields = property == "imported-camera-overrides"
      ? llvm::ArrayRef<Field>(camera) : llvm::ArrayRef<Field>(light);
  for (const auto &[name, expected] : fields) {
    auto field = recordFieldType(records, enums, entry, name);
    if ((name == "node" || field) && field != expected)
      return op->emitOpError("3D ") << property << " requires a " << expected << " field named " << name;
  }
  return success();
}

static LogicalResult verifySceneModel(Operation *op, Type type, const Records &records,
                                      const EnumLayouts &enums) {
  if (failed(verifySceneRecords(
      op, type, records, enums, "3D model",
      {{"id", "string"}, {"x", "float"}, {"y", "float"}, {"z", "float"},
       {"scale-x", "float"}, {"scale-y", "float"}, {"scale-z", "float"}, {"yaw", "float"},
       {"pitch", "float"}, {"roll", "float"}, {"color", "color"}},
      {{"mesh", "string"}, {"mesh-asset", "meshasset3d"}, {"casts-shadow", "bool"}, {"receives-shadow", "bool"}, {"receives-reflections", "bool"},
       {"casts-reflections", "bool"}, {"parent", "string"}, {"parent-node", "string"}, {"layers", "int"},
       {"physics-body", "string"}, {"visible", "bool"}, {"opacity", "float"}, {"depth-bias", "float"},
       {"motion-vector-enabled", "bool"}, {"motion-vector-scale", "float"},
       {"model-blend-mode", "string"}, {"model-blend-order", "string"},
       {"model-blend-end-node", "string"}, {"model-blend-activation-node", "string"},
       {"model-blend-activation-speed", "float"},
       {"model-blend-time", "float"}, {"model-blend-duration", "float"},
       {"model-blend-stagger", "float"}, {"model-blend-arrival", "float"},
       {"model-blend-origin", "point3d"}, {"model-blend-offset", "vector3d"},
       {"model-blend-orientation", "quaternion3d"}, {"model-blend-scale", "vector3d"},
       {"model-blend-velocity", "vector3d"}, {"model-blend-spread", "vector3d"},
       {"model-blend-gravity", "vector3d"}, {"model-blend-spin", "vector3d"},
       {"model-blend-axis", "vector3d"}, {"model-blend-seed", "int"},
       {"instancing-lod-min", "float"}, {"instancing-lod-max", "float"},
       {"instancing-lod-factor", "float"},
       {"lod-switch", "bool"}, {"lod-camera", "string"}, {"lod-fade-distance", "float"},
       {"lod-of", "string"}, {"lod-max-size", "length"},
       {"lod-min-distance", "float"}, {"lod-bias", "float"},
       {"camera-lod-bias", "float"}, {"pickable", "bool"}, {"collidable", "bool"}, {"trigger", "bool"}, {"pivot-x", "float"}, {"pivot-y", "float"}, {"pivot-z", "float"},
       {"camera-kind", "string"}, {"camera-fov", "float"}, {"camera-height", "float"}, {"camera-width", "float"},
       {"camera-fov-axis", "string"},
       {"camera-near", "float"}, {"camera-far", "float"}, {"camera-look-at", "string"},
       {"camera-look-at-point", "point3d"}, {"camera-up", "vector3d"},
       {"look-at", "string"}, {"look-at-point", "point3d"}, {"look-at-up", "vector3d"},
       {"camera-clip-normal", "vector3d"}, {"camera-clip-space", "string"},
       {"camera-reverse-depth", "bool"}, {"camera-frustum-culling", "bool"},
       {"camera-left", "float"}, {"camera-right", "float"},
       {"camera-bottom", "float"}, {"camera-top", "float"},
       {"material-variant", "string"}, {"instance-of", "string"}, {"instance-template", "bool"},
       {"instance-root", "string"}, {"instance-table", "instancetable3d"}, {"instance-start-index", "int"}, {"instance-count-override", "int"},
       {"instance-has-transparency", "bool"},
       {"instance-depth-sorting", "bool"},
       {"instance-shadow-bounds-min", "vector3d"}, {"instance-shadow-bounds-max", "vector3d"},
       {"orientation", "quaternion3d"},
       {"animation", "string"}, {"animation-time", "float"}, {"animation-loop", "bool"},
       {"animation-to", "string"}, {"animation-to-time", "float"},
       {"animation-to-loop", "bool"}, {"animation-blend", "float"},
       {"bake-role", "string"}, {"lightmap-size", "int"}, {"lightmap-texels-per-unit", "float"},
       {"lightmap", "image"}, {"lightmap-mode", "string"}, {"lightmap-intensity", "float"},
       {"lightmap-u", "float"}, {"lightmap-v", "float"}, {"lightmap-width", "float"},
       {"lightmap-height", "float"}})))
    return failure();
  if (auto model = dyn_cast<RecordListType>(type))
    if (auto weights = recordFieldType(records, enums, model.getName(), "morph-weights")) {
      auto schema = records.find(*weights);
      if (schema == records.end() || enums.contains(*weights) ||
          !llvm::all_of(schema->second, [](const auto &field) { return field.second == "float"; }))
        return op->emitOpError("3D model requires a morph-weights record with float fields");
    }
  if (auto model = dyn_cast<RecordListType>(type)) {
    if (auto projection = recordFieldType(records, enums, model.getName(), "camera-projection");
        projection && failed(verifyCameraProjection(op, *projection, records, enums)))
      return failure();
    if (auto data = recordFieldType(records, enums, model.getName(), "instance-data"))
      if (failed(verifyInstanceData(op, *data, "instance-data", records, enums)))
        return failure();
    if (auto random = recordFieldType(records, enums, model.getName(), "random-instances"))
      if (failed(verifyRandomInstanceSettings(op, *random, records, enums)))
        return failure();
    if (auto layers = recordFieldType(records, enums, model.getName(), "animation-layers")) {
      auto layer = recordListElement(*layers);
      if (!layer || !records.contains(*layer) || enums.contains(*layer))
        return op->emitOpError("3D animation-layers requires a list of layer records");
      for (const auto &[name, expected] :
           std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>>{
               {"clip", "string"}, {"time", "float"}, {"looping", "bool"}, {"weight", "float"},
               {"root-node", "string"}, {"mode", "string"}}) {
        auto field = recordFieldType(records, enums, *layer, name);
        if ((name == "clip" || field) && field != expected)
          return op->emitOpError("3D animation-layers requires a ") << expected << " field named " << name;
      }
    }
    if (auto overrides = recordFieldType(records, enums, model.getName(), "animation-node-overrides")) {
      auto entry = recordListElement(*overrides);
      if (!entry || !records.contains(*entry) || enums.contains(*entry))
        return op->emitOpError("3D animation-node-overrides requires a list of node records");
      for (const auto &[name, expected] :
           std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>>{
               {"node", "string"}, {"translation", "vector3d"}, {"rotation", "quaternion3d"},
               {"scale", "vector3d"}, {"weight", "float"}}) {
        auto field = recordFieldType(records, enums, *entry, name);
        if ((name == "node" || field) && field != expected)
          return op->emitOpError("3D animation-node-overrides requires a ") << expected << " field named " << name;
      }
    }
    for (llvm::StringRef name : {"imported-camera-overrides", "imported-light-overrides"})
      if (auto overrides = recordFieldType(records, enums, model.getName(), name);
          overrides && failed(verifyImportedNodeOverrides(
                           op, name, recordListElement(*overrides).value_or(""), records, enums)))
        return failure();
    auto collisionShapes = recordFieldType(records, enums, model.getName(), "collision-shapes");
    if (collisionShapes) {
      auto shape = recordListElement(*collisionShapes);
      if (!shape)
        return op->emitOpError("3D collision-shapes requires a list of shape records");
      if (failed(verifyCollisionShapes(op, *shape, records, enums)))
        return failure();
    }
    auto skinJoints = recordFieldType(records, enums, model.getName(), "skin-joints");
    if (skinJoints) {
      auto joint = recordListElement(*skinJoints);
      if (!joint)
        return op->emitOpError("3D skin-joints requires a list of joint records");
      if (failed(verifySceneRecordFields(op, *joint, records, enums, "3D skin-joints",
                                         {{"node", "string"}}, {})))
        return failure();
      if (auto matrix = recordFieldType(records, enums, *joint, "inverse-bind")) {
        if (!records.contains(*matrix) || enums.contains(*matrix))
          return op->emitOpError("3D inverse-bind requires a matrix record");
        char name[] = "m11";
        for (char row = '1'; row <= '4'; ++row)
          for (char column = '1'; column <= '4'; ++column) {
            name[1] = row;
            name[2] = column;
            if (recordFieldType(records, enums, *matrix, name) != "float")
              return op->emitOpError("3D inverse-bind requires a float field named ") << name;
          }
      }
    }
    bool weightedGeometry = false;
    bool tangentMorph = false;
    bool binormalMorph = false;
    if (auto geometry = recordFieldType(records, enums, model.getName(), "geometry")) {
      if (!records.contains(*geometry) || enums.contains(*geometry))
        return op->emitOpError("3D model requires geometry to be a record");
      if (auto weights = recordFieldType(records, enums, *geometry, "skin-weights")) {
        if (!skinJoints || !recordFieldType(records, enums, *geometry, "vertices"))
          return op->emitOpError("3D skin-weights requires vertices and skin-joints");
        auto weight = recordListElement(*weights);
        if (!weight)
          return op->emitOpError("3D skin-weights requires a list of weight records");
        if (failed(verifySceneRecordFields(op, *weight, records, enums, "3D skin-weights",
                                           {{"vertex", "int"}, {"joint", "int"}, {"weight", "float"}}, {})))
          return failure();
        weightedGeometry = true;
      }
      if (auto deltas = recordFieldType(records, enums, *geometry, "morph-deltas")) {
        if (!recordFieldType(records, enums, *geometry, "vertices"))
          return op->emitOpError("3D morph-deltas requires geometry.vertices");
        auto delta = recordListElement(*deltas);
        if (!delta)
          return op->emitOpError("3D morph-deltas requires a list of delta records");
        if (failed(verifySceneRecordFields(
                op, *delta, records, enums, "3D morph-deltas",
                {{"target", "string"}, {"vertex", "int"}},
                {{"position", "vector3d"}, {"normal", "vector3d"}, {"tangent", "vector3d"},
                 {"binormal", "vector3d"}, {"u", "float"}, {"v", "float"}, {"u1", "float"}, {"v1", "float"},
                 {"color-r", "float"}, {"color-g", "float"}, {"color-b", "float"}, {"color-a", "float"}})))
          return failure();
        tangentMorph = recordFieldType(records, enums, *delta, "tangent").has_value();
        binormalMorph = recordFieldType(records, enums, *delta, "binormal").has_value();
      }
      if (auto topology = recordFieldType(records, enums, *geometry, "topology")) {
        if (*topology != "string")
          return op->emitOpError("3D geometry topology requires string");
        if (!recordFieldType(records, enums, *geometry, "vertices"))
          return op->emitOpError("3D geometry topology requires vertices");
      }
      if (auto vertices = recordFieldType(records, enums, *geometry, "vertices")) {
        if (recordFieldType(records, enums, *geometry, "shape"))
          return op->emitOpError("3D geometry cannot declare both shape and vertices");
        auto vertex = recordListElement(*vertices);
        if (!vertex || !records.contains(*vertex) || enums.contains(*vertex))
          return op->emitOpError("3D geometry requires vertices to be a list of vertex records");
        for (const auto &[name, expected] :
             std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>>{
                 {"position", "point3d"}, {"normal", "vector3d"},
                 {"tangent", "vector3d"}, {"tangent-sign", "float"},
                 {"u", "float"}, {"v", "float"}, {"u1", "float"}, {"v1", "float"}, {"color", "color"}}) {
          auto field = recordFieldType(records, enums, *vertex, name);
          if ((name == "position" || field) && (!field || *field != expected))
            return op->emitOpError("invalid 3D vertex field ") << name << ", expected " << expected;
        }
        if (!recordFieldType(records, enums, *vertex, "tangent")) {
          if (tangentMorph)
            return op->emitOpError("3D morph-deltas tangent requires a vertex tangent");
          if (binormalMorph)
            return op->emitOpError("3D morph-deltas binormal requires a vertex tangent");
          if (recordFieldType(records, enums, *vertex, "tangent-sign"))
            return op->emitOpError("3D tangent-sign requires a vertex tangent");
        }
        if (auto indices = recordFieldType(records, enums, *geometry, "indices"); indices && *indices != "[int]")
          return op->emitOpError("3D geometry indices require [int]");
        if (auto subsets = recordFieldType(records, enums, *geometry, "subsets")) {
          auto subset = recordListElement(*subsets);
          if (!subset || !records.contains(*subset) || enums.contains(*subset))
            return op->emitOpError("3D geometry requires subsets to be a list of subset records");
          for (const auto &[name, expected] :
               std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>>{
                   {"offset", "int"}, {"count", "int"}, {"name", "string"}}) {
            auto field = recordFieldType(records, enums, *subset, name);
            if (!field || *field != expected)
              return op->emitOpError("invalid 3D subset field ") << name << ", expected " << expected;
          }
        }
      } else {
        if (recordFieldType(records, enums, *geometry, "subsets"))
          return op->emitOpError("3D geometry requires vertices when declaring subsets");
        for (const auto &[name, expected] :
             std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>>{
                 {"shape", "string"}, {"width", "float"}, {"height", "float"},
                 {"depth", "float"}, {"radius", "float"}, {"top-radius", "float"},
                 {"tube-radius", "float"}, {"segments", "int"}, {"rings", "int"},
                 {"capped", "bool"}, {"axis-lines", "bool"}, {"grid-xy", "bool"},
                 {"grid-xz", "bool"}, {"grid-yz", "bool"}, {"text", "string"},
                 {"font", "Font"}, {"text-scale", "float"}, {"path", "string"},
                 {"path-scale", "float"}, {"even-odd", "bool"}, {"asynchronous", "bool"}}) {
          auto field = recordFieldType(records, enums, *geometry, name);
          if ((name == "shape" || field) && (!field || *field != expected))
            return op->emitOpError("invalid 3D geometry field ") << name << ", expected " << expected;
        }
      }
    } else if (!recordFieldType(records, enums, model.getName(), "mesh") &&
               !recordFieldType(records, enums, model.getName(), "mesh-asset") &&
               !collisionShapes) {
      return op->emitOpError("3D model requires mesh, mesh-asset, a geometry record, or a collision-shapes list");
    }
    if (skinJoints && !weightedGeometry && !recordFieldType(records, enums, model.getName(), "instance-of"))
      return op->emitOpError("3D skin-joints requires geometry.skin-weights or instance-of");
    if (auto material = recordFieldType(records, enums, model.getName(), "material"))
      if (*material != "meshmaterial3d" && failed(verifySceneMaterial(op, *material, records, enums)))
        return failure();
    if (auto palette = recordFieldType(records, enums, model.getName(), "material-slots")) {
      auto schema = records.find(*palette);
      if (schema == records.end() || enums.contains(*palette))
        return op->emitOpError("3D material-slots requires a record of material bindings");
      for (const auto &[name, material] : schema->second) {
        if (material == "meshmaterial3d")
          continue;
        if (failed(verifySceneMaterial(op, material, records, enums)))
          return failure();
        if (auto slot = recordFieldType(records, enums, material, "slot"); slot && *slot != "string")
          return op->emitOpError("3D material slot requires a string selector for ") << name;
      }
    }
  }
  return success();
}

static LogicalResult verifySceneLightRecord(Operation *op, llvm::StringRef record,
                                            const Records &records, const EnumLayouts &enums,
                                            llvm::StringRef subject) {
  return verifySceneRecordFields(
      op, record, records, enums, subject,
      {{"kind", "string"}, {"x", "float"}, {"y", "float"}, {"z", "float"}, {"yaw", "float"},
       {"elevation", "float"}, {"intensity", "float"}, {"color", "color"}, {"range", "float"},
       {"inner-angle", "float"}, {"outer-angle", "float"}},
      {{"ambient-color", "color"}, {"casts-shadow", "bool"}, {"parent", "string"}, {"visible", "bool"}, {"layers", "int"},
       {"constant-fade", "float"}, {"linear-fade", "float"}, {"quadratic-fade", "float"},
       {"shadow-filter", "string"}, {"shadow-sampling", "string"}, {"shadow-strength", "float"}, {"shadow-radius", "float"},
       {"shadow-world-radius", "float"}, {"shadow-bias", "float"}, {"shadow-map-far", "float"}, {"shadow-map-size", "int"}, {"shadow-map-precision", "string"},
       {"shadow-cascades", "int"},
       {"shadow-split-1", "float"}, {"shadow-split-2", "float"}, {"shadow-split-3", "float"},
       {"shadow-split-balance", "float"}, {"shadow-cascade-blend", "float"},
       {"shadow-lock-texels", "bool"}, {"bake-mode", "string"}, {"scope", "string"}});
}

static LogicalResult verifySceneLights(BindOp lights, const Records &records,
                                       const EnumLayouts &enums) {
  if (auto recordsType = dyn_cast<RecordListType>(lights.getInput().getType()))
    return verifySceneLightRecord(lights, recordsType.getName(), records, enums, "3D lights");
  return success();
}

static LogicalResult verifyParticleInstanceModels(BindOp models, const Records &records,
                                                  const EnumLayouts &enums) {
  return verifySceneRecords(models, models.getInput().getType(), records, enums,
                            "3D particle instance models",
                            {{"emitter", "string"}, {"model", "scenemodel3d"}}, {});
}

static LogicalResult verifyParticleEmitters(BindOp emitters, const Records &records,
                                            const EnumLayouts &enums) {
  if (failed(verifySceneRecords(
      emitters, emitters.getInput().getType(), records, enums, "3D particle emitters",
      {{"position", "point3d"}, {"color", "color"}, {"size", "float"}, {"lifetime", "float"}},
      {{"parent", "string"}, {"parent-node", "string"}, {"particle-group", "string"},
       {"emitter-id", "string"}, {"follow-emitter", "string"}, {"follow-burst-at", "string"},
       {"lifetime-variation", "float"}, {"reversed", "bool"}, {"size-variation", "float"}, {"end-size-variation", "float"},
       {"emission-loop", "bool"}, {"end-size", "float"}, {"start-time", "float"}, {"rate", "float"},
       {"max-particles", "int"},
       {"velocity", "vector3d"}, {"velocity-spread", "vector3d"},
       {"gravity", "vector3d"}, {"fade-in", "float"}, {"fade-out", "float"},
       {"fade-in-effect", "string"}, {"fade-out-effect", "string"}, {"unified-color-variation", "bool"},
       {"intensity", "float"}, {"seed", "int"}, {"layers", "int"}, {"enabled", "bool"},
       {"sprite", "image"}, {"sprite-frames", "int"}, {"sprite-frame", "int"},
       {"sprite-duration", "float"}, {"sprite-duration-variation", "float"},
       {"sprite-playback", "string"}, {"sprite-interpolate", "bool"},
       {"sprite-random-start", "bool"}, {"sprite-billboard", "bool"}, {"color-table", "image"},
       {"sprite-offset-x", "float"}, {"sprite-offset-y", "float"},
       {"particle-blend-mode", "string"}, {"particle-sort-mode", "string"},
       {"depth-bias", "float"}, {"depth-fade-distance", "float"}, {"emitter-shape", "string"},
       {"emitter-point-source", "string"}, {"emitter-point-randomize", "bool"}, {"emitter-point-scale", "vector3d"},
       {"emitter-scene-root", "string"}, {"emitter-scene-exclude", "[string]"},
       {"emitter-scene-center", "point3d"}, {"emitter-scene-extents", "vector3d"},
       {"emitter-mesh", "string"}, {"emitter-mesh-scale", "vector3d"},
       {"emitter-extents", "vector3d"}, {"emitter-fill", "bool"}, {"emitter-yaw", "float"},
       {"emitter-pitch", "float"}, {"emitter-roll", "float"}, {"velocity-mode", "string"},
       {"velocity-cone-angle", "float"}, {"velocity-target", "point3d"},
       {"velocity-target-spread", "vector3d"}, {"velocity-target-normalized", "bool"},
       {"velocity-target-magnitude", "float"}, {"velocity-speed-variation", "float"},
       {"trail-segments", "int"}, {"trail-duration", "float"}, {"trail-end-scale", "float"},
       {"trail-fade", "float"}, {"trail-eol-fade", "float"},
       {"trail-length", "float"}, {"trail-length-variation", "float"},
       {"trail-length-delta-min", "float"}, {"trail-scale-multiplier", "float"},
       {"trail-alpha-fade", "float"},
       {"trail-texcoord-mode", "string"}, {"trail-texcoord-multiplier", "float"},
       {"particle-instances-only", "bool"}, {"particle-model", "string"}, {"particle-model-scene", "scenemodel3d"},
       {"particle-align-mode", "string"},
       {"particle-align-target", "point3d"}, {"particle-rotation", "vector3d"},
       {"particle-rotation-variation", "vector3d"}, {"particle-angular-velocity", "vector3d"},
       {"particle-angular-velocity-variation", "vector3d"},
       {"particle-casts-shadow", "bool"}, {"particle-receives-shadow", "bool"},
       {"particle-casts-reflections", "bool"}})))
    return failure();
  if (auto list = dyn_cast<RecordListType>(emitters.getInput().getType())) {
    if (auto lights = recordFieldType(records, enums, list.getName(), "particle-lights")) {
      auto light = recordListElement(*lights);
      if (!light || !records.contains(*light) || enums.contains(*light))
        return emitters.emitOpError("3D particle-lights requires a list of light records");
      if (failed(verifySceneLightRecord(emitters, *light, records, enums, "3D particle-lights")))
        return failure();
    }
    if (auto variation = recordFieldType(records, enums, list.getName(), "color-variation")) {
      if (!records.contains(*variation) || enums.contains(*variation))
        return emitters.emitOpError("3D particle color-variation requires an RGBA record");
      for (llvm::StringRef channel : {"red", "green", "blue", "alpha"}) {
        auto field = recordFieldType(records, enums, *variation, channel);
        if (field && field != "float")
          return emitters.emitOpError("3D particle color-variation requires a float field named ") << channel;
      }
    }
    if (auto bursts = recordFieldType(records, enums, list.getName(), "bursts")) {
      auto event = recordListElement(*bursts);
      if (!event || !records.contains(*event) || enums.contains(*event))
        return emitters.emitOpError("3D bursts requires a list of emission event records");
      if (recordFieldType(records, enums, *event, "orientation") &&
          !recordFieldType(records, enums, *event, "position"))
        return emitters.emitOpError("3D burst orientation requires a world position");
      for (const auto &[name, expected] :
           std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>>{
               {"time", "float"}, {"count", "int"}, {"duration", "float"},
               {"count-variation", "int"}, {"enabled", "bool"}, {"position", "point3d"},
               {"orientation", "quaternion3d"}, {"seed", "int"}}) {
        auto field = recordFieldType(records, enums, *event, name);
        if ((name == "time" || name == "count" || field) && field != expected)
          return emitters.emitOpError("3D bursts requires a ") << expected << " field named " << name;
      }
    }
    if (auto track = recordFieldType(records, enums, list.getName(), "emission-track")) {
      auto key = recordListElement(*track);
      if (!key || !records.contains(*key) || enums.contains(*key))
        return emitters.emitOpError("3D emission-track requires a list of keyframe records");
      for (const auto &[name, expected] :
           std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>>{
               {"time", "float"}, {"position", "point3d"}, {"orientation", "quaternion3d"}}) {
        auto field = recordFieldType(records, enums, *key, name);
        if ((name != "orientation" || field) && field != expected)
          return emitters.emitOpError("3D emission-track requires a ") << expected << " field named " << name;
      }
    }
    if (auto animation = recordFieldType(records, enums, list.getName(), "emission-animation")) {
      if (!records.contains(*animation) || enums.contains(*animation))
        return emitters.emitOpError("3D emission-animation requires a record");
      if (!recordFieldType(records, enums, *animation, "mesh") &&
          !recordFieldType(records, enums, *animation, "mesh-asset"))
        return emitters.emitOpError("3D emission-animation requires mesh or mesh-asset");
      for (const auto &[name, expected] :
           std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>>{
               {"mesh", "string"}, {"mesh-asset", "meshasset3d"}, {"node", "string"}, {"clip", "string"},
               {"sample-rate", "float"}, {"position", "point3d"}, {"orientation", "quaternion3d"}, {"scale", "vector3d"}}) {
        auto field = recordFieldType(records, enums, *animation, name);
        if ((name == "node" || name == "clip" || field) && field != expected)
          return emitters.emitOpError("3D emission-animation requires a ") << expected << " field named " << name;
      }
    }
  }
  return success();
}

static LogicalResult verifyParticleAffectors(BindOp affectors, const Records &records,
                                             const EnumLayouts &enums) {
  return verifySceneRecords(
      affectors, affectors.getInput().getType(), records, enums, "3D particle affectors",
      {{"affector-kind", "string"}},
      {{"parent", "string"}, {"parent-node", "string"}, {"particle-group", "string"},
       {"position", "point3d"}, {"position-variation", "vector3d"}, {"direction", "vector3d"},
       {"attractor-shape", "string"}, {"attractor-extents", "vector3d"}, {"attractor-fill", "bool"},
       {"attractor-yaw", "float"}, {"attractor-pitch", "float"}, {"attractor-roll", "float"},
       {"attractor-point-source", "string"}, {"attractor-point-randomize", "bool"}, {"attractor-point-scale", "vector3d"},
       {"attractor-scene-root", "string"}, {"attractor-scene-exclude", "[string]"},
       {"attractor-scene-center", "point3d"}, {"attractor-scene-extents", "vector3d"},
       {"attractor-mesh", "string"}, {"attractor-mesh-scale", "vector3d"}, {"attractor-samples", "int"},
       {"duration", "float"}, {"duration-variation", "float"}, {"start-age", "float"},
       {"hide-at-end", "bool"}, {"radius", "float"}, {"outer-radius", "float"}, {"strength", "float"},
       {"angular-speed", "float"}, {"global-amount", "vector3d"}, {"global-pace", "vector3d"},
       {"global-pace-start", "vector3d"}, {"unique-amount", "vector3d"}, {"unique-pace", "vector3d"},
       {"unique-amount-variation", "float"}, {"unique-pace-variation", "float"},
       {"fade-in-duration", "float"}, {"fade-out-duration", "float"}, {"min-size", "float"},
       {"max-size", "float"}, {"scale-mode", "string"}, {"scale-easing", "string"},
       {"seed", "int"}, {"layers", "int"}, {"enabled", "bool"}});
}

static LogicalResult verifySectionPlanes(BindOp planes, const Records &records,
                                         const EnumLayouts &enums) {
  return verifySceneRecords(
      planes, planes.getInput().getType(), records, enums, "3D section planes",
      {{"point", "point3d"}, {"normal", "vector3d"}}, {{"cap-color", "color"}});
}

static LogicalResult verifyFogVolumes(BindOp volumes, const Records &records,
                                      const EnumLayouts &enums) {
  return verifySceneRecords(
      volumes, volumes.getInput().getType(), records, enums, "3D fog volumes",
      {{"position", "point3d"}, {"size", "vector3d"}, {"density", "float"}, {"color", "color"}},
      {{"parent", "string"}, {"parent-node", "string"}, {"fog-shape", "string"},
       {"visible", "bool"}, {"layers", "int"},
       {"yaw", "float"}, {"pitch", "float"}, {"roll", "float"},
       {"fog-height-enabled", "bool"}, {"fog-height-start", "float"}, {"fog-height-end", "float"},
       {"fog-noise-amount", "float"}, {"fog-noise-scale", "float"}, {"fog-noise-offset", "vector3d"}});
}

static LogicalResult verifySceneReflections(BindOp probes, const Records &records,
                                            const EnumLayouts &enums) {
  return verifySceneRecords(
      probes, probes.getInput().getType(), records, enums, "3D reflection probes",
      {{"position", "point3d"}, {"box-size", "vector3d"}},
      {{"clear-color", "color"}, {"capture-skybox", "bool"}, {"capture-sections", "bool"},
       {"parent", "string"}, {"parent-node", "string"}, {"source", "string"}, {"texture", "string"},
       {"capture-size", "int"}, {"capture-revision", "int"}, {"refresh-mode", "string"},
       {"time-slicing", "string"},
       {"box-offset", "vector3d"}, {"visible", "bool"}, {"yaw", "float"},
       {"pitch", "float"}, {"roll", "float"},
       {"intensity", "float"}, {"parallax-correction", "bool"}, {"layers", "int"},
       {"debug-view", "bool"}});
}

static LogicalResult verifySceneEffectRows(Operation *op, llvm::StringRef record,
                                           const Records &records, const EnumLayouts &enums);

static LogicalResult verifyCaptureTargetBlend(Operation *op, llvm::StringRef blend,
    const Records &records, const EnumLayouts &enums) {
    for (const auto &[field, expected] :
         std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>>{
             {"enabled", "bool"}, {"blend-enabled", "bool"}, {"write-mask", "int"},
             {"constant", "color"}, {"source-color", "string"}, {"destination-color", "string"},
             {"source-alpha", "string"}, {"destination-alpha", "string"},
             {"color-operation", "string"}, {"alpha-operation", "string"}})
      if (auto actual = recordFieldType(records, enums, blend, field);
          actual && *actual != expected)
        return op->emitOpError() << "3D capture target-blend state requires a "
                                      << expected << " field named " << field;
  return success();
}

static LogicalResult verifyCapturePipelineState(Operation *op,
    std::optional<llvm::StringRef> state, const Records &records,
    const EnumLayouts &enums, bool sharedProjection) {
  if (!state)
    return success();
  if (records.find(*state) == records.end() || enums.contains(*state))
    return op->emitOpError("3D scene captures requires a record field named pipeline-state");
  for (const auto &[field, expected] :
       std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>>{
           {"enabled", "bool"}, {"depth-test", "bool"}, {"depth-write", "bool"},
           {"depth-compare", "string"}, {"cull-mode", "string"}, {"blend-mode", "string"},
           {"color-write", "bool"}, {"polygon-mode", "string"}, {"blend-constant", "color"}})
    if (auto actual = recordFieldType(records, enums, *state, field);
        actual && *actual != expected)
      return op->emitOpError() << "3D capture pipeline state requires a " << expected
                                    << " field named " << field;
  if (auto stencil = recordFieldType(records, enums, *state, "stencil")) {
    if (records.find(*stencil) == records.end() || enums.contains(*stencil))
      return op->emitOpError("3D capture pipeline state requires a record field named stencil");
    for (const auto &[field, expected] :
         std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>>{
             {"enabled", "bool"}, {"reference", "int"}, {"read-mask", "int"},
             {"write-mask", "int"}, {"compare", "string"}, {"fail", "string"},
             {"depth-fail", "string"}, {"pass", "string"}})
      if (auto actual = recordFieldType(records, enums, *stencil, field);
          actual && *actual != expected)
        return op->emitOpError() << "3D capture stencil state requires a " << expected
                                      << " field named " << field;
  }
  if (auto blend = recordFieldType(records, enums, *state, "target-blend")) {
    if (!records.contains(*blend) || enums.contains(*blend))
      return op->emitOpError("3D capture pipeline state requires a record field named target-blend");
    if (failed(verifyCaptureTargetBlend(op, *blend, records, enums)))
      return failure();
  }
  if (auto targets = recordFieldType(records, enums, *state, "target-blends")) {
    if (!targets->consume_front("[") || !targets->consume_back("]") ||
        !records.contains(*targets) || enums.contains(*targets))
      return op->emitOpError("3D capture target-blends requires a record list");
    if (recordFieldType(records, enums, *targets, "attachment") != "string")
      return op->emitOpError("3D capture target-blends requires a string field named attachment");
    if (recordFieldType(records, enums, *targets, "constant"))
      return op->emitOpError("3D capture target-blends uses a shared pipeline blend-constant");
    if (failed(verifyCaptureTargetBlend(op, *targets, records, enums)))
      return failure();
  }
  if (sharedProjection &&
      (recordFieldType(records, enums, *state, "viewport") ||
       recordFieldType(records, enums, *state, "scissor")))
    return op->emitOpError("3D capture subpasses use the parent viewport and scissor");
  for (llvm::StringRef region : {"viewport", "scissor"})
    if (auto rect = recordFieldType(records, enums, *state, region)) {
      if (records.find(*rect) == records.end() || enums.contains(*rect))
        return op->emitOpError() << "3D capture pipeline state requires a record field named " << region;
      for (llvm::StringRef field : {"x", "y", "width", "height"})
        if (recordFieldType(records, enums, *rect, field) != "float")
          return op->emitOpError() << "3D capture " << region << " requires a float field named " << field;
      if (auto value = recordFieldType(records, enums, *rect, "enabled"); value && *value != "bool")
        return op->emitOpError() << "3D capture " << region << " requires a bool field named enabled";
    }
  return success();
}

static LogicalResult verifyCaptureModels(Operation *op, llvm::StringRef record,
                                         const Records &records, const EnumLayouts &enums) {
  auto models = recordFieldType(records, enums, record, "models");
  if (!models)
    return success();
  if (!records.contains(*models) || enums.contains(*models))
    return op->emitOpError("3D capture requires a record field named models");
  return verifySceneRecordFields(op, *models, records, enums, "3D capture models", {},
                                 {{"include", "[string]"}, {"exclude", "[string]"},
                                  {"recursive", "bool"}, {"scale", "float"}});
}

static LogicalResult verifyViewportModels(BindOp binding, const Records &records,
                                          const EnumLayouts &enums) {
  auto models = dyn_cast<RecordType>(binding.getInput().getType());
  if (!models || !records.contains(models.getName()) || enums.contains(models.getName()))
    return binding.emitOpError("3D viewport render-models requires a record");
  return verifySceneRecordFields(binding, models.getName(), records, enums,
                                 "3D viewport render-models", {},
                                 {{"include", "[string]"}, {"exclude", "[string]"},
                                  {"recursive", "bool"}});
}

static LogicalResult verifyCaptureShaderConstants(Operation *op, llvm::StringRef record,
                                                   const Records &records, const EnumLayouts &enums) {
  auto constants = recordFieldType(records, enums, record, "shader-constants");
  if (!constants)
    return success();
  if (!constants->consume_front("[") || !constants->consume_back("]") ||
      !records.contains(*constants) || enums.contains(*constants))
    return op->emitOpError("3D capture shader-constants requires a record list");
  if (auto value = recordFieldType(records, enums, *constants, "value");
      value && *value != "int" && *value != "float" && *value != "bool")
    return op->emitOpError("3D capture shader-constants value requires int, float or bool");
  return verifySceneRecordFields(op, *constants, records, enums, "3D capture shader-constants",
                                 {{"name", "string"}}, {{"enabled", "bool"}});
}

static LogicalResult verifyCaptureAugmentInputs(BindOp captures, llvm::StringRef owner,
                                                  const Records &records, const EnumLayouts &enums) {
  auto inputs = recordFieldType(records, enums, owner, "augment-textures");
  if (!inputs)
    return success();
  if (!inputs->consume_front("[") || !inputs->consume_back("]") ||
      !records.contains(*inputs) || enums.contains(*inputs))
    return captures.emitOpError("3D augment-textures requires a record list");
  if (recordFieldType(records, enums, *inputs, "data") != "texturedata2d" &&
      recordFieldType(records, enums, *inputs, "texture") != "string" &&
      recordFieldType(records, enums, *inputs, "item") != "string" &&
      recordFieldType(records, enums, *inputs, "capture") != "string")
    return captures.emitOpError("3D augment-textures requires texturedata2d data or a string texture, item or capture");
  return verifySceneRecordFields(captures, *inputs, records, enums, "3D capture augment texture", {},
      {{"data", "texturedata2d"}, {"texture", "string"}, {"item", "string"},
       {"capture", "string"}, {"attachment", "string"}, {"filter", "string"},
       {"min-filter", "string"}, {"mag-filter", "string"}, {"mip-filter", "string"},
       {"wrap-u", "string"}, {"wrap-v", "string"}, {"wrap-w", "string"},
       {"color-space", "string"}, {"enabled", "bool"}, {"max-anisotropy", "int"}});
}

static LogicalResult verifySceneEffectUniforms(
    Operation *op, llvm::StringRef type, const Records &records, const EnumLayouts &enums,
    llvm::StringRef subject = "3D effect uniforms");

static LogicalResult verifySceneCaptures(BindOp captures, const Records &records,
                                          const EnumLayouts &enums) {
  auto type = captures.getInput().getType();
  if (failed(verifySceneRecords(
          captures, type, records, enums, "3D scene captures", {{"name", "string"}},
          {{"camera", "string"}, {"reflection-plane", "string"}, {"layers", "int"}, {"scale", "float"},
           {"background", "color"}, {"enabled", "bool"}, {"color-source", "string"},
           {"color-format", "string"}, {"material-data-format", "string"},
           {"augment-shader", "string"}, {"augment-parameters", "vector3d"},
           {"combine-attachments", "bool"}, {"render-extensions", "[string]"},
           {"skybox", "bool"}, {"preserve-color", "bool"}, {"preserve-depth-stencil", "bool"},
           {"discard-depth-stencil", "bool"},
           {"multisample-count", "int"},
           {"attachment-reset-revision", "int"},
           {"render-extension-revision", "int"},
           {"depth-source", "string"}, {"depth-clear", "float"}, {"stencil-source", "string"},
           {"stencil-clear", "int"}, {"renderables", "string"}})))
    return failure();
  if (auto list = dyn_cast<RecordListType>(type)) {
    if (auto uniforms = recordFieldType(records, enums, list.getName(), "augment-uniforms");
        uniforms && failed(verifySceneEffectUniforms(
            captures, *uniforms, records, enums, "3D capture augment-uniforms")))
      return failure();
    if (auto outputs = recordFieldType(records, enums, list.getName(), "color-attachments")) {
      if (!outputs->consume_front("[") || !outputs->consume_back("]") ||
          !records.contains(*outputs) || enums.contains(*outputs))
        return captures.emitOpError("3D capture color-attachments requires a record list");
      if (failed(verifySceneRecordFields(captures, *outputs, records, enums,
              "3D capture color attachments", {{"name", "string"}}, {{"format", "string"}, {"main", "bool"}})))
        return failure();
    }
    if (auto effects = recordFieldType(records, enums, list.getName(), "effects")) {
      if (!effects->consume_front("[") || !effects->consume_back("]") ||
          !records.contains(*effects) || enums.contains(*effects))
        return captures.emitOpError("3D capture effects requires a record list");
      if (failed(verifySceneEffectRows(captures, *effects, records, enums)))
        return failure();
    }
    if (auto attachment = recordFieldType(records, enums, list.getName(), "depth-stencil-attachment")) {
      if (!records.contains(*attachment) || enums.contains(*attachment))
        return captures.emitOpError("3D capture depth-stencil-attachment requires a record");
      if (failed(verifySceneRecordFields(captures, *attachment, records, enums,
              "3D capture depth-stencil-attachment", {},
              {{"depth-name", "string"}, {"stencil-name", "string"}, {"format", "string"}})))
        return failure();
    }
    if (auto material = recordFieldType(records, enums, list.getName(), "override-material");
        material && *material != "meshmaterial3d") {
      if (records.find(*material) == records.end() || enums.contains(*material))
        return captures.emitOpError("3D capture override-material requires a material record or meshmaterial3d");
      if (failed(verifySceneMaterial(captures, *material, records, enums)))
        return failure();
    }
    if (failed(verifyCaptureAugmentInputs(captures, list.getName(), records, enums)) ||
        failed(verifyCaptureModels(captures, list.getName(), records, enums)) ||
        failed(verifyCaptureShaderConstants(captures, list.getName(), records, enums)) ||
        failed(verifyCapturePipelineState(captures,
            recordFieldType(records, enums, list.getName(), "pipeline-state"),
            records, enums, false)))
      return failure();
    if (auto passes = recordFieldType(records, enums, list.getName(), "subpasses")) {
      if (!passes->consume_front("[") || !passes->consume_back("]") ||
          !records.contains(*passes) || enums.contains(*passes))
        return captures.emitOpError("3D capture subpasses requires a record list");
      if (auto uniforms = recordFieldType(records, enums, *passes, "augment-uniforms");
          uniforms && failed(verifySceneEffectUniforms(
              captures, *uniforms, records, enums, "3D capture subpass augment-uniforms")))
        return failure();
      if (failed(verifySceneRecordFields(captures, *passes, records, enums,
              "3D capture subpasses", {},
              {{"layers", "int"}, {"renderables", "string"}, {"material-mode", "string"},
               {"augment-shader", "string"}, {"augment-parameters", "vector3d"},
               {"enabled", "bool"}})) ||
          failed(verifyCaptureAugmentInputs(captures, *passes, records, enums)) ||
          failed(verifyCaptureModels(captures, *passes, records, enums)) ||
          failed(verifyCaptureShaderConstants(captures, *passes, records, enums)) ||
          failed(verifyCapturePipelineState(captures,
              recordFieldType(records, enums, *passes, "pipeline-state"), records, enums, true)))
        return failure();
      if (auto material = recordFieldType(records, enums, *passes, "override-material");
          material && *material != "meshmaterial3d") {
        if (!records.contains(*material) || enums.contains(*material))
          return captures.emitOpError("3D capture subpass override-material requires a material record or meshmaterial3d");
        if (failed(verifySceneMaterial(captures, *material, records, enums)))
          return failure();
      }
    }
  }
  return success();
}

static LogicalResult verifySceneEffectUniforms(Operation *op, llvm::StringRef type,
                                               const Records &records, const EnumLayouts &enums,
                                               llvm::StringRef subject) {
  auto schema = records.find(type);
  if (schema == records.end() || enums.contains(type))
    return op->emitOpError() << subject << " require a struct record";
  for (const auto &[field, ty] : schema->second) {
    if (!llvm::StringSwitch<bool>(ty)
             .Cases({"bool", "int", "float", "length", "percent"}, true)
             .Cases({"point2d", "vector2d", "point3d", "vector3d"}, true)
             .Cases({"color", "quaternion3d", "transform2d"}, true)
             .Default(false))
      return op->emitOpError() << subject << " field " << field << " has unsupported type " << ty;
  }
  return success();
}

static LogicalResult verifySceneEffectRows(Operation *effects, llvm::StringRef record,
                                          const Records &records, const EnumLayouts &enums) {
  if (failed(verifySceneRecordFields(
      effects, record, records, enums, "3D effect passes",
      {{"shader", "string"}},
      {{"depth", "bool"}, {"strength", "float"}, {"scale", "float"}, {"parameters", "vector3d"},
       {"input", "string"}, {"output", "string"}, {"history", "bool"}, {"output-format", "string"}})))
    return failure();
  if (auto uniforms = recordFieldType(records, enums, record, "uniforms");
      uniforms && failed(verifySceneEffectUniforms(effects, *uniforms, records, enums)))
    return failure();
  if (auto buffers = recordFieldType(records, enums, record, "buffers")) {
      if (!buffers->consume_front("[") || !buffers->consume_back("]") ||
          (recordFieldType(records, enums, *buffers, "data") != "texturedata2d" &&
           recordFieldType(records, enums, *buffers, "data") != "texturedata3d" &&
           recordFieldType(records, enums, *buffers, "name") != "string" &&
           recordFieldType(records, enums, *buffers, "texture") != "string" &&
           recordFieldType(records, enums, *buffers, "item") != "string" &&
           recordFieldType(records, enums, *buffers, "capture") != "string"))
        return effects->emitOpError("3D effect pass buffers require texturedata2d or texturedata3d data or a string name, texture, item or capture");
      if (auto data = recordFieldType(records, enums, *buffers, "data"); data && *data != "texturedata2d" && *data != "texturedata3d")
        return effects->emitOpError("3D effect pass buffer requires a texturedata2d or texturedata3d field named data");
      for (llvm::StringRef name : {"previous-frame", "enabled"})
        if (auto type = recordFieldType(records, enums, *buffers, name); type && *type != "bool")
          return effects->emitOpError("3D effect pass buffer requires a bool field named ") << name;
      for (llvm::StringRef name : {"name", "texture", "item", "capture", "attachment", "filter", "min-filter", "mag-filter", "mip-filter", "wrap-u", "wrap-v", "wrap-w", "color-space"})
        if (auto type = recordFieldType(records, enums, *buffers, name); type && *type != "string")
          return effects->emitOpError("3D effect pass buffer requires a string field named ") << name;
    }
  return success();
}

static LogicalResult verifySceneEffects(BindOp effects, const Records &records,
                                        const EnumLayouts &enums) {
  if (auto model = dyn_cast<RecordListType>(effects.getInput().getType()))
    return verifySceneEffectRows(effects, model.getName(), records, enums);
  return success();
}

static LogicalResult verifyRecords(ModuleOp module, const Records &records,
                                   const EnumLayouts &enums,
                                   ComboValueTypes &comboValues) {
  auto verified = module.walk([&](Operation *op) -> WalkResult {
    if (failed(verifyEnumOperations(op, enums)))
      return WalkResult::interrupt();
    if (auto physics = dyn_cast<PhysicsFunctionOp>(op)) {
      auto inputs = physics.getInputs();
      if (physicsUsesShapeList(physics.getValue()) && inputs.size() >= 4) {
        auto shapes = dyn_cast<RecordListType>(inputs[3].getType());
        if (shapes && failed(verifyCollisionShapes(op, shapes.getName(), records, enums)))
          return WalkResult::interrupt();
      }
      auto kind = physics.getValue();
      if (kind == "sight-exposure" && inputs.size() == 9 &&
          failed(verifySceneRecords(op, inputs[5].getType(), records, enums,
              "3D sight samples", {{"position", "point3d"}, {"weight", "float"}}, {})))
        return WalkResult::interrupt();
      if (kind == "apply-buoyancy" && inputs.size() == 8 &&
          failed(verifySceneRecords(op, inputs[7].getType(), records, enums,
              "buoyancy samples", {{"position", "point3d"}, {"height", "float"}, {"volume", "float"}}, {})))
        return WalkResult::interrupt();
      if (kind == "set-force-fields" && inputs.size() == 2 &&
          failed(verifySceneRecords(op, inputs[1].getType(), records, enums,
              "force fields",
              {{"center", "point3d"}, {"size", "vector3d"}, {"rotation", "vector3d"},
               {"radius", "float"}, {"acceleration", "vector3d"}, {"attraction", "float"},
               {"drag", "float"}, {"group-mask", "int"}, {"priority", "int"},
               {"replace-gravity", "bool"}}, {})))
        return WalkResult::interrupt();
      if (kind == "restore-motion" && inputs.size() == 2 &&
          failed(verifySceneRecords(op, inputs[1].getType(), records, enums,
              "rigid body motion",
              {{"body", "int"}, {"position", "point3d"}, {"orientation", "quaternion3d"},
               {"velocity", "vector3d"}, {"angular-velocity", "vector3d"}}, {})))
        return WalkResult::interrupt();
      if (physicsSyncsBodies(kind) && inputs.size() >= 2 &&
          failed(verifyPhysicsBodies(op, inputs[1].getType(), records, enums)))
        return WalkResult::interrupt();
      if (physicsSyncsJoints(kind) && inputs.size() >= 3 &&
          failed(verifySceneRecords(op, inputs[2].getType(), records, enums,
              "3D joint declarations",
              {{"id", "string"}, {"joint-kind", "string"}, {"first", "string"},
               {"second", "string"}, {"first-anchor", "point3d"}, {"second-anchor", "point3d"}},
              {{"first-rotation", "vector3d"}, {"second-rotation", "vector3d"},
               {"min", "float"}, {"max", "float"}})))
        return WalkResult::interrupt();
    }
    if (auto track = dyn_cast<GeometryFunctionOp>(op);
        track && track.getValue() == "quaternion-track") {
      if (track.getInputs().size() != 1)
        return WalkResult::interrupt();
      auto keys = dyn_cast<RecordListType>(track.getInputs().front().getType());
      if (!keys || enums.contains(keys.getName())) {
        op->emitOpError("rotation track requires a list of struct records");
        return WalkResult::interrupt();
      }
      if (failed(verifySceneRecords(op, keys, records, enums, "rotation track",
          {{"time", "float"}, {"orientation", "quaternion3d"}}, {})))
        return WalkResult::interrupt();
    }
    if (auto table = dyn_cast<GeometryFunctionOp>(op);
        table && table.getValue() == "prepare-instance-table-3d") {
      if (table.getInputs().size() != 1)
        return WalkResult::interrupt();
      auto rows = dyn_cast<RecordListType>(table.getInputs().front().getType());
      if (!rows || enums.contains(rows.getName())) {
        op->emitOpError("3D instance table requires a list of struct records");
        return WalkResult::interrupt();
      }
      if (failed(verifySceneRecords(op, rows, records, enums, "3D instance table", {},
          {{"position", "point3d"}, {"scale", "vector3d"},
           {"rotation", "vector3d"}, {"orientation", "quaternion3d"}, {"color", "color"},
           {"data-x", "float"}, {"data-y", "float"},
           {"data-z", "float"}, {"data-w", "float"}})))
        return WalkResult::interrupt();
    }
    if (auto repeat = dyn_cast<GeometryFunctionOp>(op);
        repeat && repeat.getValue() == "repeat-rows-3d") {
      if (repeat.getInputs().size() != 2 ||
          failed(verifySceneRecords(op, repeat.getInputs()[1].getType(), records, enums,
             "3D fragment placements", {{"position", "point3d"}},
             {{"scale", "vector3d"}, {"rotation", "vector3d"},
              {"orientation", "quaternion3d"}, {"key", "string"}, {"active", "bool"}})))
        return WalkResult::interrupt();
    }
    if (auto table = dyn_cast<GeometryFunctionOp>(op);
        table && table.getValue() == "random-instance-table-3d") {
      if (table.getInputs().size() != 1)
        return WalkResult::interrupt();
      auto settings = dyn_cast<RecordType>(table.getInputs().front().getType());
      if (!settings || failed(verifyRandomInstanceSettings(op, settings.getName(), records, enums)))
        return WalkResult::interrupt();
    }
    if (auto material = dyn_cast<GeometryFunctionOp>(op);
        material && (material.getValue() == "material-3d" || material.getValue() == "with-material-3d")) {
      if (material.getInputs().empty())
        return WalkResult::interrupt();
      auto fields = dyn_cast<RecordType>(material.getInputs().back().getType());
      if (!fields || failed(verifySceneMaterial(op, fields.getName(), records, enums)))
        return WalkResult::interrupt();
    }
    if (auto picking = dyn_cast<GeometryFunctionOp>(op);
        picking && (picking.getValue() == "scene-node-3d" || picking.getValue() == "bounds-3d" ||
                    picking.getValue() == "subtree-bounds-3d" || picking.getValue() == "prepare-3d" || picking.getValue() == "pick-3d" || picking.getValue() == "pick-camera-3d" ||
                    picking.getValue() == "project-camera-3d" ||
                    picking.getValue() == "unproject-camera-3d" ||
                    picking.getValue() == "map-position-3d" || picking.getValue() == "map-direction-3d" ||
                    picking.getValue() == "map-vector-3d" || picking.getValue() == "node-position-3d" ||
                    picking.getValue() == "node-orientation-3d" || picking.getValue() == "node-scale-3d" ||
                    picking.getValue() == "scene-instance-3d" || picking.getValue() == "scene-instance-camera-3d" ||
                    picking.getValue() == "scene-instance-orbit-3d" ||
                    picking.getValue() == "hit-3d" || picking.getValue() == "hit-camera-3d" ||
                    picking.getValue() == "ray-hit-3d" ||
                    picking.getValue() == "hit-instance-3d" || picking.getValue() == "hit-instance-camera-3d" ||
                    picking.getValue() == "ray-hit-instance-3d" ||
                    picking.getValue() == "hit-row-3d" || picking.getValue() == "hit-row-camera-3d" ||
                    picking.getValue() == "ray-hit-row-3d" || picking.getValue() == "hit-subset-3d" ||
                    picking.getValue() == "hit-subset-camera-3d" || picking.getValue() == "ray-hit-subset-3d" ||
                    picking.getValue() == "pick-in-rect-3d" || picking.getValue() == "pick-in-rect-camera-3d" ||
                    picking.getValue() == "closest-point-3d" || picking.getValue() == "closest-point-on-3d" ||
                    picking.getValue() == "sphere-cast-3d" || picking.getValue() == "sphere-overlap-3d" ||
                    picking.getValue() == "sphere-slide-3d" || picking.getValue() == "sphere-walk-3d" ||
                    picking.getValue() == "capsule-cast-3d" || picking.getValue() == "capsule-supports-3d" ||
                    picking.getValue() == "capsule-overlap-3d" ||
                    picking.getValue() == "capsule-slide-3d" || picking.getValue() == "capsule-walk-3d" ||
                    picking.getValue() == "capsule-trigger-overlap-3d" ||
                    picking.getValue() == "capsule-trigger-crossings-3d" ||
                    picking.getValue() == "capsule-walk-result-3d" ||
                    picking.getValue() == "capsule-walk-with-contacts-3d" ||
                    picking.getValue() == "hit-all-3d" ||
                    picking.getValue() == "hit-all-camera-3d" ||
                    picking.getValue() == "ray-hit-all-3d") &&
        !picking.getInputs().empty() &&
        failed(verifySceneModel(op, picking.getInputs().front().getType(), records, enums)))
      return WalkResult::interrupt();
    if (auto element = dyn_cast<ElementOp>(op);
        element && (isWindow(element.getItemKind()) || element.getItemKind() == ItemKind::SceneView3D))
      for (auto binding : element.getBody().front().getOps<BindOp>())
        if (binding.getName() == "preload-textures" &&
            failed(verifyPreloadTextures(binding, records, enums)))
          return WalkResult::interrupt();
    if (auto camera = dyn_cast<ElementOp>(op); camera && camera.getItemKind() == ItemKind::Camera3D)
      for (auto binding : camera.getBody().front().getOps<BindOp>()) {
        if (binding.getName() != "camera-projection")
          continue;
        auto type = dyn_cast<RecordType>(binding.getInput().getType());
        if (!type || failed(verifyCameraProjection(binding, type.getName(), records, enums)))
          return WalkResult::interrupt();
      }
    if (auto body = dyn_cast<ElementOp>(op); body && body.getItemKind() == ItemKind::RigidBody3D)
      for (auto binding : body.getBody().front().getOps<BindOp>()) {
        if (binding.getName() != "inertia-matrix")
          continue;
        auto type = dyn_cast<RecordType>(binding.getInput().getType());
        for (auto name : {"column-x", "column-y", "column-z"})
          if (!type || recordFieldType(records, enums, type.getName(), name) != "vector3d") {
            binding.emitOpError("RigidBody3D inertia-matrix requires vector3d fields named column-x, column-y and column-z");
            return WalkResult::interrupt();
          }
      }
    if (auto body = dyn_cast<ElementOp>(op);
        body && (body.getItemKind() == ItemKind::RigidBody3D ||
                 body.getItemKind() == ItemKind::CharacterController3D))
      for (auto binding : body.getBody().front().getOps<BindOp>()) {
        if (binding.getName() != "physics-material")
          continue;
        auto type = dyn_cast<RecordType>(binding.getInput().getType());
        if (!type)
          return WalkResult::interrupt();
        for (auto name : {"static-friction", "dynamic-friction", "restitution"})
          if (auto field = recordFieldType(records, enums, type.getName(), name);
              field && *field != "float") {
            binding.emitOpError("physics-material requires a float field named ") << name;
            return WalkResult::interrupt();
          }
      }
    if (auto model = dyn_cast<ElementOp>(op); model && model.getItemKind() == ItemKind::Model3D)
      for (auto binding : model.getBody().front().getOps<BindOp>()) {
        if (binding.getName() == "imported-camera-overrides" ||
            binding.getName() == "imported-light-overrides") {
          auto rows = dyn_cast<RecordListType>(binding.getInput().getType());
          if (failed(verifyImportedNodeOverrides(binding, binding.getName(),
                      rows ? rows.getName() : llvm::StringRef(), records, enums)))
            return WalkResult::interrupt();
          continue;
        }
        if (binding.getName() == "random-instances") {
          auto settings = dyn_cast<RecordType>(binding.getInput().getType());
          if (!settings || failed(verifyRandomInstanceSettings(
                               binding, settings.getName(), records, enums)))
            return WalkResult::interrupt();
          continue;
        }
        if (binding.getName() == "instance-data") {
          auto channels = dyn_cast<RecordType>(binding.getInput().getType());
          if (!channels || failed(verifyInstanceData(binding, channels.getName(),
                                                    "instance-data", records, enums)))
            return WalkResult::interrupt();
          continue;
        }
        if (binding.getName() != "material" && binding.getName() != "material-slots")
          continue;
        if (binding.getName() == "material" && isa<MeshMaterial3DType>(binding.getInput().getType()))
          continue;
        auto type = dyn_cast<RecordType>(binding.getInput().getType());
        if (!type) {
          binding.emitOpError("Model3D material bindings require a record");
          return WalkResult::interrupt();
        }
        if (binding.getName() == "material") {
          if (failed(verifySceneMaterial(binding, type.getName(), records, enums)))
            return WalkResult::interrupt();
        } else {
          auto found = records.find(type.getName());
          if (found == records.end() || enums.contains(type.getName())) {
            binding.emitOpError("unknown Model3D material slots record");
            return WalkResult::interrupt();
          }
          for (const auto &[name, field] : found->second) {
            if (field == "meshmaterial3d")
              continue;
            if (failed(verifySceneMaterial(binding, field, records, enums)))
              return WalkResult::interrupt();
            if (auto slot = recordFieldType(records, enums, field, "slot"); slot && *slot != "string") {
              binding.emitOpError("3D material slot requires a string selector for ") << name;
              return WalkResult::interrupt();
            }
          }
        }
      }
    if (auto path = dyn_cast<ElementOp>(op);
        path && path.getItemKind() == ItemKind::Path3D)
      for (auto binding : path.getBody().front().getOps<BindOp>()) {
        if (binding.getName() == "path-points" &&
            failed(verifySceneRecords(binding, binding.getInput().getType(), records,
                                      enums, "3D path points", {{"position", "point3d"}}, {})))
          return WalkResult::interrupt();
        if (binding.getName() == "material") {
          auto type = dyn_cast<RecordType>(binding.getInput().getType());
          if (!type || failed(verifySceneMaterial(binding, type.getName(), records, enums)))
            return WalkResult::interrupt();
        }
      }
    if (auto decal = dyn_cast<ElementOp>(op);
        decal && decal.getItemKind() == ItemKind::Decal3D)
      for (auto binding : decal.getBody().front().getOps<BindOp>()) {
        if (binding.getName() == "material") {
          auto type = dyn_cast<RecordType>(binding.getInput().getType());
          if (!type || failed(verifySceneMaterial(binding, type.getName(), records, enums)))
            return WalkResult::interrupt();
        }
      }
    if (auto scene = dyn_cast<ElementOp>(op);
        scene && scene.getItemKind() == ItemKind::SceneView3D)
      for (auto binding : scene.getBody().front().getOps<BindOp>())
        if ((binding.getName() == "model" &&
             failed(verifySceneModel(binding, binding.getInput().getType(), records, enums))) ||
            (binding.getName() == "lights" && failed(verifySceneLights(binding, records, enums))) ||
            (binding.getName() == "scissor-rect" && failed(verifySceneScissor(binding, records, enums))) ||
            (binding.getName() == "render-models" && failed(verifyViewportModels(binding, records, enums))) ||
            ((binding.getName() == "environment-sky" || binding.getName() == "skybox-sky") &&
             failed(verifySceneSky(binding, records, enums))) ||
            (binding.getName() == "particle-instance-models" &&
                failed(verifyParticleInstanceModels(binding, records, enums))) ||
            (binding.getName() == "particle-emitters" && failed(verifyParticleEmitters(binding, records, enums))) ||
            (binding.getName() == "particle-affectors" && failed(verifyParticleAffectors(binding, records, enums))) ||
            (binding.getName() == "fog-volumes" && failed(verifyFogVolumes(binding, records, enums))) ||
            (binding.getName() == "section-planes" && failed(verifySectionPlanes(binding, records, enums))) ||
            (binding.getName() == "scene-captures" && failed(verifySceneCaptures(binding, records, enums))) ||
            (binding.getName() == "scene-effects" && failed(verifySceneEffects(binding, records, enums))) ||
            (binding.getName() == "scene-effect-uniforms" &&
             (!isa<RecordType>(binding.getInput().getType()) ||
              failed(verifySceneEffectUniforms(
                  binding, cast<RecordType>(binding.getInput().getType()).getName(), records, enums)))) ||
            (binding.getName() == "reflection-probes" && failed(verifySceneReflections(binding, records, enums))))
          return WalkResult::interrupt();
    for (auto type : op->getResultTypes()) {
      llvm::StringRef name;
      if (auto record = dyn_cast<RecordType>(type))
        name = record.getName();
      else if (auto list = dyn_cast<RecordListType>(type))
        name = list.getName();
      else
        continue;
      if (!records.contains(name)) {
        op->emitOpError("unknown record type ") << name;
        return WalkResult::interrupt();
      }
    }
    if (auto element = dyn_cast<ElementOp>(op);
        element &&
        (failed(verifyViewRecordField(element, records, enums,
                                      "row-height-field", "length")) ||
         failed(verifyViewRecordField(element, records, enums, "section-field",
                                      "string")) ||
         (isVirtualView(element.getItemKind()) &&
          failed(verifyViewRecordField(element, records, enums,
                                       "row-visible-field", "bool"))) ||
         (isRowKeyView(element.getItemKind()) &&
          failed(verifyViewRecordField(element, records, enums, "row-key-field",
                                       "int"))) ||
         (isSelectionList(element.getItemKind()) &&
          failed(verifyViewRecordField(element, records, enums,
                                       "typeahead-field", "string"))) ||
         ((element.getItemKind() == ItemKind::TreeView ||
           element.getItemKind() == ItemKind::StandardTableView) &&
          failed(verifyViewRecordField(element, records, enums, "filter-field",
                                       "string")))))
      return WalkResult::interrupt();
    if (auto element = dyn_cast<ElementOp>(op);
        element && element.getItemKind() == ItemKind::StandardTableView &&
        failed(verifyStandardTable(element, records, enums)))
      return WalkResult::interrupt();
    if (auto element = dyn_cast<ElementOp>(op);
        element &&
        (element.getItemKind() == ItemKind::ComboBox ||
         element.getItemKind() == ItemKind::Tumbler ||
         element.getItemKind() == ItemKind::PathView) &&
        failed(verifyComboModel(element, records, enums, comboValues)))
      return WalkResult::interrupt();
    if (auto element = dyn_cast<ElementOp>(op);
        element && element.getItemKind() == ItemKind::StandardListView) {
      BindOp model;
      BindOp role;
      for (auto bind : element.getBody().front().getOps<BindOp>()) {
        if (bind.getName() == "model")
          model = bind;
        else if (bind.getName() == "text-role")
          role = bind;
      }
      auto record = model ? dyn_cast<RecordListType>(model.getInput().getType()) : RecordListType();
      if (role && !record) {
        role.emitOpError("StandardListView text-role requires a record model");
        return WalkResult::interrupt();
      }
      if (record) {
        std::string field = "text";
        if (role) {
          auto literal = role.getInput().getDefiningOp<LiteralOp>();
          if (!literal) {
            role.emitOpError("StandardListView text-role requires a constant string");
            return WalkResult::interrupt();
          }
          auto parsed = llvm::json::parse(literal.getValue());
          if (!parsed) {
            llvm::consumeError(parsed.takeError());
            return WalkResult::interrupt();
          }
          auto label = parsed->getAsString();
          if (!label)
            return WalkResult::interrupt();
          field = label->str();
        }
        if (recordFieldType(records, enums, record.getName(), field) != "string") {
          model.emitOpError("StandardListView model requires a string field named ") << field;
          return WalkResult::interrupt();
        }
      }
    } else if (auto parser = dyn_cast<ClipboardPasteOp>(op)) {
      auto result = clipboardResult(parser);
      auto link = clipboardTarget(parser);
      if (!result || !link)
        return WalkResult::interrupt();
      auto record = cast<RecordType>(result.getInput().getType());
      auto schema = records.find(record.getName());
      if (schema == records.end() || schema->second.size() != 2 ||
          !llvm::any_of(schema->second, [](const auto &field) {
            return field.first == "accepted" && field.second == "bool";
          }) ||
          !llvm::any_of(schema->second, [&](const auto &field) {
            return field.first == "value" &&
                matchesDeclaredType(link.getInput().getType(), field.second);
          })) {
        parser.emitOpError("requires a result record with accepted: bool and the linked value type");
        return WalkResult::interrupt();
      }
    } else if (auto callback = dyn_cast<CallbackOp>(op)) {
      auto parsed = llvm::json::parse(callback.getParameters());
      if (!parsed) {
        llvm::consumeError(parsed.takeError());
        return WalkResult::interrupt();
      }
      if (auto *parameters = parsed->getAsArray()) {
        for (auto &value : *parameters) {
          auto *parameter = value.getAsObject();
          auto type = parameter ? parameter->getString("ty") : std::nullopt;
          if (!type)
            continue;
          auto name = *type;
          if (recordScalarType(name) || name == "[int]" || name == "[string]" ||
              name == "[Date]" || name == "[hit3d]" || name == "[Hit3D]" ||
              name == "[physicscontact3d]" || name == "[PhysicsContact3D]" ||
              name == "[physicshit3d]" || name == "[PhysicsHit3D]" ||
              name == "TouchPoints" || name == "percent")
            continue;
          const bool wellFormed =
              !name.consume_front("[") || name.consume_back("]");
          if (!wellFormed || !records.contains(name)) {
            op->emitOpError("unknown callback parameter type ") << *type;
            return WalkResult::interrupt();
          }
        }
      }
    } else if (auto make = dyn_cast<MakeRecordOp>(op)) {
      const auto &fields =
          records.find(cast<RecordType>(make.getResult().getType()).getName())
              ->second;
      if (fields.size() != make.getFields().size() ||
          !llvm::all_of(llvm::zip(fields, make.getFields()), [](auto pair) {
            return matchesDeclaredType(std::get<1>(pair).getType(),
                                       std::get<0>(pair).second);
          })) {
        op->emitOpError("record operands must match its field types");
        return WalkResult::interrupt();
      }
    } else if (auto update = dyn_cast<UpdateRecordOp>(op)) {
      auto type = cast<RecordType>(update.getResult().getType());
      if (update.getBase().getType() != type ||
          update.getFields().size() != update.getOverrides().size()) {
        op->emitOpError("record update requires a base of its result type and one name per override");
        return WalkResult::interrupt();
      }
      const auto &schema = records.find(type.getName())->second;
      llvm::StringSet<> seen;
      for (auto [field, value] : llvm::zip(update.getFields(), update.getOverrides())) {
        auto name = cast<StringAttr>(field).getValue();
        if (!seen.insert(name).second ||
            !llvm::any_of(schema, [&](const auto &entry) {
              return entry.first == name &&
                     matchesDeclaredType(value.getType(), entry.second);
            })) {
          op->emitOpError("unknown, duplicate or mismatched record update field: ") << name;
          return WalkResult::interrupt();
        }
      }
    } else if (isa<ModelSumPrefixOp, ModelNumericBoundOp, ModelNearestIndexOp, ModelIndexOfOp>(op)) {
      auto name = cast<RecordListType>(op->getOperand(0).getType()).getName();
      auto path = op->getAttrOfType<StringAttr>("value").getValue();
      bool bound = isa<ModelNumericBoundOp>(op);
      bool valid = isa<ModelIndexOfOp>(op)
          ? recordFieldType(records, enums, name, path) == "string"
          : numericModelField(records, enums, name, path,
                              bound || isa<ModelSumPrefixOp>(op), bound);
      if (!valid) {
        op->emitOpError("invalid model query field: ") << path;
        return WalkResult::interrupt();
      }
    } else if (auto geometry = dyn_cast<GeometryFunctionOp>(op);
               geometry && (geometry.getValue() == "find-navigation-path-3d" ||
                            geometry.getValue() == "nearest-reachable-waypoint-3d")) {
      auto points = cast<RecordListType>(op->getOperand(0).getType()).getName();
      auto links = cast<RecordListType>(op->getOperand(1).getType()).getName();
      if (recordFieldType(records, enums, points, "position") != "point3d" ||
          recordFieldType(records, enums, links, "from-node") != "int" ||
          recordFieldType(records, enums, links, "to-node") != "int") {
        op->emitOpError("navigation points require position: point3d and links require integer from-node and to-node");
        return WalkResult::interrupt();
      }
      for (auto [field, expected] : {std::pair<llvm::StringRef, llvm::StringRef>{"enabled", "bool"},
                                    {"two-way", "bool"}, {"penalty", "float"}}) {
        if (auto type = recordFieldType(records, enums, links, field); type && *type != expected) {
          op->emitOpError("invalid navigation link field ") << field << ", expected " << expected;
          return WalkResult::interrupt();
        }
      }
    } else if (auto geometry = dyn_cast<GeometryFunctionOp>(op);
               geometry && (geometry.getValue() == "canvas-read-pixels" ||
                            geometry.getValue() == "canvas-read-viewport-pixels" ||
                            geometry.getValue() == "canvas-data-url" ||
                            geometry.getValue() == "canvas-save")) {
      if (op->getNumOperands() < 2) {
        op->emitOpError("Canvas pixel operations require a snapshot source and a source model");
        return WalkResult::interrupt();
      }
      auto drawing = dyn_cast<RecordType>(op->getOperand(0).getType());
      auto sources = dyn_cast<RecordListType>(op->getOperand(1).getType());
      if (!drawing || !sources) {
        op->emitOpError("Canvas pixel operations require a snapshot source and a source model");
        return WalkResult::interrupt();
      }
      auto commands = recordFieldType(records, enums, drawing.getName(), "commands");
      if (!commands || !commands->starts_with("[") ||
          commands != recordFieldType(records, enums, sources.getName(), "commands")) {
        op->emitOpError("Canvas pixel operation sources require the same command model type");
        return WalkResult::interrupt();
      }
    } else if (auto measure = dyn_cast<SceneMeasurePathOp>(op)) {
      auto name = cast<RecordListType>(measure.getPoints().getType()).getName();
      constexpr std::pair<llvm::StringLiteral, llvm::StringLiteral> fields[] = {
          {"position", "point3d"}, {"follow", "bool"}, {"anchor", "surfaceanchor3d"},
          {"valid", "bool"}, {"segment", "float"}, {"distance", "float"}};
      for (auto [field, expected] : fields) {
        if (recordFieldType(records, enums, name, field) != llvm::StringRef(expected)) {
          op->emitOpError("invalid measurement record field: ") << field;
          return WalkResult::interrupt();
        }
      }
    } else if (isa<ModelFilterOp, ModelLookupOp, ModelSortByOp>(op)) {
      auto name = cast<RecordListType>(op->getResult(0).getType()).getName();
      auto path = op->getAttrOfType<StringAttr>("value").getValue();
      auto type = recordFieldType(records, enums, name, path);
      if (type != "string" && !(isa<ModelSortByOp>(op) && type == "int")) {
        op->emitOpError("invalid record field for model projection: ") << path;
        return WalkResult::interrupt();
      }
    } else if (auto field = dyn_cast<GetFieldOp>(op)) {
      const auto name = cast<RecordType>(field.getInput().getType()).getName();
      auto schema = records.find(name);
      if (schema == records.end() ||
          !llvm::any_of(schema->second, [&](const auto &entry) {
            return entry.first == field.getValue() &&
                   matchesDeclaredType(field.getResult().getType(),
                                       entry.second);
          })) {
        op->emitOpError("unknown record field or mismatched field type: ")
            << field.getValue();
        return WalkResult::interrupt();
      }
    } else if (auto array = dyn_cast<RecordArrayOp>(op)) {
      auto name = cast<RecordListType>(array.getResult().getType()).getName();
      if (!llvm::all_of(array.getItems(), [&](Value item) {
            return cast<RecordType>(item.getType()).getName() == name;
          })) {
        op->emitOpError("array items must match the record list type");
        return WalkResult::interrupt();
      }
    }
    return WalkResult::advance();
  });
  return failure(verified.wasInterrupted());
}

LogicalResult verifyModule(ModuleOp module) {
  Components components;
  Records records;
  EnumLayouts enums;
  bool hasTranslationCatalog = false;
  for (Operation &op : module.getBody()->getOperations()) {
    if (isa<FontOp>(op))
      continue;
    if (isa<TranslationCatalogOp>(op)) {
      if (hasTranslationCatalog)
        return op.emitOpError("only one translation catalog can be declared");
      hasTranslationCatalog = true;
      continue;
    }
    if (auto record = dyn_cast<RecordDeclOp>(op)) {
      if (failed(indexRecord(record, records, enums)))
        return failure();
      continue;
    }
    auto component = dyn_cast<ComponentOp>(op);
    if (!component)
      return op.emitOpError(
          "expected xr.component, xr.record_decl, xr.font or xr.translation_catalog at module scope");
    if (!components.try_emplace(component.getSymName(), component).second)
      return op.emitOpError("duplicate component ") << component.getSymName();
  }
  ComboValueTypes comboValues;
  if (failed(verifyRecordLayouts(module, records, enums)) ||
      failed(verifyRecords(module, records, enums, comboValues)))
    return failure();
  for (auto &entry : components)
    if (failed(verifyReferences(entry.getValue(), components, comboValues)))
      return failure();
  llvm::DenseSet<Operation *> active, done;
  for (auto &entry : components)
    if (failed(verifyInstanceTree(entry.getValue(), components, active, done)))
      return failure();
  return success();
}
} // namespace xrack::dialect
