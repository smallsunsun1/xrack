#include "RewriteUtils.h"
#include "mlir/IR/PatternMatch.h"
#include "xrack/Dialect/XR/IR/XrackDialect.h"
#include "xrack/Dialect/XR/Transforms/Passes.h"
#include "llvm/ADT/STLExtras.h"
#include "llvm/ADT/SmallString.h"
#include "llvm/ADT/StringExtras.h"
#include <algorithm>
#include <cmath>
#include <limits>
#include <numbers>
#include <utility>

namespace xrack::dialect {
using namespace ::mlir;

namespace {
using GeometryNumbers = llvm::SmallVector<double, 6>;
constexpr double identity2D[] = {1.0, 0.0, 0.0, 1.0, 0.0, 0.0};
constexpr double identityQuaternion[] = {0.0, 0.0, 0.0, 1.0};

std::optional<GeometryNumbers> geometryNumbers(Value value) {
  while (auto local = value.getDefiningOp<LocalOp>())
    value = local.getInput();
  auto literal = value.getDefiningOp<LiteralOp>();
  if (!literal)
    return std::nullopt;
  if (isa<LengthType, FloatType>(value.getType())) {
    if (auto number = parseFloatLiteral(literal.getValue()))
      return GeometryNumbers{*number};
    return std::nullopt;
  }
  return parseGeometryLiteral(value.getType(), literal.getValue());
}

bool isIdentity2D(llvm::ArrayRef<double> values) {
  return values == llvm::ArrayRef<double>(identity2D);
}

// Linear matrix products use the same separate operations as Rust.
double geometryDot(double a, double b, double c, double d,
                   std::optional<double> bias = std::nullopt) {
  constexpr auto rounding = llvm::APFloat::rmNearestTiesToEven;
  llvm::APFloat first(a), second(c);
  first.multiply(llvm::APFloat(b), rounding);
  second.multiply(llvm::APFloat(d), rounding);
  first.add(second, rounding);
  if (bias)
    first.add(llvm::APFloat(*bias), rounding);
  return first.convertToDouble();
}

// Match xrack_runtime's affine_coordinate, including the low bits recovered
// when the product and translation are large and have opposite signs.
double geometryAffine(double a, double x, double b, double y, double offset) {
  using llvm::APFloat;
  constexpr auto rounding = APFloat::rmNearestTiesToEven;
  auto fused = [&](double coefficient, double point, const APFloat &origin) {
    APFloat result(coefficient);
    result.fusedMultiplyAdd(APFloat(point), origin, rounding);
    return result;
  };
  APFloat origin(offset);
  if (b == 0.0 && std::isfinite(y))
    return fused(a, x, origin).convertToDouble();
  if (a == 0.0 && std::isfinite(x))
    return fused(b, y, origin).convertToDouble();

  APFloat product(b);
  product.multiply(APFloat(y), rounding);
  APFloat sum(product);
  sum.add(origin, rounding);
  if (!sum.isFinite())
    return geometryDot(a, x, b, y, offset);
  bool productLarger = std::abs(product.convertToDouble()) >= std::abs(offset);
  APFloat sumError = productLarger ? product : origin;
  sumError.subtract(sum, rounding);
  sumError.add(productLarger ? origin : product, rounding);
  product.changeSign();
  APFloat error = fused(b, y, product);
  error.add(sumError, rounding);
  APFloat result = fused(a, x, sum);
  result.add(error, rounding);
  return result.convertToDouble();
}

GeometryNumbers compose2D(const GeometryNumbers &a, const GeometryNumbers &b) {
  if (isIdentity2D(a))
    return b;
  if (isIdentity2D(b))
    return a;
  return {geometryDot(b[0], a[0], b[2], a[1]),
          geometryDot(b[1], a[0], b[3], a[1]),
          geometryDot(b[0], a[2], b[2], a[3]),
          geometryDot(b[1], a[2], b[3], a[3]),
          geometryAffine(b[0], a[4], b[2], a[5], b[4]),
          geometryAffine(b[1], a[4], b[3], a[5], b[5])};
}

LogicalResult replaceGeometryLiteral(PatternRewriter &rewriter, Operation *op,
                                     llvm::ArrayRef<double> values) {
  llvm::SmallString<128> spelling;
  for (double value : values) {
    if (!std::isfinite(value))
      return failure();
    llvm::SmallString<32> coordinate;
    llvm::APFloat(value).toString(coordinate);
    if (!spelling.empty())
      spelling += ' ';
    spelling += coordinate;
  }
  replaceLiteral(rewriter, op, spelling);
  return success();
}

// Dropping an unevaluated scene expression could drop a callback or a trap.
static bool staticGeometryArgument(Value value) {
  if (value.getDefiningOp<LiteralOp>())
    return true;
  auto *op = value.getDefiningOp();
  return op && isa<RecordArrayOp, MakeRecordOp, IntArrayOp>(op) &&
         llvm::all_of(op->getOperands(), staticGeometryArgument);
}

struct FoldGeometryFunction : OpRewritePattern<GeometryFunctionOp> {
  using OpRewritePattern::OpRewritePattern;

  LogicalResult matchAndRewrite(GeometryFunctionOp op, PatternRewriter &rewriter) const override {
    auto operation = op.getValue();
    auto inputs = op.getInputs();
    const bool volume = operation == "volume-rgba8";
    if ((operation == "texture-rgba8" || volume) && inputs.size() == (volume ? 4 : 3)) {
      auto pixels = inputs.back().getDefiningOp<IntArrayOp>();
      auto integer = [](Value value) -> std::optional<int64_t> {
        auto literal = value.getDefiningOp<LiteralOp>();
        int64_t number;
        if (!literal || literal.getValue().getAsInteger(10, number))
          return std::nullopt;
        return number;
      };
      if (!pixels || !inputs.back().hasOneUse() || !staticGeometryArgument(inputs.back()))
        return failure();
      llvm::SmallVector<int64_t, 3> dimensions;
      for (Value input : inputs.drop_back()) {
        const auto side = integer(input);
        if (!side)
          return failure();
        dimensions.push_back(*side);
      }
      const auto limit = volume ? MaxVolumeDataDimension : MaxTextureDataDimension;
      size_t byteCount = 4;
      std::string packed;
      for (int64_t side : dimensions) {
        if (side < 1 || (volume && side > limit)) {
          replaceLiteral(rewriter, op, "");
          return success();
        }
        if (side > limit || byteCount > MaxProceduralTextureBytes / static_cast<size_t>(side)) {
          // The runtime accepts 2D buffers larger than the packed IR budget.
          if (!volume)
            return failure();
          replaceLiteral(rewriter, op, "");
          return success();
        }
        byteCount *= side;
        if (!packed.empty())
          packed += 'x';
        packed += std::to_string(side);
      }
      if (byteCount != pixels.getItems().size()) {
        replaceLiteral(rewriter, op, "");
        return success();
      }
      packed += ':';
      packed.reserve(packed.size() + pixels.getItems().size() * 2);
      for (Value byte : pixels.getItems()) {
        const auto value = integer(byte);
        if (!value || *value < 0 || *value > 255) {
          replaceLiteral(rewriter, op, "");
          return success();
        }
        packed.push_back(llvm::hexdigit(*value >> 4));
        packed.push_back(llvm::hexdigit(*value & 15));
      }
      replaceLiteral(rewriter, op, packed);
      return success();
    }
    if (operation == "identity")
      return replaceGeometryLiteral(rewriter, op, identity2D);
    if (operation == "quaternion-identity")
      return replaceGeometryLiteral(rewriter, op, identityQuaternion);
    if (operation == "combine-3d" && inputs.size() == 2) {
      for (unsigned slot : {0u, 1u}) {
        auto empty = inputs[slot].getDefiningOp<LiteralOp>();
        if (empty && empty.getValue().empty()) {
          rewriter.replaceOp(op, inputs[1 - slot]);
          return success();
        }
      }
    }
    if (inputs.empty())
      return failure();
    if (operation == "quaternion-look-rotation" || operation == "quaternion-look-at") {
      bool endpoints = operation == "quaternion-look-at";
      auto first = geometryNumbers(inputs.front());
      auto target = endpoints ? geometryNumbers(inputs[1]) : std::nullopt;
      if (!first || (endpoints && !target))
        return failure();
      auto upIndex = endpoints ? 2u : 1u;
      bool worldUp = true;
      if (inputs.size() > upIndex) {
        auto up = geometryNumbers(inputs[upIndex]);
        if (!up)
          return failure();
        worldUp = (*up)[0] == 0.0 && (*up)[1] >= 0.0 && (*up)[2] == 0.0;
      }
      bool zeroDirection = endpoints
          ? *first == *target
          : llvm::all_of(*first, [](double lane) { return lane == 0.0; });
      bool negativeZ = endpoints
          ? (*first)[0] == (*target)[0] && (*first)[1] == (*target)[1] && (*target)[2] < (*first)[2]
          : (*first)[0] == 0.0 && (*first)[1] == 0.0 && (*first)[2] < 0.0;
      if (zeroDirection || (worldUp && negativeZ))
        return replaceGeometryLiteral(rewriter, op, identityQuaternion);
      return failure();
    }
    if (operation == "quaternion-track") {
      auto keys = inputs.front().getDefiningOp<RecordArrayOp>();
      if (!keys || !keys.getItems().empty() || !inputs.front().hasOneUse())
        return failure();
      replaceLiteral(rewriter, op, "");
      return success();
    }
    if (operation == "quaternion-track-keys") {
      RotationTrackKeys packed;
      packed.reserve(inputs.size() / 2 * 5);
      for (Value input : inputs) {
        auto numbers = geometryNumbers(input);
        if (!numbers)
          return failure();
        llvm::append_range(packed, *numbers);
      }
      return replaceGeometryLiteral(rewriter, op, packed);
    }
    if (operation == "quaternion-sample") {
      auto track = inputs.front().getDefiningOp<LiteralOp>();
      auto time = geometryNumbers(inputs[1]);
      if (!track || !time)
        return failure();
      auto keys = parseRotationTrackLiteral(track.getValue());
      if (!keys)
        return failure();
      if (keys->empty())
        return replaceGeometryLiteral(rewriter, op, identityQuaternion);
      llvm::ArrayRef<double> packed(*keys);
      if (time->front() <= packed.front() || packed.size() == 5)
        return replaceGeometryLiteral(rewriter, op, packed.slice(1, 4));
      if (time->front() >= packed[packed.size() - 5])
        return replaceGeometryLiteral(rewriter, op, packed.take_back(4));
      for (size_t key = 5; key < packed.size(); key += 5)
        if (time->front() == packed[key])
          return replaceGeometryLiteral(rewriter, op, packed.slice(key + 1, 4));
      return failure();
    }
    if (operation == "quaternion-new") {
      GeometryNumbers components;
      for (Value input : inputs) {
        auto value = geometryNumbers(input);
        if (!value || value->size() != 1)
          return failure();
        components.push_back(value->front());
      }
      return replaceGeometryLiteral(rewriter, op, components);
    }
    if (operation == "quaternion-compose" || operation == "quaternion-inverse") {
      for (auto [index, input] : llvm::enumerate(inputs)) {
        auto value = geometryNumbers(input);
        if (!value || llvm::ArrayRef<double>(*value) != llvm::ArrayRef<double>(identityQuaternion))
          continue;
        if (operation == "quaternion-inverse")
          return replaceGeometryLiteral(rewriter, op, identityQuaternion);
        rewriter.replaceOp(op, inputs[1 - index]);
        return success();
      }
      return failure();
    }
    if (operation == "table-instance-3d") {
      if (inputs.size() != 2 || !staticGeometryArgument(inputs[1]))
        return failure();
      if (inputs.front().getDefiningOp<LiteralOp>()) {
        replaceLiteral(rewriter, op, "");
        return success();
      }
      auto prepared = inputs.front().getDefiningOp<GeometryFunctionOp>();
      if (!prepared || prepared.getValue() != "prepare-instance-table-3d" ||
          prepared.getInputs().size() != 1)
        return failure();
      auto model = prepared.getInputs().front();
      auto rows = model.getDefiningOp<RecordArrayOp>();
      auto literal = inputs[1].getDefiningOp<LiteralOp>();
      int64_t index;
      if (!rows || !model.hasOneUse() || !staticGeometryArgument(model) ||
          !literal || literal.getValue().getAsInteger(10, index) ||
          (index >= 0 && uint64_t(index) < rows.getItems().size()))
        return failure();
      replaceLiteral(rewriter, op, "");
      return success();
    }
    if (operation == "hit-all-3d" || operation == "hit-all-camera-3d" ||
        operation == "ray-hit-all-3d" || operation == "sphere-overlap-3d") {
      auto model = inputs.front().getDefiningOp<RecordArrayOp>();
      bool emptyModel = model && model.getItems().empty() && inputs.front().hasOneUse();
      bool emptyLayers = false;
      const unsigned withMask = operation == "hit-all-3d" ? 7u
                                : operation == "sphere-overlap-3d" ? 4u : 5u;
      if (inputs.size() == withMask)
        if (auto mask = inputs.back().getDefiningOp<LiteralOp>()) {
          int64_t bits;
          emptyLayers = !mask.getValue().getAsInteger(10, bits) && bits == 0;
        }
      if (!emptyModel && !emptyLayers)
        return failure();
      rewriter.replaceOpWithNewOp<Hit3DArrayOp>(
          op, op.getResult().getType(), ValueRange{}, "");
      return success();
    }
    if (operation == "hit-row-3d" || operation == "hit-row-camera-3d" || operation == "ray-hit-row-3d" ||
        operation == "hit-subset-3d" || operation == "hit-subset-camera-3d" || operation == "ray-hit-subset-3d" ||
        operation == "hit-instance-3d" || operation == "hit-instance-camera-3d" || operation == "ray-hit-instance-3d") {
      bool subset = operation.contains("-subset-");
      const unsigned selectorIndex = operation.starts_with("ray-") || operation.ends_with("-camera-3d") ? 4u : 6u;
      const unsigned count = operation.contains("-instance-") ? 3u : 1u;
      if (inputs.size() < selectorIndex + count)
        return failure();
      bool empty = false;
      if (subset) {
        auto rows = inputs[selectorIndex].getDefiningOp<IntArrayOp>();
        empty = rows && rows.getItems().empty();
      } else {
        for (auto [offset, value] : llvm::enumerate(inputs.slice(selectorIndex, count))) {
          auto literal = value.getDefiningOp<LiteralOp>();
          int64_t index;
          int64_t minimum = count == 3 && offset == 1 ? -1 : 0;
          empty |= literal && !literal.getValue().getAsInteger(10, index) &&
                   (index < minimum || index > std::numeric_limits<uint32_t>::max());
        }
      }
      if (inputs.size() == selectorIndex + count + 1)
        if (auto mask = inputs.back().getDefiningOp<LiteralOp>()) {
          int64_t bits;
          empty |= !mask.getValue().getAsInteger(10, bits) && bits == 0;
        }
      if (!empty || !llvm::all_of(inputs, staticGeometryArgument))
        return failure();
      if (subset)
        rewriter.replaceOpWithNewOp<Hit3DArrayOp>(op, op.getResult().getType(), ValueRange{}, "");
      else
        replaceLiteral(rewriter, op, "");
      return success();
    }
    if (operation == "pick-in-rect-3d" || operation == "pick-in-rect-camera-3d") {
      const unsigned endIndex = operation == "pick-in-rect-3d" ? 6u : 4u;
      if (inputs.size() <= endIndex)
        return failure();
      auto model = inputs.front().getDefiningOp<RecordArrayOp>();
      auto start = geometryNumbers(inputs[endIndex - 1]);
      auto end = geometryNumbers(inputs[endIndex]);
      bool empty = (model && model.getItems().empty()) ||
                   (start && end && ((*start)[0] == (*end)[0] ||
                                     (*start)[1] == (*end)[1]));
      if (inputs.size() == endIndex + 2)
        if (auto mask = inputs.back().getDefiningOp<LiteralOp>()) {
          int64_t bits;
          empty |= !mask.getValue().getAsInteger(10, bits) && bits == 0;
        }
      if (!empty || !llvm::all_of(inputs, staticGeometryArgument))
        return failure();
      rewriter.replaceOpWithNewOp<IntArrayOp>(
          op, op.getResult().getType(), ValueRange{}, "");
      return success();
    }
    if (operation == "closest-point-3d" || operation == "closest-point-on-3d") {
      const unsigned radiusIndex = operation == "closest-point-3d" ? 2u : 3u;
      if (inputs.size() <= radiusIndex)
        return failure();
      auto model = inputs.front().getDefiningOp<RecordArrayOp>();
      auto radius = geometryNumbers(inputs[radiusIndex]);
      bool miss = (model && model.getItems().empty()) ||
                  (radius && radius->front() < 0.0);
      if (inputs.size() == radiusIndex + 2)
        if (auto mask = inputs.back().getDefiningOp<LiteralOp>()) {
          int64_t bits;
          miss |= !mask.getValue().getAsInteger(10, bits) && bits == 0;
        }
      if (!miss || !llvm::all_of(inputs, staticGeometryArgument))
        return failure();
      replaceLiteral(rewriter, op, "");
      return success();
    }
    if ((operation == "capsule-trigger-crossings-3d" || operation == "capsule-walk-result-3d" ||
         operation == "capsule-walk-with-contacts-3d") &&
        inputs.size() >= 5 && llvm::all_of(inputs, staticGeometryArgument)) {
      auto motion = geometryNumbers(inputs[2]);
      if (!motion)
        return failure();
      auto hitList = Hit3DListType::get(op.getContext());
      if (operation == "capsule-trigger-crossings-3d") {
        auto from = geometryNumbers(inputs[1]);
        if (from && *from == *motion) {
          rewriter.replaceOpWithNewOp<Hit3DArrayOp>(op, hitList, ValueRange{}, "");
          return success();
        }
      } else if (llvm::all_of(*motion, [](double value) { return value == 0.0; })) {
        // An idle capsule can still be grounded. Fold only when its collision
        // mask or its statically built scene excludes every surface.
        auto model = inputs.front().getDefiningOp<RecordArrayOp>();
        bool noSurfaces = model && model.getItems().empty();
        if (inputs.size() == 9)
          if (auto mask = inputs.back().getDefiningOp<LiteralOp>()) {
            int64_t bits;
            noSurfaces |= !mask.getValue().getAsInteger(10, bits) && bits == 0;
          }
        if (noSurfaces) {
          auto empty = rewriter.create<Hit3DArrayOp>(op.getLoc(), hitList, ValueRange{}, "");
          rewriter.replaceOpWithNewOp<WalkResult3DOp>(
              op, op.getResult().getType(), inputs[1], empty.getResult(), "");
          return success();
        }
      }
    }
    if (operation == "capsule-cast-3d" || operation == "capsule-overlap-3d" ||
        operation == "capsule-slide-3d" || operation == "capsule-walk-3d") {
      unsigned segmentIndex = operation == "capsule-cast-3d" ? 5 :
                              operation == "capsule-overlap-3d" ? 3 : 4;
      if (inputs.size() > segmentIndex) {
        auto segment = geometryNumbers(inputs[segmentIndex]);
        if (segment && segment->size() == 1 && segment->front() == 0.0) {
          SmallVector<Value> sphereInputs(inputs.begin(), inputs.end());
          sphereInputs.erase(sphereInputs.begin() + segmentIndex);
          auto sphere = (llvm::Twine("sphere-") + operation.drop_front(8)).str();
          rewriter.replaceOpWithNewOp<GeometryFunctionOp>(op, op.getResult().getType(),
                                                         sphereInputs, sphere);
          return success();
        }
      }
    }
    if ((operation == "sphere-slide-3d" || operation == "sphere-walk-3d" ||
         operation == "capsule-slide-3d" || operation == "capsule-walk-3d") && inputs.size() >= 4) {
      auto displacement = geometryNumbers(inputs[2]);
      if (displacement && displacement->size() == 3 &&
          llvm::all_of(*displacement, [](double value) { return value == 0.0; })) {
        rewriter.replaceOp(op, inputs[1]);
        return success();
      }
      return failure();
    }
    if (operation == "scene-instance-3d" || operation == "scene-instance-camera-3d" ||
        operation == "scene-instance-orbit-3d") {
      if (inputs.size() < 4 || !llvm::all_of(inputs, staticGeometryArgument))
        return failure();
      auto model = inputs.front().getDefiningOp<RecordArrayOp>();
      bool missing = model && model.getItems().empty() && inputs.front().hasOneUse();
      auto address = inputs.take_back(3);
      for (auto [offset, value] : llvm::enumerate(address)) {
        auto literal = value.getDefiningOp<LiteralOp>();
        int64_t index;
        missing |= literal && !literal.getValue().getAsInteger(10, index) &&
                   (index < (offset == 0 ? 0 : -1) ||
                    index > std::numeric_limits<uint32_t>::max());
      }
      if (!missing)
        return failure();
      replaceLiteral(rewriter, op, "");
      return success();
    }
    if (operation == "map-position-3d" || operation == "map-direction-3d") {
      if (inputs.size() != 5 || !llvm::all_of(inputs, staticGeometryArgument))
        return failure();
      auto from = stringLiteral(inputs[1].getDefiningOp<LiteralOp>());
      auto to = stringLiteral(inputs[2].getDefiningOp<LiteralOp>());
      if (!from || !to)
        return failure();
      if (from->empty() && to->empty()) {
        if (!geometryNumbers(inputs[3]))
          return failure();
        rewriter.replaceOp(op, inputs[3]);
        return success();
      }
      if (auto model = inputs.front().getDefiningOp<RecordArrayOp>();
          model && model.getItems().empty()) {
        rewriter.replaceOp(op, inputs[4]);
        return success();
      }
      return failure();
    }
    if (operation == "point-3d" || operation == "vector-3d") {
      GeometryNumbers values;
      for (auto input : inputs) {
        auto number = geometryNumbers(input);
        if (!number)
          return failure();
        values.push_back(number->front());
      }
      return replaceGeometryLiteral(rewriter, op, values);
    }
    auto a = geometryNumbers(inputs[0]);
    auto b = inputs.size() == 2 ? geometryNumbers(inputs[1]) : std::nullopt;
    if (operation == "compose") {
      if (a && isIdentity2D(*a)) {
        rewriter.replaceOp(op, inputs[1]);
        return success();
      }
      if (b && isIdentity2D(*b)) {
        rewriter.replaceOp(op, inputs[0]);
        return success();
      }
    }
    if (operation == "map-point" && a && isIdentity2D(*a)) {
      rewriter.replaceOp(op, inputs[1]);
      return success();
    }
    if (operation == "map-vector" && a &&
        llvm::ArrayRef<double>(*a).take_front(4) ==
            llvm::ArrayRef<double>(identity2D).take_front(4)) {
      rewriter.replaceOp(op, inputs[1]);
      return success();
    }
    if (!a || (inputs.size() == 2 && !b))
      return failure();

    GeometryNumbers result;
    if (operation == "point" || operation == "vector") {
      result = {(*a)[0], (*b)[0]};
    } else if (operation == "translation") {
      result = {1.0, 0.0, 0.0, 1.0, (*a)[0], (*b)[0]};
    } else if (operation == "scale") {
      result = {(*a)[0], 0.0, 0.0, (*b)[0], 0.0, 0.0};
    } else if (operation == "rotation") {
      double degrees = std::fmod((*a)[0], 360.0);
      if (degrees < 0.0)
        degrees += 360.0;
      double radians = degrees * (std::numbers::pi / 180.0);
      auto snap = [](double value) { return std::abs(value) < 1e-12 ? 0.0 : value; };
      double sin = snap(std::sin(radians)), cos = snap(std::cos(radians));
      result = {cos, sin, -sin, cos, 0.0, 0.0};
    } else if (operation == "compose") {
      result = compose2D(*a, *b);
    } else if (operation == "around") {
      if (isIdentity2D(*a))
        return replaceGeometryLiteral(rewriter, op, identity2D);
      auto [x, y] = std::pair{(*b)[0], (*b)[1]};
      result = compose2D(compose2D({1.0, 0.0, 0.0, 1.0, -x, -y}, *a),
                         {1.0, 0.0, 0.0, 1.0, x, y});
    } else if (operation == "map-point" || operation == "map-vector") {
      auto [x, y] = std::pair{(*b)[0], (*b)[1]};
      auto &m = *a;
      double tx = operation == "map-point" ? m[4] : 0.0;
      double ty = operation == "map-point" ? m[5] : 0.0;
      result = {geometryAffine(m[0], x, m[2], y, tx),
                geometryAffine(m[1], x, m[3], y, ty)};
    } else {
      return failure();
    }
    return replaceGeometryLiteral(rewriter, op, result);
  }
};

template <typename Field>
struct FoldGeometryField : OpRewritePattern<Field> {
  using OpRewritePattern<Field>::OpRewritePattern;

  LogicalResult matchAndRewrite(Field op, PatternRewriter &rewriter) const override {
    if (auto coordinates = geometryNumbers(op.getInput()))
      return replaceFloatLiteral(rewriter, op, llvm::APFloat((*coordinates)[op.getValue() == "z" ? 2 : op.getValue() == "y" ? 1 : 0]));
    return failure();
  }
};

struct FoldRotationTrackField : OpRewritePattern<RotationTrack3DFieldOp> {
  using OpRewritePattern::OpRewritePattern;

  LogicalResult matchAndRewrite(RotationTrack3DFieldOp op,
                               PatternRewriter &rewriter) const override {
    auto literal = op.getInput().getDefiningOp<LiteralOp>();
    if (!literal)
      return failure();
    auto keys = parseRotationTrackLiteral(literal.getValue());
    if (!keys)
      return failure();
    if (op.getValue() == "count")
      replaceLiteral(rewriter, op, std::to_string(keys->size() / 5));
    else if (op.getValue() == "valid")
      replaceLiteral(rewriter, op, keys->empty() ? "false" : "true");
    else
      return replaceFloatLiteral(rewriter, op,
          llvm::APFloat(keys->empty() ? 0.0 : (*keys)[keys->size() - 5]));
    return success();
  }
};

struct FoldWalkResultField : OpRewritePattern<WalkResult3DFieldOp> {
  using OpRewritePattern::OpRewritePattern;

  LogicalResult matchAndRewrite(WalkResult3DFieldOp op,
                                PatternRewriter &rewriter) const override {
    bool position = op.getValue() == "position";
    if (auto result = op.getInput().getDefiningOp<WalkResult3DOp>()) {
      if (op.getValue() == "crossings") {
        if (!staticGeometryArgument(result.getPosition()))
          return failure();
        rewriter.replaceOp(op, result.getCrossings());
        return success();
      }
      auto crossings = result.getCrossings().getDefiningOp<Hit3DArrayOp>();
      if (!crossings || !crossings.getItems().empty())
        return failure();
      if (position)
        rewriter.replaceOp(op, result.getPosition());
      else if (!staticGeometryArgument(result.getPosition()))
        return failure();
      else if (op.getValue() == "contacts")
        rewriter.replaceOp(op, result.getCrossings());
      else if (op.getValue() == "support")
        replaceLiteral(rewriter, op, "");
      else
        replaceLiteral(rewriter, op, "false");
      return success();
    }
    if (!position || !op.getInput().hasOneUse())
      return failure();
    auto local = op.getInput().getDefiningOp<LocalOp>();
    Value input = local ? local.getInput() : op.getInput();
    auto query = input.getDefiningOp<GeometryFunctionOp>();
    if (!query ||
        (query.getValue() != "capsule-walk-result-3d" &&
         query.getValue() != "capsule-walk-with-contacts-3d") ||
        !input.hasOneUse())
      return failure();
    // Keep the original model read placement and any explicit local evaluation.
    OpBuilder::InsertionGuard guard(rewriter);
    auto type = op.getResult().getType();
    rewriter.setInsertionPoint(query);
    Value endpoint = rewriter.create<GeometryFunctionOp>(
        query.getLoc(), type, query.getInputs(), "capsule-walk-3d").getResult();
    if (local) {
      rewriter.setInsertionPoint(local);
      endpoint = rewriter.create<LocalOp>(
          local.getLoc(), type, endpoint, local.getNameAttr()).getResult();
    }
    rewriter.replaceOp(op, endpoint);
    if (local)
      rewriter.eraseOp(local);
    rewriter.eraseOp(query);
    return success();
  }
};
} // namespace

void populateGeometryFoldingPatterns(RewritePatternSet &patterns) {
    patterns.add<FoldGeometryFunction, FoldRotationTrackField, FoldWalkResultField,
                 FoldGeometryField<Point2DFieldOp>, FoldGeometryField<Vector2DFieldOp>,
                 FoldGeometryField<Point3DFieldOp>, FoldGeometryField<Vector3DFieldOp>>(
        patterns.getContext());
}
} // namespace xrack::dialect
