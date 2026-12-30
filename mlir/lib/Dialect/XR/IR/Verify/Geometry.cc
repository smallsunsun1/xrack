#include "mlir/IR/Builders.h"
#include "mlir/IR/OpImplementation.h"
#include "xrack/Dialect/XR/IR/XrackDialect.h"
#include "llvm/ADT/STLExtras.h"
#include "llvm/ADT/SmallVector.h"
#include "llvm/ADT/StringSwitch.h"
#include <utility>

namespace xrack::dialect {
using namespace ::mlir;

namespace {
struct NativeSignature {
  llvm::StringLiteral name, inputs;
  char output;
};

constexpr NativeSignature nativeSignatures[] = {
#include "xrack/Dialect/XR/IR/XrackNativeCalls.inc"
};

bool matchesNativeType(char code, Type type) {
  switch (code) {
  case 'i': return isa<IntType>(type);
  case 'f': return isa<FloatType>(type);
  case 'b': return isa<BoolType>(type);
  case 's': return isa<StringType>(type);
  case 'l': return isa<LengthType>(type);
  case 'p': return isa<Point2DType>(type);
  case 'P': return isa<Point3DType>(type);
  case 'v': return isa<Vector2DType>(type);
  case 'V': return isa<Vector3DType>(type);
  case 'q': return isa<Quaternion3DType>(type);
  case 'c': return isa<ColorType>(type);
  case 'C': return isa<PhysicsContact3DType>(type);
  case 'W': return isa<PhysicsWorld3DType>(type);
  case 'I': return isa<IntListType>(type);
  case 'S': return isa<StringListType>(type);
  case 'r': return isa<RecordType>(type);
  default: return false;
  }
}
} // namespace

static LogicalResult verifyAxes(Operation *op, StringRef axes) {
  if (axes != "xy" && axes != "xz" && axes != "yz" && axes != "xyz")
    return op->emitOpError("expected spatial axes xy, xz, yz or xyz");
  return success();
}

LogicalResult SpatialFiniteOp::verify() {
  return verifyAxes(*this, getValue());
}

LogicalResult SpatialNormOp::verify() {
  auto inputs = getInputs();
  if (inputs.empty() || inputs.size() > 2 ||
      inputs.front().getType() != inputs.back().getType())
    return emitOpError("expected one or two matching points or vectors");
  return verifyAxes(*this, getValue());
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
  if (operation.starts_with("native-")) {
    auto args = getInputs();
    auto result = getResult().getType();
    for (const auto &sig : nativeSignatures) {
      if (sig.name != operation)
        continue;
      if (args.size() != sig.inputs.size() || !matchesNativeType(sig.output, result))
        return emitOpError("incorrect native arity or result type");
      for (auto [arg, code] : llvm::zip(args, sig.inputs))
        if (!matchesNativeType(code, arg.getType()))
          return emitOpError("incorrect native argument type");
      if (sig.output == 'r' && (args.empty() || result != args.back().getType()))
        return emitOpError("native result has the wrong record layout");
      return success();
    }
    return emitOpError("unknown native function");
  }
  if (operation == "spawn-apply" || operation == "spawn-inspect" ||
      operation == "spawn-bodies" || operation == "spawn-sensors") {
    auto args = getInputs();
    bool physics = operation == "spawn-bodies" || operation == "spawn-sensors";
    if (args.size() != (physics ? 3u : 2u) || !isa<RecordType>(args[0].getType()) ||
        !isa<RecordType>(args[1].getType()) ||
        (physics && !isa<PhysicsWorld3DType>(args[2].getType())) ||
        args[1].getType() != getResult().getType())
      return emitOpError("expected spawn request, result layout and optional physics world");
    return success();
  }
  if (operation == "world-apply" || operation == "world-query" ||
      operation == "world-encode" || operation == "world-decode" ||
      operation == "bundle-encode" || operation == "bundle-decode") {
    bool apply = operation == "world-apply", query = operation == "world-query";
    bool decode = operation.ends_with("-decode");
    auto args = getInputs();
    if (args.size() != (apply ? 4u : query || decode ? 2u : 1u))
      return emitOpError("wrong number of world operands");
    for (unsigned i = 0; i < args.size(); ++i) {
      Type t = args[i].getType();
      bool valid = apply && i == 3 ? isa<PhysicsWorld3DType>(t)
                   : decode && i == 0 ? isa<StringListType>(t)
                                     : isa<RecordType>(t);
      if (!valid)
        return emitOpError("invalid world operand type");
    }
    if (apply || query || decode) {
      if (getResult().getType() != args[query ? 0 : 1].getType())
        return emitOpError("world result must match its record operand");
    } else if (!isa<StringListType>(getResult().getType()))
      return emitOpError("archive must be a string list");
    return success();
  }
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
  } else if (operation == "plan-navigation-traffic-3d") {
    if ((getInputs().size() != 6 && getInputs().size() != 7) ||
        !isa<RecordListType>(getInputs()[0].getType()) ||
        !isa<RecordListType>(getInputs()[1].getType()))
      return emitOpError("traffic query requires point and link lists, starts, goals, horizon and spacing");
    auto list = IntListType::get(getContext());
    auto integer = IntType::get(getContext());
    inputs = {getInputs()[0].getType(), getInputs()[1].getType(),
              list, list, integer, FloatType::get(getContext())};
    if (getInputs().size() == 7)
      inputs.push_back(integer);
    output = list;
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
        field == "subsurface" ||
        field == "subsurface-radius" ||
        field == "hair-strength" ||
        field == "diffuse-transmission" ||
        field == "iridescence-factor" ||
        field == "iridescence-index-of-refraction" ||
        field == "iridescence-thickness-minimum" ||
        field == "iridescence-thickness-maximum") && isa<FloatType>(type)) ||
      ((field == "emissive-factor" || field == "hair-tangent") &&
       isa<Vector3DType>(type)))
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
} // namespace xrack::dialect
