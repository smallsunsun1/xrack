#include "mlir/IR/Builders.h"
#include "mlir/IR/OpImplementation.h"
#include "xrack/Dialect/XR/IR/XrackDialect.h"
#include "llvm/ADT/STLExtras.h"
#include "llvm/ADT/SmallVector.h"
#include "llvm/ADT/StringExtras.h"
#include "llvm/ADT/StringSwitch.h"
#include "llvm/Support/JSON.h"
#include <cmath>
#include <optional>
#include <utility>

namespace xrack::dialect {
using namespace ::mlir;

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
      getValue() == "plan-navigation-traffic-3d" || getValue() == "find-navigation-path-3d")
    effects.emplace_back(MemoryEffects::Allocate::get(), cast<OpResult>(getResult()));
  if (getValue() == "tile-visibility-path" || getValue() == "tile-visible-cells" ||
      getValue() == "tile-fog-texture" || getValue() == "tile-line-of-sight" ||
      getValue() == "canvas-text-width" || getValue() == "canvas-text-outline" ||
      getValue() == "canvas-image-data" || getValue() == "canvas-image-url" ||
      getValue() == "canvas-frame-timestamp" || getValue() == "canvas-frame-cutoff" ||
      getValue() == "canvas-pin-source" || getValue() == "canvas-source-item-size")
    effects.emplace_back(MemoryEffects::Read::get());
  // Record payloads can contain mutable models. Scalar native helpers
  // remain pure, while a returned record owns fresh detached lists.
  if (getValue().starts_with("native-")) {
    if (llvm::any_of(getInputs(), [](Value v) {
          return isa<RecordType, IntListType, StringListType>(v.getType());
        }))
      effects.emplace_back(MemoryEffects::Read::get());
    if (isa<RecordType, IntListType>(getResult().getType()))
      effects.emplace_back(MemoryEffects::Allocate::get(), cast<OpResult>(getResult()));
  }
  if (getValue() == "spawn-inspect")
    effects.emplace_back(MemoryEffects::Read::get());
  if (getValue().starts_with("native-write-") || getValue() == "spawn-apply" || getValue() == "spawn-bodies" ||
      getValue() == "spawn-sensors" || getValue() == "world-apply" ||
      getValue() == "canvas-save" || getValue() == "canvas-frame-handle" ||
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

LogicalResult StringFunctionOp::verify() {
  auto operation = getValue();
  if (operation == "table") {
    if (!isa<StyledTextType>(getResult().getType()) || getInputs().size() != 2 ||
        !llvm::all_of(getInputs(), [](Value value) { return isa<IntType>(value.getType()); }))
      return emitOpError("table expects integer row and column counts");
    return success();
  }
  if (operation == "inline-image") {
    auto *ctx = getContext();
    llvm::SmallVector<Type, 4> expected{ImageType::get(ctx), StringType::get(ctx),
                                        LengthType::get(ctx), LengthType::get(ctx)};
    if (!isa<StyledTextType>(getResult().getType()) ||
        !llvm::equal(getInputs().getTypes(), expected))
      return emitOpError("inline-image expects an image, description, width and height");
    return success();
  }
  unsigned arity = llvm::StringSwitch<unsigned>(operation)
                       .Case("replace-all", 3)
                       .Cases({"contains", "starts-with", "ends-with", "to-int", "to-float"}, 2)
                       .Cases({"trim", "is-empty", "character-count", "lowercase",
                               "uppercase", "is-int", "is-float", "from-html",
                               "from-markdown", "from-html-with-lists",
                               "from-markdown-with-lists", "plain-text", "text-with-alternatives", "to-html"}, 1)
                       .Default(0);
  if (!arity || getInputs().size() != arity)
    return emitOpError("unknown string function or wrong argument count");
  auto *context = getContext();
  auto string = StringType::get(context);
  Type result = llvm::StringSwitch<Type>(operation)
                    .Cases({"trim", "replace-all", "lowercase", "uppercase",
                            "plain-text", "text-with-alternatives", "to-html"}, string)
                    .Cases({"from-html", "from-markdown", "from-html-with-lists",
                            "from-markdown-with-lists"}, StyledTextType::get(context))
                    .Cases({"character-count", "to-int"}, IntType::get(context))
                    .Case("to-float", FloatType::get(context))
                    .Default(BoolType::get(context));
  if (result != getResult().getType())
    return emitOpError("invalid string function result type");
  for (auto [index, input] : llvm::enumerate(getInputs())) {
    bool fallback = index == 1 && (operation == "to-int" || operation == "to-float");
    Type operand = operation == "plain-text" || operation == "text-with-alternatives" ||
                           operation == "to-html"
                       ? Type(StyledTextType::get(context))
                       : Type(string);
    if (input.getType() != (fallback ? result : operand))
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
    valid = spelling == "auto" || spelling == "next" || spelling == "done" ||
            spelling == "go" || spelling == "send" || spelling == "search" ||
            spelling == "previous";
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
} // namespace xrack::dialect
