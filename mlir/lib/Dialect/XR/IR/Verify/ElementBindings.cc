#include "Controls.h"
#include "Element.h"
#include "mlir/IR/Builders.h"
#include "mlir/IR/OpImplementation.h"
#include "xrack/Dialect/XR/IR/XrackDialect.h"
#include "llvm/ADT/DenseSet.h"
#include "llvm/ADT/STLExtras.h"
#include "llvm/ADT/StringSet.h"
#include "llvm/ADT/StringSwitch.h"
#include "llvm/ADT/Twine.h"
#include "llvm/Support/JSON.h"
#include <initializer_list>
#include <optional>
#include <utility>

namespace xrack::dialect {
using namespace ::mlir;
using namespace verification;

LogicalResult ElementVerifier::verifySpatialInput(BindOp bind) {
  Operation &child = *bind.getOperation();
  auto name = bind.getName();
  auto type = bind.getInput().getType();
  if (kind == ItemKind::Image && name == "texture-input" &&
      !isa<StringType>(type))
    return child.emitOpError("Image texture-input requires a string");
  if (kind == ItemKind::CustomRender &&
      (((name == "renderer" || name == "data" || name == "fragment-shader" ||
         name == "texture-input") &&
        !isa<StringType>(type)) ||
       (name == "revision" && !isa<IntType>(type))))
    return child.emitOpError(
        "CustomRender requires strings for renderer, data, fragment-shader and "
        "texture-input, and an integer revision");
  if (kind == ItemKind::CustomRender &&
      ((name == "texture-inputs" && !isa<StringListType>(type)) ||
       (name == "shader-uniforms" && !isa<RecordType>(type))))
    return child.emitOpError("CustomRender texture-inputs requires a string "
                             "list and shader-uniforms requires a record");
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
         name == "mesh" || name == "first" || name == "second") &&
        !isa<StringType>(type)) ||
       ((name == "position" || name == "first-anchor" ||
         name == "second-anchor") &&
        !isa<Point3DType>(type)) ||
       ((name == "size" || name == "first-rotation" ||
         name == "second-rotation") &&
        !isa<Vector3DType>(type)) ||
       (name == "orientation" && !isa<Quaternion3DType>(type)) ||
       (name == "visible" && !isa<BoolType>(type)) ||
       ((name == "mass" || name == "friction" || name == "restitution" ||
         name == "min" || name == "max") &&
        !isa<FloatType>(type))))
    return child.emitOpError("invalid declarative physics binding type");
  if (spatialVisual && name == "parent-node" &&
      (parentKind != ItemKind::Model3D || !isa<StringType>(type)))
    return child.emitOpError(
        "parent-node requires a string and a direct Model3D parent");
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
  if (kind == ItemKind::Item2D && name == "controller-input" &&
      !isa<BoolType>(type))
    return child.emitOpError("Item2D controller-input requires bool");
  if (kind == ItemKind::Item2D && name == "pickable" && !isa<BoolType>(type))
    return child.emitOpError("Item2D pickable requires bool");
  if ((kind == ItemKind::Node3D || kind == ItemKind::Model3D) &&
      (name == "collidable" || name == "trigger") && !isa<BoolType>(type))
    return child.emitOpError("collidable and trigger require bool");
  if ((kind == ItemKind::Node3D || kind == ItemKind::Model3D) &&
      name == "scene-model" && !isa<SceneModel3DType>(type))
    return child.emitOpError(
        "Node3D and Model3D scene-model require scenemodel3d");
  if (spatialVisual &&
      (((name == "lod-camera" || name == "lod-of") && !isa<StringType>(type)) ||
       (name == "lod-switch" && !isa<BoolType>(type)) ||
       (name == "lod-max-size" && !isa<LengthType>(type)) ||
       ((name == "lod-min-distance" || name == "lod-fade-distance" ||
         name == "lod-bias" || name == "camera-lod-bias") &&
        !isa<FloatType>(type))))
    return child.emitOpError("invalid spatial LOD binding type");
  if (kind == ItemKind::ReflectionProbe3D && name == "capture-sections" &&
      !isa<BoolType>(type))
    return child.emitOpError(
        "ReflectionProbe3D capture-sections requires bool");
  if (kind == ItemKind::Path3D &&
      ((name == "path-points" && !isa<RecordListType>(type)) ||
       ((name == "closed" || name == "debug-view" || name == "sweep-capped" ||
         name == "pickable" || name == "casts-shadow" ||
         name == "receives-shadow") &&
        !isa<BoolType>(type)) ||
       (name == "color" && !isa<ColorType>(type)) ||
       (name == "material" && !isa<RecordType>(type)) ||
       (name == "sweep-width" && !isa<FloatType>(type)) ||
       (name == "sweep-up" && !isa<Vector3DType>(type)) ||
       (name == "sweep-sides" && !isa<IntType>(type)) ||
       ((name == "interpolation" || name == "sweep-profile") &&
        !isa<StringType>(type))))
    return child.emitOpError("invalid Path3D binding type");
  if (kind == ItemKind::PlanarReflection3D && name == "reflection-clip-bias" &&
      !isa<FloatType>(type))
    return child.emitOpError("reflection-clip-bias requires float");
  if (kind == ItemKind::Decal3D &&
      ((name == "decal-target" && !isa<StringType>(type)) ||
       (name == "size" && !isa<Vector3DType>(type)) ||
       ((name == "normal-angle" || name == "surface-offset") &&
        !isa<FloatType>(type)) ||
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
       ((name == "size" || name == "fog-noise-offset") &&
        !isa<Vector3DType>(type)) ||
       ((name == "density" || name == "fog-height-start" ||
         name == "fog-height-end" || name == "fog-noise-amount" ||
         name == "fog-noise-scale") &&
        !isa<FloatType>(type)) ||
       (name == "color" && !isa<ColorType>(type)) ||
       (name == "fog-height-enabled" && !isa<BoolType>(type))))
    return child.emitOpError("invalid FogVolume3D binding type");

  return success();
}

LogicalResult ElementVerifier::verifySceneNodes(BindOp bind) {
  Operation &child = *bind.getOperation();
  auto name = bind.getName();
  auto type = bind.getInput().getType();
  if (kind == ItemKind::Light3D &&
      (((name == "kind" || name == "scope" || name == "shadow-filter" ||
         name == "shadow-sampling" || name == "shadow-map-precision" ||
         name == "bake-mode") &&
        !isa<StringType>(type)) ||
       ((name == "intensity" || name == "range" || name == "inner-angle" ||
         name == "outer-angle" || name == "constant-fade" ||
         name == "linear-fade" || name == "quadratic-fade" ||
         name == "shadow-strength" || name == "shadow-radius" ||
         name == "shadow-world-radius" || name == "shadow-bias" ||
         name == "shadow-map-far" || name == "shadow-split-1" ||
         name == "shadow-split-2" || name == "shadow-split-3" ||
         name == "shadow-split-balance" || name == "shadow-cascade-blend") &&
        !isa<FloatType>(type)) ||
       ((name == "shadow-map-size" || name == "shadow-cascades") &&
        !isa<IntType>(type)) ||
       ((name == "casts-shadow" || name == "shadow-lock-texels") &&
        !isa<BoolType>(type)) ||
       ((name == "color" || name == "ambient-color") && !isa<ColorType>(type))))
    return child.emitOpError("invalid Light3D lighting or shadow binding type");
  if (kind == ItemKind::Camera3D &&
      (((name == "camera-kind" || name == "camera-fov-axis" ||
         name == "camera-clip-space") &&
        !isa<StringType>(type)) ||
       ((name == "field-of-view" || name == "near-clip" || name == "far-clip" ||
         name == "orthographic-width" || name == "orthographic-height" ||
         name == "camera-left" || name == "camera-right" ||
         name == "camera-bottom" || name == "camera-top") &&
        !isa<FloatType>(type)) ||
       (name == "camera-clip-normal" && !isa<Vector3DType>(type)) ||
       ((name == "camera-reverse-depth" || name == "frustum-culling") &&
        !isa<BoolType>(type)) ||
       (name == "camera-projection" && !isa<RecordType>(type))))
    return child.emitOpError("invalid Camera3D lens binding type");
  if (kind == ItemKind::Model3D &&
      (((name == "animation-layers" || name == "animation-node-overrides" ||
         name == "skin-joints" || name == "imported-camera-overrides" ||
         name == "imported-light-overrides") &&
        !isa<RecordListType>(type)) ||
       ((name == "material-variant" || name == "instance-of" ||
         name == "instance-root") &&
        !isa<StringType>(type)) ||
       (name == "instance-template" && !isa<BoolType>(type)) ||
       ((name == "instance-data" || name == "random-instances") &&
        !isa<RecordType>(type)) ||
       ((name == "instance-shadow-bounds-min" ||
         name == "instance-shadow-bounds-max") &&
        !isa<Vector3DType>(type)) ||
       ((name == "instancing-lod-min" || name == "instancing-lod-max" ||
         name == "instancing-lod-factor") &&
        !isa<FloatType>(type)) ||
       ((name == "geometry" || name == "morph-weights") &&
        !isa<RecordType>(type)) ||
       (name == "instance-table" && !isa<InstanceTable3DType>(type)) ||
       ((name == "instance-start-index" || name == "instance-count-override") &&
        !isa<IntType>(type)) ||
       ((name == "instance-depth-sorting" ||
         name == "instance-has-transparency" || name == "animation-loop" ||
         name == "animation-to-loop") &&
        !isa<BoolType>(type)) ||
       ((name == "animation" || name == "animation-to") &&
        !isa<StringType>(type)) ||
       ((name == "animation-time" || name == "animation-to-time" ||
         name == "animation-blend") &&
        !isa<FloatType>(type))))
    return child.emitOpError(
        "invalid Model3D geometry, instancing or animation binding type");
  if (kind == ItemKind::Model3D &&
      (((name == "model-blend-mode" || name == "model-blend-order" ||
         name == "model-blend-end-node" ||
         name == "model-blend-activation-node") &&
        !isa<StringType>(type)) ||
       ((name == "model-blend-activation-speed" || name == "model-blend-time" ||
         name == "model-blend-duration" || name == "model-blend-stagger" ||
         name == "model-blend-arrival") &&
        !isa<FloatType>(type)) ||
       ((name == "model-blend-offset" || name == "model-blend-scale" ||
         name == "model-blend-velocity" || name == "model-blend-spread" ||
         name == "model-blend-gravity" || name == "model-blend-spin" ||
         name == "model-blend-axis") &&
        !isa<Vector3DType>(type)) ||
       (name == "model-blend-origin" && !isa<Point3DType>(type)) ||
       (name == "model-blend-orientation" && !isa<Quaternion3DType>(type)) ||
       (name == "model-blend-seed" && !isa<IntType>(type))))
    return child.emitOpError("invalid Model3D triangle particle binding type");
  if (kind == ItemKind::Model3D &&
      ((name == "lightmap" && !isa<ImageType>(type)) ||
       ((name == "lightmap-mode" || name == "bake-role") &&
        !isa<StringType>(type)) ||
       (name == "lightmap-size" && !isa<IntType>(type)) ||
       ((name == "lightmap-u" || name == "lightmap-v" ||
         name == "lightmap-width" || name == "lightmap-height" ||
         name == "lightmap-intensity" || name == "lightmap-texels-per-unit") &&
        !isa<FloatType>(type))))
    return child.emitOpError("invalid Model3D lightmap binding type");
  if (kind == ItemKind::Model3D &&
      (((name == "depth-bias" || name == "motion-vector-scale") &&
        !isa<FloatType>(type)) ||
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
       ((name == "gravity-scale" || name == "linear-damping" ||
         name == "angular-damping") &&
        !isa<FloatType>(type)) ||
       ((name == "linear-axis-lock" || name == "angular-axis-lock") &&
        !isa<IntType>(type))))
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
       ((name == "filter-group" || name == "filter-ignore-groups") &&
        !isa<IntType>(type)) ||
       (name == "physics-material" && !isa<RecordType>(type))))
    return child.emitOpError("invalid physics body settings binding type");
  if ((kind == ItemKind::RigidBody3D ||
       kind == ItemKind::CharacterController3D) &&
      (name == "send-contact-reports" || name == "receive-contact-reports" ||
       name == "send-trigger-reports" || name == "receive-trigger-reports") &&
      !isa<BoolType>(type))
    return child.emitOpError("physics report controls require bool values");
  if (kind == ItemKind::CharacterController3D &&
      (((name == "radius" || name == "segment-height" ||
         name == "step-height" || name == "snap-distance" ||
         name == "max-slope" || name == "push-mass" ||
         name == "wall-slide-speed" || name == "wall-jump-speed" ||
         name == "wall-jump-lock-seconds" || name == "air-jump-speed") &&
        !isa<FloatType>(type)) ||
       (name == "air-jumps" && !isa<IntType>(type)) ||
       ((name == "movement" || name == "gravity") &&
        !isa<Vector3DType>(type)) ||
       (name == "position" && !isa<Point3DType>(type)) ||
       ((name == "visible" || name == "mid-air-control" ||
         name == "inherit-platform-velocity" || name == "report-hits") &&
        !isa<BoolType>(type))))
    return child.emitOpError("invalid CharacterController3D binding type");
  if (kind == ItemKind::ParticleSystem3D &&
      (((name == "particle-emitters" || name == "particle-affectors") &&
        !isa<RecordListType>(type)) ||
       (name == "time" && !isa<FloatType>(type)) ||
       (name == "enabled" && !isa<BoolType>(type)) ||
       (name == "seed" && !isa<IntType>(type))))
    return child.emitOpError("invalid ParticleSystem3D binding type");

  return success();
}

LogicalResult ElementVerifier::verifySceneView(BindOp bind) {
  Operation &child = *bind.getOperation();
  auto name = bind.getName();
  auto type = bind.getInput().getType();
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
         name == "skybox-sky" || name == "scissor-rect" ||
         name == "render-models" || name == "scene-effect-uniforms") &&
        !isa<RecordType>(type)) ||
       ((name == "lights" || name == "reflection-probes" ||
         name == "fog-volumes" || name == "particle-emitters" ||
         name == "particle-instance-models" || name == "particle-affectors" ||
         name == "scene-effects" || name == "scene-captures" ||
         name == "section-planes") &&
        !isa<RecordListType>(type)) ||
       ((name == "selected-object" || name == "environment" ||
         name == "skybox-source" || name == "skybox-texture" ||
         name == "camera" || name == "temporal-aa-mode" ||
         name == "scene-effect" || name == "scene-color-capture" ||
         name == "scene-depth-capture" || name == "input-capture" ||
         name == "render-mode" || name == "render-format" ||
         name == "render-overrides" || name == "texture-source" ||
         name == "shadow-map-precision" || name == "material-debug" ||
         name == "oit-method" || name == "bloom-blend-mode") &&
        !isa<StringType>(type)) ||
       ((name == "shadows" || name == "imported-lights" ||
         name == "environment-skybox" || name == "frustum-culling" ||
         name == "scene-grid" || name == "scene-grid-axes" ||
         name == "depth-test" || name == "depth-prepass" ||
         name == "debug-wireframe" || name == "shadow-debug-cascades" ||
         name == "shadow-debug-light-volumes" ||
         name == "shadow-debug-casters" || name == "shadow-debug-receivers" ||
         name == "shadow-debug-intersections" ||
         name == "shadow-freeze-camera" || name == "cache-rendering" ||
         name == "multisampling" || name == "specular-aa" ||
         name == "temporal-aa" || name == "order-independent-transparency" ||
         name == "ambient-occlusion" || name == "scene-hdr" ||
         name == "scene-auto-exposure" ||
         name == "bloom" || name == "bloom-high-quality" ||
         name == "bloom-bicubic-upscale" ||
         name == "screen-space-reflections" || name == "ssr-clip-depth" ||
         name == "screen-space-global-illumination" || name == "ao-dither" ||
         name == "ray-tracing" || name == "ssgi-indirect-light-enabled" ||
         name == "ssgi-simulated-bounce-enabled" || name == "scene-dithering" ||
         name == "fxaa" || name == "lens-flare" ||
         name == "lens-flare-aspect-corrected" ||
         name == "lens-flare-apply-dirt-texture" ||
         name == "lens-flare-apply-starburst-texture" ||
         name == "fog-depth-enabled" || name == "fog-height-enabled" ||
         name == "fog-transmit-enabled" || name == "depth-of-field" ||
         name == "scene-effect-depth" || name == "scene-effect-animate" ||
         name == "texture-only" || name == "texture-mipmaps" ||
         name == "fixed-texture-size" || name == "auto-camera") &&
        !isa<BoolType>(type)) ||
       ((name == "shadow-map-size" || name == "shadow-cascades" ||
         name == "bloom-levels" || name == "bloom-level-mask" ||
         name == "lens-flare-ghost-count" || name == "lens-flare-blur-levels" ||
         name == "fxaa-search-steps" || name == "scene-lut-size" ||
         name == "texture-width" || name == "texture-height" ||
         name == "multisample-count" || name == "progressive-aa" ||
         name == "ssr-steps" || name == "ssgi-rays" || name == "ssgi-steps" ||
         name == "fog-volume-samples" || name == "ao-sample-rate" ||
         name == "fog-volume-density-samples" || name == "layer-mask" ||
         name == "scene-effect-history-revision" ||
         name == "render-extension-revision" ||
         name == "render-stats-revision" || name == "render-fps" ||
         name == "particle-budget" ||
         name == "bake-denoise-passes") &&
        !isa<IntType>(type)) ||
       (name == "physics-world" && !isa<PhysicsWorld3DType>(type)) ||
       ((name == "physics-debug" || name == "collision-debug") &&
        !isa<BoolType>(type)) ||
       (name == "physics-debug-body" && !isa<IntType>(type)) ||
       ((name == "scene-lut" || name == "lens-flare-color-map" ||
         name == "lens-flare-dirt-map" || name == "lens-flare-starburst-map") &&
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
         name == "scene-exposure-max" || name == "scene-exposure-min" ||
         name == "scene-exposure-rate" || name == "scene-exposure-target" ||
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
         name == "ssgi-simulated-bounce-factor" || name == "ssgi-radius" ||
         name == "ssgi-thickness" || name == "ssgi-scale" ||
         name == "scene-white-point" || name == "scene-brightness" ||
         name == "scene-contrast" || name == "scene-saturation" ||
         name == "scene-lut-strength" || name == "scene-effect-strength" ||
         name == "scene-vignette-strength" || name == "scene-vignette-radius" ||
         name == "scene-sharpness" || name == "fog-near" || name == "fog-far" ||
         name == "fog-density" || name == "fog-depth-curve" ||
         name == "fog-height-start" || name == "fog-height-end" ||
         name == "fog-height-curve" || name == "fog-transmit-curve" ||
         name == "fog-volume-scattering" || name == "fog-volume-anisotropy" ||
         name == "particle-time" || name == "ao-strength" ||
         name == "ao-distance" || name == "ao-bias" ||
         name == "bloom-strength" || name == "ao-softness" ||
         name == "bloom-threshold" || name == "bloom-soft-knee" ||
         name == "bloom-bleed" || name == "bloom-hdr-scale" ||
         name == "bloom-hdr-max" || name == "lens-flare-strength" ||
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

  return success();
}

LogicalResult ElementVerifier::verifyEditors(BindOp bind) {
  Operation &child = *bind.getOperation();
  auto name = bind.getName();
  auto type = bind.getInput().getType();
  if (name == "highlighted" && (!ownerOp.getDelegate() || !isa<BoolType>(type)))
    return child.emitOpError(
        "highlighted requires a boolean on an item delegate");
  if (virtualDelegate && kind == ItemKind::RadioButton && name == "checked")
    return child.emitOpError(
        "virtual RadioDelegate checked state follows current-index");
  bool singleLine = kind == ItemKind::TextInput || kind == ItemKind::LineEdit;
  if ((kind == ItemKind::RadioButton || pushButton) &&
      (name == "group" || (name == "value" && !isa<StringType>(type))))
    return child.emitOpError(
        "requires a ButtonGroup reference or a string option value");
  if (pushButton && (attachedRadio || hasCheckRefs) && name == "checkable") {
    auto literal = bind.getInput().getDefiningOp<LiteralOp>();
    if (!literal || literal.getValue() != "true")
      return child.emitOpError("ButtonGroup members are checkable");
  }
  if (pushButton && attachedRadio && name == "checked")
    return child.emitOpError(
        "bind the exclusive ButtonGroup selection instead of checked");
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
    return child.emitOpError(
        "context-menu-enabled requires a boolean on a text editor");
  if (name == "focus-on-tab-navigation" &&
      (!focusTargetKind(kind) || kind == ItemKind::Loader || !isa<BoolType>(type)))
    return child.emitOpError("focus-on-tab-navigation requires a boolean on a focusable control");
  if (((name == "has-focus" || name == "visual-focus") && focusTargetKind(kind)) ||
      (name == "input-method-composing" && isTextEditor(kind)) ||
      (name == "focus-within" && kind == ItemKind::FocusScope))
    return child.emitOpError("focus state is read-only");
  if (kind == ItemKind::Area2D &&
      (name == "overlap-count" || name == "overlap-handles" ||
       name == "overlap-tags"))
    return child.emitOpError("Area2D occupancy is read-only");
  if (kind == ItemKind::Trigger3D &&
      (name == "overlap-count" || name == "overlap-handles"))
    return child.emitOpError("Trigger3D occupancy is read-only");
  if (kind == ItemKind::Area2D &&
      (((name == "monitoring" || name == "monitorable" || name == "enabled") &&
        !isa<BoolType>(type)) ||
       ((name == "collision-layer" || name == "collision-mask" ||
         name == "area-sweep-epoch") &&
        !isa<IntType>(type)) ||
       ((name == "area-tag" || name == "area-shape") &&
        !isa<StringType>(type))))
    return child.emitOpError("incorrect Area2D property type");
  if (name == "pressed" && isPushButton(kind))
    return child.emitOpError("button pressed state is read-only");
  if (isWindow(kind) &&
      (windowStatusProperty(name) || windowGeometryLength(name) ||
       name == "keyboard-visible"))
    return child.emitOpError("native window state is read-only");
  if (kind == ItemKind::FocusScope &&
      (name == "enabled" || name == "focus-on-click" ||
       name == "restore-focus" ||
       name == "game-enabled" || name == "game-key-capture") &&
      !isa<BoolType>(type))
    return child.emitOpError("FocusScope policy requires a boolean");
  if (kind == ItemKind::FocusScope && name == "game-actions" &&
      !isa<RecordListType>(type))
    return child.emitOpError(
        "FocusScope game-actions requires a list of key records");
  if (name == "focus-on-click" && isPushButton(kind) && !isa<BoolType>(type))
    return child.emitOpError("button focus-on-click requires a boolean");
  if (((name == "auto-repeat" && kind != ItemKind::Shortcut) ||
       name == "auto-repeat-delay" || name == "auto-repeat-interval") &&
      (!isPushButton(kind) ||
       (name == "auto-repeat" ? !isa<BoolType>(type) : !isa<IntType>(type))))
    return child.emitOpError("auto-repeat requires a boolean and repeat timing "
                             "requires integer milliseconds on a push button");
  if (kind == ItemKind::FocusScope && name == "initial-focus")
    return child.emitOpError(
        "initial-focus requires an xr.focus_target reference");
  if ((kind == ItemKind::DragArea &&
       (((name == "data" || name == "drag-key") && !isa<StringType>(type)) ||
        ((name == "enabled" || name == "allow-copy" || name == "allow-move" ||
          name == "allow-link") &&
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
    return child.emitOpError(
        "touch-drag-delay requires integer milliseconds on a DragArea");
  if (name == "drag-auto-scroll" &&
      (!isSelectionList(kind) || !isa<BoolType>(type)))
    return child.emitOpError(
        "drag-auto-scroll requires a boolean on a list or grid");
  if ((name == "color-scheme" &&
       (!isWindow(kind) || !isa<ColorSchemeType>(type))) ||
      (name == "accent-color" && (!isWindow(kind) || !isa<ColorType>(type))))
    return child.emitOpError("incorrect window palette property or type");
  if ((name == "no-frame" && (!isWindow(kind) || !isa<BoolType>(type))) ||
      (isWindow(kind) && name == "resizable" && !isa<BoolType>(type)) ||
      (name == "resize-border-width" &&
       (!isWindow(kind) || !isa<LengthType>(type))) ||
      (kind == ItemKind::WindowMoveArea && name == "enabled" &&
       !isa<BoolType>(type)))
    return child.emitOpError("incorrect window chrome property or type");
  if (name == "default-font" || name == "default-font-family" ||
      name == "default-font-size" || name == "default-font-weight" ||
      name == "default-font-italic") {
    if (!isWindow(kind) || (name == "default-font" && !isa<FontType>(type)) ||
        (name == "default-font-family" && !isa<StringType>(type)) ||
        (name == "default-font-size" && !isa<LengthType>(type)) ||
        (name == "default-font-weight" && !isa<IntType>(type)) ||
        (name == "default-font-italic" && !isa<BoolType>(type)))
      return child.emitOpError("incorrect window font property or type");
  }
  if ((name == "font" && kind != ItemKind::FontPickerPopup) ||
      name == "font-family" || name == "font-italic" || name == "font-weight" ||
      name == "font-size") {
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
    return child.emitOpError(
        "input-purpose requires an InputPurpose on a single-line text editor");
  if (name == "return-key" && (!textEntry || !isa<ReturnKeyType>(type)))
    return child.emitOpError(
        "return-key requires a return key on a single-line text editor");
  if (name == "keyboard-capitalization" &&
      (!isTextEditor(kind) || !isa<KeyboardCapitalizationType>(type)))
    return child.emitOpError("keyboard-capitalization requires a "
                             "KeyboardCapitalization on a text editor");
  if ((name == "auto-correct" || name == "spell-check") &&
      (!isTextEditor(kind) || !isa<BoolType>(type)))
    return child.emitOpError(
        "auto-correct and spell-check require booleans on a text editor");
  if (name == "keyboard-navigation" &&
      (!isTextEditor(kind) || !isa<BoolType>(type)))
    return child.emitOpError(
        "keyboard-navigation requires a boolean on a text editor");
  if ((name == "input-type" && (!textEntry || !isa<InputModeType>(type))) ||
      (name == "password-visible" && (!singleLine || !isa<BoolType>(type))) ||
      (name == "password-character" &&
       (!textEntry || !isa<StringType>(type))) ||
      (name == "password-mask-delay" && (!textEntry || !isa<IntType>(type))))
    return child.emitOpError("incorrect password input property or type");
  if (name == "input-mask" && (!textEntry || !isa<StringType>(type)))
    return child.emitOpError(
        "input-mask requires a string on a single-line text editor");
  if (name == "overwrite-mode" && (!isTextEditor(kind) || !isa<BoolType>(type)))
    return child.emitOpError(
        "overwrite-mode requires a boolean on a text editor");
  if (name == "selectable" &&
      (kind != ItemKind::StyledText || !isa<BoolType>(type)))
    return child.emitOpError("selectable requires a boolean on StyledText");
  if (name == "persistent-selection" &&
      (!(isTextEditor(kind) || kind == ItemKind::StyledText) ||
       !isa<BoolType>(type)))
    return child.emitOpError(
        "persistent-selection requires a boolean on a text editor");
  if (name == "document-revision" &&
      (!(isTextEditor(kind) || kind == ItemKind::StyledText) ||
       !isa<IntType>(type)))
    return child.emitOpError(
        "document-revision requires an integer on a text editor or StyledText");
  if (name == "mouse-selection-mode" &&
      (!(isTextEditor(kind) || kind == ItemKind::StyledText) ||
       !isa<MouseSelectionModeType>(type)))
    return child.emitOpError("mouse-selection-mode requires a "
                             "MouseSelectionMode value on a text editor");
  const bool textSubmission =
      textEntry || kind == ItemKind::TextEdit || kind == ItemKind::TextArea;
  if (name == "input-pattern" && (!textSubmission || !isa<StringType>(type)))
    return child.emitOpError(
        "input-pattern requires a string on a text editor");
  if ((name == "minimum-length" || name == "maximum-length") &&
      (!textSubmission || !isa<IntType>(type)))
    return child.emitOpError()
           << name << " requires an integer on a text editor";
  if (name == "submit-when" && (!textSubmission || !isa<BoolType>(type)))
    return child.emitOpError("submit-when requires a boolean on a text editor");
  if ((name == "minimum-value" || name == "maximum-value") &&
      (!textEntry || !isa<FloatType>(type)))
    return child.emitOpError()
           << name << " requires a float on a single-line text editor";
  if (textEntry && name == "decimals" && !isa<IntType>(type))
    return child.emitOpError("decimals requires an integer");
  if (textSubmission &&
      (name == "acceptable-input" || name == "input-validity"))
    return child.emitOpError() << name << " is read-only";
  if (kind == ItemKind::ComboBox &&
      (name == "popup-open" || name == "highlighted-index"))
    return child.emitOpError("ComboBox popup state is read-only");
  if (isTextSelectionProperty(kind, name) || isTextCommandProperty(kind, name))
    return child.emitOpError("text editor state is read-only");
  if (name == "decimal-separator" &&
      ((!textEntry && kind != ItemKind::DoubleSpinBox) ||
       !isa<StringType>(type)))
    return child.emitOpError(
        "decimal-separator requires a string on a decimal editor");

  return success();
}
} // namespace xrack::dialect
