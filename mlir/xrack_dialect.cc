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
} // namespace xrack::dialect
