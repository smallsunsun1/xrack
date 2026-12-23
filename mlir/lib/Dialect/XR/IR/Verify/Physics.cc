#include "Controls.h"
#include "mlir/IR/Builders.h"
#include "mlir/IR/OpImplementation.h"
#include "xrack/Dialect/XR/IR/XrackDialect.h"
#include "llvm/ADT/STLExtras.h"
#include "llvm/ADT/SmallVector.h"
#include "llvm/ADT/StringSwitch.h"

namespace xrack::dialect {
using namespace ::mlir;
using namespace verification;

bool verification::physicsUsesShapeList(llvm::StringRef operation) {
  return operation == "add-body" || operation == "add-kinematic-body" ||
         operation == "add-trigger" || operation == "shape-cast" ||
         operation == "shape-cast-all" || operation == "shape-overlap";
}

bool verification::physicsSyncsJoints(llvm::StringRef operation) {
  return operation == "sync-scene" || operation == "sync-owned-scene";
}

bool verification::physicsSyncsBodies(llvm::StringRef operation) {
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
                     "set-linear-velocity", "set-angular-velocity", "reset-body", "drive-bodies", "restore-motion",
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
        getValue() == "set-force-fields" || getValue() == "drive-bodies" ||
        getValue() == "restore-motion" ||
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
  } else if (operation == "drive-bodies") {
    if (getInputs().size() != 2 || !isa<RecordListType>(getInputs()[1].getType()))
      return emitOpError("expected a rigid body drive record list");
    expected = {world, getInputs()[1].getType()};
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
             operation == "is-dynamic" || operation == "is-character" ||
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
  if (auto attr = (*this)->getAttr("xr.count_limit")) {
    auto limit = dyn_cast<IntegerAttr>(attr);
    if (!limit || !limit.getType().isSignlessInteger(64) || limit.getInt() <= 0 ||
        !isSpatialListQuery(operation))
      return emitOpError("xr.count_limit requires a positive i64 on a spatial list query");
    result = integer;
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
} // namespace xrack::dialect
