//! Scene geometry, transforms, ray queries and Canvas utilities.
use super::*;

const XY: &[Parameter] = &[
    Parameter::with_type("x: length", &Type::Length),
    Parameter::with_type("y: length", &Type::Length),
];
const TRANSFORM: Parameter = Parameter::with_type("transform: transform2d", &Type::Transform2D);
const TRANSFORM_3D: Parameter = Parameter::with_type("transform: transform3d", &Type::Transform3D);
const TRANSFORM_3D_FALLBACK: Parameter =
    Parameter::with_type("fallback: transform3d", &Type::Transform3D);
const POINT: Parameter = Parameter::with_type("point: point2d", &Type::Point2D);
const VECTOR: Parameter = Parameter::with_type("vector: vector2d", &Type::Vector2D);

const fn geometry(
    kind: GeometryFunction,
    parameters: &'static [Parameter],
    documentation: &'static str,
) -> Function {
    let (namespace, member, result) = match kind {
        GeometryFunction::SpawnApply => ("WorldRuntime", "spawn", "PoolUpdate"),
        GeometryFunction::SpawnInspect => ("WorldRuntime", "inspect-pool", "PoolRead"),
        GeometryFunction::SpawnBodies => ("WorldRuntime", "bodies", "BodyUpdate"),
        GeometryFunction::SpawnSensors => ("WorldRuntime", "sensors", "SensorUpdate"),
        GeometryFunction::WorldApply => ("WorldRuntime", "apply", "WorldFrame"),
        GeometryFunction::WorldQuery => ("WorldRuntime", "query", "WorldFrame"),
        GeometryFunction::WorldEncode => ("WorldRuntime", "encode", "[string]"),
        GeometryFunction::WorldDecode => ("WorldRuntime", "decode", "WorldSnapshot"),
        GeometryFunction::BundleEncode => ("WorldRuntime", "pack", "[string]"),
        GeometryFunction::BundleDecode => ("WorldRuntime", "unpack", "SavePayload"),
        GeometryFunction::Prepare3D => ("Scene3D", "prepare", "scenemodel3d"),
        GeometryFunction::Combine3D => ("Scene3D", "combine", "scenemodel3d"),
        GeometryFunction::NodeReference3D => ("Scene3D", "node-reference", "string"),
        GeometryFunction::ResolveNode3D => ("Scene3D", "resolve-node", "int"),
        GeometryFunction::ResolveSurfaceAnchor3D => {
            ("Scene3D", "resolve-surface-anchor", "surfaceanchor3d")
        }
        GeometryFunction::Fragment3D => ("Scene3D", "fragment", "scenemodel3d"),
        GeometryFunction::Mount3D => ("Scene3D", "mount", "scenemodel3d"),
        GeometryFunction::Attach3D => ("Scene3D", "attach", "scenemodel3d"),
        GeometryFunction::Repeat3D => ("Scene3D", "repeat", "scenemodel3d"),
        GeometryFunction::RepeatRows3D => ("Scene3D", "repeat-rows", "scenemodel3d"),
        GeometryFunction::Bounds3D => ("Scene3D", "bounds", "bounds3d"),
        GeometryFunction::PlaneHit3D => ("Scene3D", "plane-hit", "hit3d"),
        GeometryFunction::SubtreeBounds3D => ("Scene3D", "subtree-bounds", "bounds3d"),
        GeometryFunction::GeometryStatus3D => ("Scene3D", "geometry-status", "string"),
        GeometryFunction::GeometryError3D => ("Scene3D", "geometry-error", "string"),
        GeometryFunction::MeshNode3D => ("Scene3D", "mesh-node", "meshnode3d"),
        GeometryFunction::SceneNode3D => ("Scene3D", "scene-node", "meshnode3d"),
        GeometryFunction::MeshNodeIndices3D => ("Scene3D", "mesh-node-indices", "[int]"),
        GeometryFunction::GridIndices3D => ("Scene3D", "grid-indices", "[int]"),
        GeometryFunction::MeshMaterial3D => ("Scene3D", "mesh-material", "meshmaterial3d"),
        GeometryFunction::MaterialMapNames3D => ("Scene3D", "material-maps", "[string]"),
        GeometryFunction::MaterialMap3D => ("Scene3D", "material-map", "texturedata2d"),
        GeometryFunction::MaterialWithMap3D => ("Scene3D", "with-material-map", "meshmaterial3d"),
        GeometryFunction::MaterialWithoutMap3D => {
            ("Scene3D", "without-material-map", "meshmaterial3d")
        }
        GeometryFunction::CreateMaterial3D => ("Scene3D", "material", "meshmaterial3d"),
        GeometryFunction::MaterialWithProperties3D => {
            ("Scene3D", "with-material", "meshmaterial3d")
        }
        GeometryFunction::MeshMaterialSlots3D => ("Scene3D", "mesh-material-slots", "[string]"),
        GeometryFunction::MeshTextureSelectors3D => ("Scene3D", "mesh-textures", "[string]"),
        GeometryFunction::MeshTexture3D => ("Scene3D", "mesh-texture", "texturedata2d"),
        GeometryFunction::MeshMaterialVariants3D => {
            ("Scene3D", "mesh-material-variants", "[string]")
        }
        GeometryFunction::MeshAnimationClips3D => ("Scene3D", "mesh-animation-clips", "[string]"),
        GeometryFunction::MeshAnimationDuration3D => {
            ("Scene3D", "mesh-animation-duration", "float")
        }
        GeometryFunction::MeshAnimationNode3D => ("Scene3D", "mesh-animation-node", "meshnode3d"),
        GeometryFunction::VolumeRgba8 => ("TextureData3D", "rgba8", "texturedata3d"),
        GeometryFunction::TextureRgba8 => ("TextureData2D", "rgba8", "texturedata2d"),
        GeometryFunction::TileCell => ("Tiles2D", "cell", "int"),
        GeometryFunction::TileCellIndex => ("Tiles2D", "cell-index", "int"),
        GeometryFunction::TileVisibilityPath => ("Tiles2D", "visibility-path", "string"),
        GeometryFunction::TileVisibleCells => ("Tiles2D", "visible-cells", "[int]"),
        GeometryFunction::TileLineOfSight => ("Tiles2D", "line-of-sight", "bool"),
        GeometryFunction::TileFogTexture => ("Tiles2D", "fog-texture", "texturedata2d"),
        GeometryFunction::TileFindPath => ("Tiles2D", "find-path", "[int]"),
        GeometryFunction::TileFindLinkedPath => ("Tiles2D", "find-linked-path", "[int]"),
        GeometryFunction::TileCheckStageRoute => ("Tiles2D", "check-stage-route", "int"),
        GeometryFunction::TileFindStageRoute => ("Tiles2D", "find-stage-route", "[int]"),
        GeometryFunction::TileFlowField => ("Tiles2D", "flow-field", "[int]"),
        GeometryFunction::TilePlanTraffic => ("Tiles2D", "plan-traffic", "[int]"),
        GeometryFunction::TileReachCosts => ("Tiles2D", "reach-costs", "[int]"),
        GeometryFunction::FindNavigationPath3D => ("Navigation3D", "find-path", "[int]"),
        GeometryFunction::PlanNavigationTraffic3D => ("Navigation3D", "plan-traffic", "[int]"),
        GeometryFunction::NearestReachableWaypoint3D => {
            ("Navigation3D", "nearest-reachable", "int")
        }
        GeometryFunction::TileMoveBox => ("Tiles2D", "move-box", "point2d"),
        GeometryFunction::TileContactCell => ("Tiles2D", "contact-cell", "int"),
        GeometryFunction::TileBoxClear => ("Tiles2D", "box-clear", "bool"),
        GeometryFunction::TexturePixel => ("TextureData2D", "pixel", "color"),
        GeometryFunction::TextureRgbaBytes => ("TextureData2D", "rgba-bytes", "[int]"),
        GeometryFunction::PrepareInstanceTable3D => {
            ("Scene3D", "instance-table", "instancetable3d")
        }
        GeometryFunction::RandomInstanceTable3D => {
            ("Scene3D", "random-instance-table", "instancetable3d")
        }
        GeometryFunction::SliceInstanceTable3D => {
            ("Scene3D", "slice-instance-table", "instancetable3d")
        }
        GeometryFunction::TableInstance3D => ("Scene3D", "table-instance", "instance3d"),
        GeometryFunction::Point => ("Point2D", "new", "point2d"),
        GeometryFunction::Point3D => ("Point3D", "new", "point3d"),
        GeometryFunction::Vector3D => ("Vector3D", "new", "vector3d"),
        GeometryFunction::VectorDot3D => ("Vector3D", "dot", "float"),
        GeometryFunction::VectorCross3D => ("Vector3D", "cross", "vector3d"),
        GeometryFunction::VectorAngle3D => ("Vector3D", "angle-between", "float"),
        GeometryFunction::VectorNormalized3D => ("Vector3D", "normalized", "vector3d"),
        GeometryFunction::QuaternionIdentity => ("Quaternion3D", "identity", "quaternion3d"),
        GeometryFunction::QuaternionNew => ("Quaternion3D", "new", "quaternion3d"),
        GeometryFunction::QuaternionAxisAngle => {
            ("Quaternion3D", "from-axis-angle", "quaternion3d")
        }
        GeometryFunction::QuaternionEuler => ("Quaternion3D", "from-euler", "quaternion3d"),
        GeometryFunction::QuaternionLookRotation => {
            ("Quaternion3D", "look-rotation", "quaternion3d")
        }
        GeometryFunction::QuaternionLookAt => ("Quaternion3D", "look-at", "quaternion3d"),
        GeometryFunction::QuaternionCompose => ("Quaternion3D", "compose", "quaternion3d"),
        GeometryFunction::QuaternionInverse => ("Quaternion3D", "inverse", "quaternion3d"),
        GeometryFunction::QuaternionSlerp => ("Quaternion3D", "slerp", "quaternion3d"),
        GeometryFunction::QuaternionRotate => ("Quaternion3D", "rotate", "vector3d"),
        GeometryFunction::QuaternionTrack => ("Quaternion3D", "track", "rotationtrack3d"),
        GeometryFunction::QuaternionSample => ("Quaternion3D", "sample", "quaternion3d"),
        GeometryFunction::Hit3D => ("Scene3D", "hit", "hit3d"),
        GeometryFunction::HitCamera3D => ("Scene3D", "hit-camera", "hit3d"),
        GeometryFunction::RayHit3D => ("Scene3D", "ray-hit", "hit3d"),
        GeometryFunction::HitAll3D => ("Scene3D", "hit-all", "[hit3d]"),
        GeometryFunction::HitAllCamera3D => ("Scene3D", "hit-all-camera", "[hit3d]"),
        GeometryFunction::RayHitAll3D => ("Scene3D", "ray-hit-all", "[hit3d]"),
        GeometryFunction::HitRow3D => ("Scene3D", "hit-row", "hit3d"),
        GeometryFunction::HitRowCamera3D => ("Scene3D", "hit-row-camera", "hit3d"),
        GeometryFunction::RayHitRow3D => ("Scene3D", "ray-hit-row", "hit3d"),
        GeometryFunction::HitInstance3D => ("Scene3D", "hit-instance", "hit3d"),
        GeometryFunction::HitInstanceCamera3D => ("Scene3D", "hit-instance-camera", "hit3d"),
        GeometryFunction::RayHitInstance3D => ("Scene3D", "ray-hit-instance", "hit3d"),
        GeometryFunction::HitSubset3D => ("Scene3D", "hit-subset", "[hit3d]"),
        GeometryFunction::HitSubsetCamera3D => ("Scene3D", "hit-subset-camera", "[hit3d]"),
        GeometryFunction::RayHitSubset3D => ("Scene3D", "ray-hit-subset", "[hit3d]"),
        GeometryFunction::ClosestPoint3D => ("Scene3D", "closest-point", "hit3d"),
        GeometryFunction::ClosestPointOn3D => ("Scene3D", "closest-point-on", "hit3d"),
        GeometryFunction::SphereCast3D => ("Scene3D", "sphere-cast", "hit3d"),
        GeometryFunction::CapsuleCast3D => ("Scene3D", "capsule-cast", "hit3d"),
        GeometryFunction::CapsuleSupports3D => ("Scene3D", "capsule-supports", "[hit3d]"),
        GeometryFunction::SphereOverlap3D => ("Scene3D", "sphere-overlap", "[hit3d]"),
        GeometryFunction::CapsuleOverlap3D => ("Scene3D", "capsule-overlap", "[hit3d]"),
        GeometryFunction::CapsuleTriggerOverlap3D => {
            ("Scene3D", "capsule-trigger-overlap", "[hit3d]")
        }
        GeometryFunction::CapsuleTriggerCrossings3D => {
            ("Scene3D", "capsule-trigger-crossings", "[hit3d]")
        }
        GeometryFunction::CapsuleWalkResult3D => ("Scene3D", "capsule-walk-result", "walkresult3d"),
        GeometryFunction::CapsuleWalkWithContacts3D => {
            ("Scene3D", "capsule-walk-with-contacts", "walkresult3d")
        }
        GeometryFunction::SphereSlide3D => ("Scene3D", "sphere-slide", "point3d"),
        GeometryFunction::CapsuleSlide3D => ("Scene3D", "capsule-slide", "point3d"),
        GeometryFunction::SphereWalk3D => ("Scene3D", "sphere-walk", "point3d"),
        GeometryFunction::CapsuleWalk3D => ("Scene3D", "capsule-walk", "point3d"),
        GeometryFunction::Vector => ("Vector2D", "new", "vector2d"),
        GeometryFunction::MapPoint => ("Transform2D", kind.name(), "point2d"),
        GeometryFunction::Inverse2D => ("Transform2D", "inverse-or-identity", "transform2d"),
        GeometryFunction::IsInvertible2D => ("Transform2D", "is-invertible", "bool"),
        GeometryFunction::IsNonsingular2D => ("Transform2D", "is-nonsingular", "bool"),
        GeometryFunction::UnmapDirection2D => ("Transform2D", "unmap-direction", "vector2d"),
        GeometryFunction::PathContains => ("PathGeometry", "contains", "bool"),
        GeometryFunction::PathTransform => ("PathGeometry", "transform", "string"),
        GeometryFunction::CanvasGradientEmpty => ("CanvasGradient", "empty", "brush"),
        GeometryFunction::CanvasGradientStop => ("CanvasGradient", "with-stop", "brush"),
        GeometryFunction::Matrix2D => ("Transform2D", "matrix", "transform2d"),
        GeometryFunction::CanvasPutImageRegion => {
            ("CanvasPixels", "put-image-region", "texturedata2d")
        }
        GeometryFunction::CanvasReadPixels => ("CanvasPixels", "read", "texturedata2d"),
        GeometryFunction::CanvasReadViewportPixels => {
            ("CanvasPixels", "read-viewport", "texturedata2d")
        }
        GeometryFunction::CanvasDataUrl => ("CanvasPixels", "data-url", "string"),
        GeometryFunction::CanvasSave => ("CanvasPixels", "save", "bool"),
        GeometryFunction::CanvasImageData => ("CanvasPixels", "from-image", "texturedata2d"),
        GeometryFunction::CanvasImageUrl => ("CanvasPixels", "image-url", "string"),
        GeometryFunction::CanvasFrameHandle => ("CanvasFrames", "next-handle", "int"),
        GeometryFunction::CanvasFrameTimestamp => ("CanvasFrames", "timestamp-millis", "int"),
        GeometryFunction::CanvasFrameCutoff => ("CanvasFrames", "delivery-cutoff", "int"),
        GeometryFunction::CanvasPinSource => ("CanvasFrames", "pin-source", "bool"),
        GeometryFunction::CanvasSourceItemSize => ("CanvasFrames", "source-item-size", "point2d"),
        GeometryFunction::TextureTransparent => ("TextureData2D", "transparent", "texturedata2d"),
        GeometryFunction::CanvasTextWidth => ("CanvasText", "width", "length"),
        GeometryFunction::CanvasTextOutline => ("CanvasText", "outline", "string"),
        GeometryFunction::PathArc => ("PathGeometry", "arc", "string"),
        GeometryFunction::PathTangentArc => ("PathGeometry", "tangent-arc", "string"),
        GeometryFunction::PathLastPoint => ("PathGeometry", "last-point", "point2d"),
        GeometryFunction::MapVector => ("Transform2D", kind.name(), "vector2d"),
        GeometryFunction::Pick3D => ("Scene3D", "pick", "string"),
        GeometryFunction::PickCamera3D => ("Scene3D", "pick-camera", "string"),
        GeometryFunction::PickInRect3D => ("Scene3D", "pick-in-rect", "[int]"),
        GeometryFunction::PickInRectCamera3D => ("Scene3D", "pick-in-rect-camera", "[int]"),
        GeometryFunction::Project3D => ("Scene3D", "project", "projectedpoint3d"),
        GeometryFunction::ProjectCamera3D => ("Scene3D", "project-camera", "projectedpoint3d"),
        GeometryFunction::Unproject3D => ("Scene3D", "unproject", "point3d"),
        GeometryFunction::UnprojectCamera3D => ("Scene3D", "unproject-camera", "point3d"),
        GeometryFunction::MapPosition3D => ("Scene3D", "map-position", "point3d"),
        GeometryFunction::MapDirection3D => ("Scene3D", "map-direction", "vector3d"),
        GeometryFunction::MapVector3D => ("Scene3D", "map-vector", "vector3d"),
        GeometryFunction::NodePosition3D => ("Scene3D", "node-position", "point3d"),
        GeometryFunction::NodeOrientation3D => ("Scene3D", "node-orientation", "quaternion3d"),
        GeometryFunction::NodeScale3D => ("Scene3D", "node-scale", "vector3d"),
        GeometryFunction::NodeTransform3D => ("Scene3D", "node-transform", "transform3d"),
        GeometryFunction::IdentityTransform3D => ("Transform3D", "identity", "transform3d"),
        GeometryFunction::BasisTransform3D => ("Transform3D", "from-basis", "transform3d"),
        GeometryFunction::TrsTransform3D => ("Transform3D", "from-trs", "transform3d"),
        GeometryFunction::ComposeTransform3D => ("Transform3D", "then", "transform3d"),
        GeometryFunction::InverseTransform3D => ("Transform3D", "inverse", "transform3d"),
        GeometryFunction::InvertibleTransform3D => ("Transform3D", "is-invertible", "bool"),
        GeometryFunction::DeterminantTransform3D => ("Transform3D", "determinant", "float"),
        GeometryFunction::MapPointTransform3D => ("Transform3D", "map-point", "point3d"),
        GeometryFunction::MapVectorTransform3D => ("Transform3D", "map-vector", "vector3d"),
        GeometryFunction::MapNormalTransform3D => ("Transform3D", "map-normal", "vector3d"),
        GeometryFunction::PathLength3D => ("Scene3D", "path-length", "float"),
        GeometryFunction::PathPosition3D => ("Scene3D", "path-position", "point3d"),
        GeometryFunction::PathTangent3D => ("Scene3D", "path-tangent", "vector3d"),
        GeometryFunction::SceneInstance3D => ("Scene3D", "instance", "instance3d"),
        GeometryFunction::SceneInstanceCamera3D => ("Scene3D", "instance-camera", "instance3d"),
        GeometryFunction::SceneInstanceOrbit3D => ("Scene3D", "instance-orbit", "instance3d"),
        _ => ("Transform2D", kind.name(), "transform2d"),
    };
    Function {
        namespace,
        member,
        kind: FunctionKind::Geometry(kind),
        parameters,
        result: Some(result),
        documentation,
    }
}

const WORLD_POINT: Parameter = Parameter::with_type("world: point3d", &Type::Point3D);
const POINTER: Parameter = Parameter::with_type("pointer: point2d", &Type::Point2D);
const VIEWPORT: Parameter = Parameter::with_type("viewport: point2d", &Type::Point2D);
const VIEW_DEPTH: Parameter = Parameter::with_type("depth: float", &Type::Float);
const WORLD_FALLBACK: Parameter = Parameter::with_type("fallback: point3d", &Type::Point3D);
const LAYER_MASK: Parameter = Parameter::optional("layer-mask?: int", &Type::Int);
const ORBIT_VIEW: [Parameter; 4] = [
    Parameter::with_type("yaw: float", &Type::Float),
    Parameter::with_type("pitch: float", &Type::Float),
    Parameter::with_type("distance: float", &Type::Float),
    VIEWPORT,
];
const NAMED_VIEW: [Parameter; 3] = [
    Parameter::new("objects: [record] | scenemodel3d"),
    Parameter::with_type("camera: string", &Type::String),
    VIEWPORT,
];

const SCENE_PATH: [Parameter; 2] = [
    Parameter::with_type("model: scenemodel3d", &Type::SceneModel3D),
    Parameter::with_type("path: string", &Type::String),
];
const PATH_PROGRESS: Parameter = Parameter::with_type("progress: float", &Type::Float);

const SCENE_ENDPOINTS: [Parameter; 3] = [
    NAMED_VIEW[0],
    Parameter::with_type("from: string", &Type::String),
    Parameter::with_type("to: string", &Type::String),
];

const WORLD_RAY: &[Parameter] = &[
    NAMED_VIEW[0],
    Parameter::with_type("origin: point3d", &Type::Point3D),
    Parameter::with_type("direction: vector3d", &Type::Vector3D),
    Parameter::with_type("max-distance: float", &Type::Float),
    LAYER_MASK,
];
const SPHERE_RADIUS: Parameter = Parameter::with_type("radius: float", &Type::Float);
const WORLD_CLOSEST_POINT: &[Parameter] = &[WORLD_RAY[0], WORLD_RAY[1], SPHERE_RADIUS, LAYER_MASK];
const WORLD_CLOSEST_POINT_ON: &[Parameter] = &[
    WORLD_RAY[0],
    Parameter::with_type("object-id: string", &Type::String),
    WORLD_RAY[1],
    SPHERE_RADIUS,
    LAYER_MASK,
];
const WORLD_SPHERE_CAST: &[Parameter] = &[
    WORLD_RAY[0],
    WORLD_RAY[1],
    WORLD_RAY[2],
    WORLD_RAY[3],
    SPHERE_RADIUS,
    LAYER_MASK,
];
const WORLD_SPHERE_OVERLAP: &[Parameter] = &[
    WORLD_RAY[0],
    Parameter::with_type("center: point3d", &Type::Point3D),
    SPHERE_RADIUS,
    LAYER_MASK,
];
const WORLD_SPHERE_SLIDE: &[Parameter] = &[
    WORLD_RAY[0],
    WORLD_RAY[1],
    Parameter::with_type("displacement: vector3d", &Type::Vector3D),
    SPHERE_RADIUS,
    LAYER_MASK,
];
const WORLD_SPHERE_WALK: &[Parameter] = &[
    WORLD_SPHERE_SLIDE[0],
    WORLD_SPHERE_SLIDE[1],
    WORLD_SPHERE_SLIDE[2],
    SPHERE_RADIUS,
    Parameter::with_type("step-height: float", &Type::Float),
    Parameter::with_type("snap-distance: float", &Type::Float),
    Parameter::with_type("max-slope: float", &Type::Float),
    LAYER_MASK,
];
const WORLD_CAPSULE_CAST: &[Parameter] = &[
    WORLD_RAY[0],
    WORLD_RAY[1],
    WORLD_RAY[2],
    WORLD_RAY[3],
    SPHERE_RADIUS,
    Parameter::with_type("segment-height: float", &Type::Float),
    LAYER_MASK,
];
const WORLD_CAPSULE_OVERLAP: &[Parameter] = &[
    WORLD_RAY[0],
    Parameter::with_type("center: point3d", &Type::Point3D),
    SPHERE_RADIUS,
    Parameter::with_type("segment-height: float", &Type::Float),
    LAYER_MASK,
];
const WORLD_CAPSULE_SUPPORTS: &[Parameter] = &[
    WORLD_RAY[0],
    WORLD_RAY[1],
    Parameter::with_type("depth: float", &Type::Float),
    SPHERE_RADIUS,
    WORLD_CAPSULE_OVERLAP[3],
    Parameter::with_type("max-slope: float", &Type::Float),
    Parameter::with_type("limit: int", &Type::Int),
    LAYER_MASK,
];
const WORLD_TRIGGER_PATH: &[Parameter] = &[
    WORLD_RAY[0],
    Parameter::with_type("from: point3d", &Type::Point3D),
    Parameter::with_type("to: point3d", &Type::Point3D),
    SPHERE_RADIUS,
    Parameter::with_type("segment-height: float", &Type::Float),
    LAYER_MASK,
];
const WORLD_CAPSULE_SLIDE: &[Parameter] = &[
    WORLD_RAY[0],
    WORLD_RAY[1],
    Parameter::with_type("displacement: vector3d", &Type::Vector3D),
    SPHERE_RADIUS,
    Parameter::with_type("segment-height: float", &Type::Float),
    LAYER_MASK,
];
const WORLD_CAPSULE_WALK: &[Parameter] = &[
    WORLD_CAPSULE_SLIDE[0],
    WORLD_CAPSULE_SLIDE[1],
    WORLD_CAPSULE_SLIDE[2],
    SPHERE_RADIUS,
    Parameter::with_type("segment-height: float", &Type::Float),
    Parameter::with_type("step-height: float", &Type::Float),
    Parameter::with_type("snap-distance: float", &Type::Float),
    Parameter::with_type("max-slope: float", &Type::Float),
    LAYER_MASK,
];
const ORBIT_HIT: &[Parameter] = &[
    NAMED_VIEW[0],
    ORBIT_VIEW[0],
    ORBIT_VIEW[1],
    ORBIT_VIEW[2],
    VIEWPORT,
    POINTER,
    LAYER_MASK,
];
const CAMERA_HIT: &[Parameter] = &[NAMED_VIEW[0], NAMED_VIEW[1], VIEWPORT, POINTER, LAYER_MASK];
const HIT_ROW: Parameter = Parameter::with_type("row: int", &Type::Int);
const HIT_ROWS: Parameter = Parameter::with_type("rows: [int]", &Type::IntList);
const HIT_INSTANCE: &[Parameter] = &[
    Parameter::with_type("row-index: int", &Type::Int),
    Parameter::with_type("mesh-node-index: int", &Type::Int),
    Parameter::with_type("instance-index: int", &Type::Int),
];
const INSTANCE_QUERY: [Parameter; 4] = [
    NAMED_VIEW[0],
    HIT_INSTANCE[0],
    HIT_INSTANCE[1],
    HIT_INSTANCE[2],
];
const INSTANCE_CAMERA_QUERY: [Parameter; 6] = [
    NAMED_VIEW[0],
    NAMED_VIEW[1],
    VIEWPORT,
    HIT_INSTANCE[0],
    HIT_INSTANCE[1],
    HIT_INSTANCE[2],
];
const INSTANCE_ORBIT_QUERY: [Parameter; 8] = [
    NAMED_VIEW[0],
    ORBIT_VIEW[0],
    ORBIT_VIEW[1],
    ORBIT_VIEW[2],
    VIEWPORT,
    HIT_INSTANCE[0],
    HIT_INSTANCE[1],
    HIT_INSTANCE[2],
];
const fn restrict_pick<const N: usize>(
    parameters: &[Parameter],
    selectors: &[Parameter],
) -> [Parameter; N] {
    let mut result = [LAYER_MASK; N];
    let mut index = 0;
    while index + 1 < parameters.len() {
        result[index] = parameters[index];
        index += 1;
    }
    let mut selector = 0;
    while selector < selectors.len() {
        result[index] = selectors[selector];
        index += 1;
        selector += 1;
    }
    result
}
const RECT_START: Parameter = Parameter::with_type("start: point2d", &Type::Point2D);
const RECT_END: Parameter = Parameter::with_type("end: point2d", &Type::Point2D);
const ORBIT_RECT: &[Parameter] = &[
    NAMED_VIEW[0],
    ORBIT_VIEW[0],
    ORBIT_VIEW[1],
    ORBIT_VIEW[2],
    VIEWPORT,
    RECT_START,
    RECT_END,
    LAYER_MASK,
];
const CAMERA_RECT: &[Parameter] = &[
    NAMED_VIEW[0],
    NAMED_VIEW[1],
    VIEWPORT,
    RECT_START,
    RECT_END,
    LAYER_MASK,
];

pub(super) const TABLE: &[Function] = &[
    geometry(
        GeometryFunction::Point3D,
        XYZ,
        "Creates a point in 3D scene coordinates.",
    ),
    geometry(
        GeometryFunction::Vector3D,
        XYZ,
        "Creates a displacement or direction in 3D scene coordinates.",
    ),
    geometry(
        GeometryFunction::VectorDot3D,
        &[
            Parameter::with_type("left: vector3d", &Type::Vector3D),
            Parameter::with_type("right: vector3d", &Type::Vector3D),
        ],
        "Returns the dot product of two world vectors.",
    ),
    geometry(
        GeometryFunction::VectorCross3D,
        &[
            Parameter::with_type("left: vector3d", &Type::Vector3D),
            Parameter::with_type("right: vector3d", &Type::Vector3D),
        ],
        "Returns the right-handed cross product of two world vectors.",
    ),
    geometry(
        GeometryFunction::VectorNormalized3D,
        &[Parameter::with_type("vector: vector3d", &Type::Vector3D)],
        "Returns a unit vector in the given direction. Zero or non-finite input returns the zero vector.",
    ),
    geometry(
        GeometryFunction::VectorAngle3D,
        &[
            Parameter::with_type("left: vector3d", &Type::Vector3D),
            Parameter::with_type("right: vector3d", &Type::Vector3D),
        ],
        "Returns the unsigned angle in degrees from 0 to 180. Zero or non-finite input returns -1.",
    ),
    geometry(
        GeometryFunction::QuaternionIdentity,
        &[],
        "Returns the identity 3D rotation.",
    ),
    geometry(
        GeometryFunction::QuaternionNew,
        &[
            Parameter::with_type("x: float", &Type::Float),
            Parameter::with_type("y: float", &Type::Float),
            Parameter::with_type("z: float", &Type::Float),
            Parameter::with_type("w: float", &Type::Float),
        ],
        "Normalizes the (x, y, z, w) components. A zero or non-finite value returns identity.",
    ),
    geometry(
        GeometryFunction::QuaternionAxisAngle,
        &[
            Parameter::with_type("axis: vector3d", &Type::Vector3D),
            Parameter::with_type("degrees: float", &Type::Float),
        ],
        "Creates a rotation about an axis by an angle in degrees.",
    ),
    geometry(
        GeometryFunction::QuaternionEuler,
        &[Parameter::with_type("angles: vector3d", &Type::Vector3D)],
        "Creates a unit rotation using the scene Euler convention in degrees.",
    ),
    geometry(
        GeometryFunction::QuaternionLookRotation,
        &[
            Parameter::with_type("forward: vector3d", &Type::Vector3D),
            Parameter::optional("up?: vector3d", &Type::Vector3D),
        ],
        "Aim local -Z along forward and local +Y toward the projected up vector. Up defaults to +Y. A zero forward direction returns identity.",
    ),
    geometry(
        GeometryFunction::QuaternionLookAt,
        &[
            Parameter::with_type("from: point3d", &Type::Point3D),
            Parameter::with_type("target: point3d", &Type::Point3D),
            Parameter::optional("up?: vector3d", &Type::Vector3D),
        ],
        "Aim local -Z from a point toward a target. The points and up vector use the same coordinate space. Coincident points return identity.",
    ),
    geometry(
        GeometryFunction::QuaternionCompose,
        &[
            Parameter::with_type("first: quaternion3d", &Type::Quaternion3D),
            Parameter::with_type("next: quaternion3d", &Type::Quaternion3D),
        ],
        "Applies the first rotation, then the next rotation.",
    ),
    geometry(
        GeometryFunction::QuaternionInverse,
        &[Parameter::with_type(
            "rotation: quaternion3d",
            &Type::Quaternion3D,
        )],
        "Returns the inverse of a unit rotation.",
    ),
    geometry(
        GeometryFunction::QuaternionSlerp,
        &[
            Parameter::with_type("from: quaternion3d", &Type::Quaternion3D),
            Parameter::with_type("to: quaternion3d", &Type::Quaternion3D),
            Parameter::with_type("progress: float", &Type::Float),
        ],
        "Interpolates along the shortest rotational arc. Progress is clamped to [0, 1].",
    ),
    geometry(
        GeometryFunction::QuaternionRotate,
        &[
            Parameter::with_type("rotation: quaternion3d", &Type::Quaternion3D),
            Parameter::with_type("vector: vector3d", &Type::Vector3D),
        ],
        "Rotates a 3D vector using the unit quaternion.",
    ),
    geometry(
        GeometryFunction::QuaternionTrack,
        &[Parameter::new("keys: [record]")],
        "Prepares a rotation track from time (float seconds) and orientation (quaternion3d) fields. Times are finite, nonnegative and strictly increasing.",
    ),
    geometry(
        GeometryFunction::QuaternionSample,
        &[
            Parameter::with_type("track: rotationtrack3d", &Type::RotationTrack3D),
            Parameter::with_type("time: float", &Type::Float),
        ],
        "Samples the shortest arc between keys in seconds. Values outside the interval use the nearest key. An invalid track or NaN time returns identity.",
    ),
    geometry(
        GeometryFunction::MeshNode3D,
        &[
            Parameter::new("asset: meshasset3d | string"),
            Parameter::new("selector: string | int"),
        ],
        "Looks up a glTF node by its unique name, absolute path, or original numeric index. The origin and axes use the asset's initial coordinate frame. Missing or ambiguous selectors return valid false.",
    ),
    geometry(
        GeometryFunction::MeshNodeIndices3D,
        &[
            Parameter::new("asset: meshasset3d | string"),
            Parameter::optional("kind?: string", &Type::String),
        ],
        "Lists original glTF node indices in traversal order. Filter by all, mesh, camera, or light. Pass an index to Scene3D.mesh-node.",
    ),
    geometry(
        GeometryFunction::MeshMaterialSlots3D,
        &[
            Parameter::new("asset: meshasset3d | string"),
            Parameter::optional("variant?: string", &Type::String),
        ],
        "Lists material slot selectors for the selected asset layout. An empty or missing variant selector uses the original layout.",
    ),
    geometry(
        GeometryFunction::MeshMaterial3D,
        &[
            Parameter::new("asset: meshasset3d | string"),
            Parameter::with_type("slot: string", &Type::String),
            Parameter::optional("variant?: string", &Type::String),
        ],
        "Returns the source material selected by unique name, #index or #default. The optional variant selects the material layout. The returned slot can be used in material-slots. Missing or ambiguous material slots return valid false.",
    ),
    geometry(
        GeometryFunction::MeshMaterialVariants3D,
        &[Parameter::new("asset: meshasset3d | string")],
        "Lists selectable material variants in source order, using a numeric selector for a duplicate or reserved name.",
    ),
    geometry(
        GeometryFunction::MaterialMapNames3D,
        &[Parameter::with_type(
            "material: meshmaterial3d",
            &Type::MeshMaterial3D,
        )],
        "Lists texture roles present in the selected source material. Pass a role to Scene3D.material-map.",
    ),
    geometry(
        GeometryFunction::MaterialMap3D,
        &[
            Parameter::with_type("material: meshmaterial3d", &Type::MeshMaterial3D),
            Parameter::with_type("role: string", &Type::String),
        ],
        "Returns the source image, sampler and prepared UV mapping for a material role such as normal-map. Unknown or missing roles return invalid texture data.",
    ),
    geometry(
        GeometryFunction::MaterialWithMap3D,
        &[
            Parameter::with_type("material: meshmaterial3d", &Type::MeshMaterial3D),
            Parameter::with_type("role: string", &Type::String),
            Parameter::with_type("map: texturedata2d", &Type::TextureData2D),
        ],
        "Returns a material with one texture role replaced. The new texture carries its sampler and UV settings. Unknown roles and invalid textures leave the input material intact.",
    ),
    geometry(
        GeometryFunction::MaterialWithoutMap3D,
        &[
            Parameter::with_type("material: meshmaterial3d", &Type::MeshMaterial3D),
            Parameter::with_type("role: string", &Type::String),
        ],
        "Returns a material with the named texture role removed. Its other texture roles and authored factors are inherited from the input.",
    ),
    geometry(
        GeometryFunction::MeshAnimationClips3D,
        &[Parameter::new("asset: meshasset3d | string")],
        "Lists animation clip selectors in source order, using original numeric indices for missing or ambiguous names.",
    ),
    geometry(
        GeometryFunction::CreateMaterial3D,
        &[Parameter::new("properties: record")],
        "Creates a reusable PBR material from a material property record. Bind the resulting meshmaterial3d directly to a model or a named material slot.",
    ),
    geometry(
        GeometryFunction::MaterialWithProperties3D,
        &[
            Parameter::with_type("material: meshmaterial3d", &Type::MeshMaterial3D),
            Parameter::new("overrides: record"),
        ],
        "Returns a new copy of the material with the supplied fields applied. Unspecified fields inherit the source, and enabled: false returns the source material.",
    ),
    geometry(
        GeometryFunction::MeshAnimationDuration3D,
        &[
            Parameter::new("asset: meshasset3d | string"),
            Parameter::with_type("clip: string", &Type::String),
        ],
        "Returns the duration of the selected animation in seconds. Missing assets and clips return zero.",
    ),
    geometry(
        GeometryFunction::MeshAnimationNode3D,
        &[
            Parameter::new("asset: meshasset3d | string"),
            Parameter::with_type("clip: string", &Type::String),
            Parameter::with_type("time: float", &Type::Float),
            Parameter::with_type("selector: string", &Type::String),
        ],
        "Samples the node and its ancestors in one glTF clip at the specified time in seconds. Origin and axes are in asset space. Finite times clamp to the clip, and missing selectors, clips, or invalid times return valid false.",
    ),
    geometry(
        GeometryFunction::MeshTextureSelectors3D,
        &[Parameter::new("asset: meshasset3d | string")],
        "Lists texture selectors for resident glTF images in source order. Textures sharing an image retain distinct sampler settings.",
    ),
    geometry(
        GeometryFunction::MeshTexture3D,
        &[
            Parameter::new("asset: meshasset3d | string"),
            Parameter::with_type("selector: string", &Type::String),
        ],
        "Returns a shared, immutable glTF texture by unique name or original #index. Materials inherit the original sampler unless overridden. Unavailable textures return invalid data.",
    ),
    geometry(
        GeometryFunction::SceneNode3D,
        &[
            NAMED_VIEW[0],
            Parameter::with_type("object: string", &Type::String),
            Parameter::new("selector: string | int"),
        ],
        "Looks up a glTF node on a uniquely named, visible scene object. The origin and axes use the current world pose, including animation and resolved physics. Use a node name, absolute path, or original index.",
    ),
    geometry(
        GeometryFunction::Bounds3D,
        &[NAMED_VIEW[0], LAYER_MASK],
        "Returns world-space bounds for the current prepared scene pose, before camera-dependent culling or LOD. The default layer mask is 1. Empty results have valid false.",
    ),
    geometry(
        GeometryFunction::PlaneHit3D,
        &[
            Parameter::with_type("ray: viewray3d", &Type::ViewRay3D),
            Parameter::with_type("plane-point: point3d", &Type::Point3D),
            Parameter::with_type("normal: vector3d", &Type::Vector3D),
        ],
        "Intersects a view ray with a world plane within its near and far distances. Parallel rays and intersections outside the segment return an invalid hit.",
    ),
    geometry(
        GeometryFunction::SubtreeBounds3D,
        &[
            NAMED_VIEW[0],
            Parameter::with_type("target: string", &Type::String),
            LAYER_MASK,
        ],
        "Returns the posed world bounds of a scene node and its descendants, including attached branches. The target is a node ID or stable reference, and the default layer mask is 1.",
    ),
    geometry(
        GeometryFunction::GeometryStatus3D,
        &[
            Parameter::with_type("model: scenemodel3d", &Type::SceneModel3D),
            Parameter::with_type("object: string", &Type::String),
        ],
        "Reads the geometry status for a unique object ID in the prepared scene: empty, loading, ready or error.",
    ),
    geometry(
        GeometryFunction::GeometryError3D,
        &[
            Parameter::with_type("model: scenemodel3d", &Type::SceneModel3D),
            Parameter::with_type("object: string", &Type::String),
        ],
        "Returns the error for a failed text geometry request. Returns an empty string in other states.",
    ),
    geometry(
        GeometryFunction::GridIndices3D,
        &[
            Parameter::with_type("columns: int", &Type::Int),
            Parameter::with_type("vertex-count: int", &Type::Int),
        ],
        "Builds triangle indices for a row-major grid along +X and +Z, with faces pointing up. Returns an empty list for an incomplete or oversized grid.",
    ),
    geometry(
        GeometryFunction::Prepare3D,
        &[
            Parameter::new("objects: [record]"),
            Parameter::optional("world?: physicsworld3d", &Type::PhysicsWorld3D),
        ],
        "Prepares an immutable scene for views and spatial queries. An optional physics world resolves physics-body links at the current interpolated pose.",
    ),
    geometry(
        GeometryFunction::Combine3D,
        &[
            Parameter::with_type("shared: scenemodel3d", &Type::SceneModel3D),
            Parameter::with_type("local: scenemodel3d", &Type::SceneModel3D),
        ],
        "Combines two prepared scenes in shared-then-local row order. The views and spatial queries share the result, and each input keeps its own resolved hierarchy.",
    ),
    geometry(
        GeometryFunction::NodeReference3D,
        &[
            Parameter::with_type("scene: scenemodel3d", &Type::SceneModel3D),
            Parameter::with_type("row: int", &Type::Int),
        ],
        "Returns the stable reference for an authored row of a prepared scene. Use it in capture model selection to distinguish instances with the same ID. Returns an empty string if there is no stable source row.",
    ),
    geometry(
        GeometryFunction::ResolveNode3D,
        &[
            Parameter::with_type("scene: scenemodel3d", &Type::SceneModel3D),
            Parameter::with_type("reference: string", &Type::String),
        ],
        "Resolves an opaque node reference against the current snapshot. Returns -1 if the node is gone or its placement is ambiguous.",
    ),
    geometry(
        GeometryFunction::ResolveSurfaceAnchor3D,
        &[
            Parameter::with_type("model: scenemodel3d", &Type::SceneModel3D),
            Parameter::with_type("anchor: surfaceanchor3d", &Type::SurfaceAnchor3D),
        ],
        "Resolves a surface attachment in the prepared model's primary geometry without reading viewport layout.",
    ),
    Function {
        namespace: "Scene3D",
        member: "measure-path",
        kind: FunctionKind::SceneMeasurePath,
        parameters: &[
            Parameter::with_type("model: scenemodel3d", &Type::SceneModel3D),
            Parameter::new("samples: [Record]"),
        ],
        result: Some("[Record]"),
        documentation: "Resolve fixed or surface-attached measurement points in one scene snapshot. Samples require position: point3d, follow: bool, anchor: surfaceanchor3d, valid: bool, segment: float and distance: float. An unavailable point breaks the adjacent segments and the cumulative distance.",
    },
    geometry(
        GeometryFunction::Fragment3D,
        &[Parameter::new("objects: [record]")],
        "Prepares a reusable scene fragment, preserving its authored hierarchy for mounting.",
    ),
    geometry(
        GeometryFunction::Mount3D,
        &[
            Parameter::with_type("fragment: scenemodel3d", &Type::SceneModel3D),
            Parameter::with_type("key: string", &Type::String),
            Parameter::with_type("position: point3d", &Type::Point3D),
            Parameter::optional("active?: bool", &Type::Bool),
            Parameter::optional("orientation?: quaternion3d", &Type::Quaternion3D),
            Parameter::optional("scale?: vector3d", &Type::Vector3D),
        ],
        "Mounts a reusable scene in world space, including composed authored scenes. Existing subscene transforms, attachment parents, and node identities are preserved under the new instance key. The instance is empty when inactive.",
    ),
    geometry(
        GeometryFunction::Attach3D,
        &[
            Parameter::with_type("scene: scenemodel3d", &Type::SceneModel3D),
            Parameter::with_type("parent: string", &Type::String),
            Parameter::with_type("child: scenemodel3d", &Type::SceneModel3D),
            Parameter::with_type("key: string", &Type::String),
            Parameter::optional("active?: bool", &Type::Bool),
        ],
        "Places a fragment or a live Loader3D or Repeater3D scene in a visible parent node's local frame. Reordering composed parts preserves stable node references. Use distinct keys for copies of the same child scene in one output.",
    ),
    geometry(
        GeometryFunction::Repeat3D,
        &[
            Parameter::with_type("fragment: scenemodel3d", &Type::SceneModel3D),
            Parameter::with_type("keys: [string]", &Type::StringList),
            Parameter::with_type("placements: instancetable3d", &Type::InstanceTable3D),
        ],
        "Creates one copy of a reusable scene per placement and nonempty unique key. A composed scene keeps its subscenes and their hierarchies in each copy.",
    ),
    geometry(
        GeometryFunction::RepeatRows3D,
        &[
            Parameter::with_type("fragment: scenemodel3d", &Type::SceneModel3D),
            Parameter::new("rows: [record]"),
        ],
        "Places a copy of a reusable scene, including a composed scene, for each active model row. Requires position (point3d). Optional fields are scale and rotation (vector3d), orientation (quaternion3d), active (bool), and key (string). Without a key field, each row's stable identity names its copy.",
    ),
    geometry(
        GeometryFunction::VolumeRgba8,
        &[
            Parameter::with_type("width: int", &Type::Int),
            Parameter::with_type("height: int", &Type::Int),
            Parameter::with_type("depth: int", &Type::Int),
            Parameter::with_type("voxels: [int]", &Type::IntList),
        ],
        "Prepares a 3D RGBA8 texture snapshot in X, Y, Z order with X changing fastest. Supply width × height × depth × 4 bytes, at most 16 MiB, with dimensions in 1..256. Invalid data returns an invalid texture. Bind it to the data field of a shader input.",
    ),
    geometry(
        GeometryFunction::PathContains,
        &[
            Parameter::with_type("path: string", &Type::String),
            Parameter::with_type("position: point2d", &Type::Point2D),
            Parameter::with_type("even-odd: bool", &Type::Bool),
        ],
        "Tests the filled area of an SVG path in its logical coordinate space.",
    ),
    geometry(
        GeometryFunction::TextureTransparent,
        &[
            Parameter::with_type("width: int", &Type::Int),
            Parameter::with_type("height: int", &Type::Int),
        ],
        "Creates a transparent RGBA8 image. Positive width and height must result in an RGBA8 byte count that fits in a signed 32-bit integer.",
    ),
    geometry(
        GeometryFunction::CanvasFrameHandle,
        &[],
        "Allocates a process-wide Canvas animation handle during an effectful callback.",
    ),
    geometry(
        GeometryFunction::CanvasFrameTimestamp,
        &[],
        "Reads the UTC clock in milliseconds since the Unix epoch during an effectful callback.",
    ),
    geometry(
        GeometryFunction::CanvasFrameCutoff,
        &[],
        "Returns the exclusive upper handle bound for Canvas animation delivery in the current host frame.",
    ),
    geometry(
        GeometryFunction::CanvasPinSource,
        &[Parameter::new("source: CanvasSnapshotSource")],
        "Keeps the last visible viewport with a queued offscreen Canvas source during a window callback.",
    ),
    geometry(
        GeometryFunction::CanvasSourceItemSize,
        &[Parameter::new("source: CanvasSnapshotSource")],
        "Reads the item size of a Canvas snapshot source in the current window callback, falling back to the recorded size.",
    ),
    geometry(
        GeometryFunction::CanvasImageUrl,
        &[
            Parameter::with_type("directory: string", &Type::String),
            Parameter::with_type("source: string", &Type::String),
        ],
        "Resolves a Canvas image source to the URL used for loading and image status lookups.",
    ),
    geometry(
        GeometryFunction::SpawnApply,
        &[
            Parameter::new("request: PoolRequest"),
            Parameter::new("result: PoolUpdate"),
        ],
        "Apply a spawn pool command and return committed row and lifecycle changes.",
    ),
    geometry(
        GeometryFunction::SpawnInspect,
        &[
            Parameter::new("request: PoolRequest"),
            Parameter::new("result: PoolRead"),
        ],
        "Read a pose, live generation, or detached checkpoint of this component's pool.",
    ),
    geometry(
        GeometryFunction::SpawnBodies,
        &[
            Parameter::new("request: BodyRequest"),
            Parameter::new("result: BodyUpdate"),
            PHYSICS_WORLD,
        ],
        "Synchronize or sample this component's rigid bodies.",
    ),
    geometry(
        GeometryFunction::SpawnSensors,
        &[
            Parameter::new("request: SensorRequest"),
            Parameter::new("result: SensorUpdate"),
            PHYSICS_WORLD,
        ],
        "Synchronize pooled volumes or drain a simulation batch once.",
    ),
    geometry(
        GeometryFunction::WorldApply,
        &[
            Parameter::new("config: WorldConfig"),
            Parameter::new("state: WorldFrame"),
            Parameter::new("request: WorldRequest"),
            PHYSICS_WORLD,
        ],
        "Commit one validated world transition in the owning component.",
    ),
    geometry(
        GeometryFunction::WorldQuery,
        &[
            Parameter::new("state: WorldFrame"),
            Parameter::new("request: WorldRequest"),
        ],
        "Query the relative placement of two mounted parts.",
    ),
    geometry(
        GeometryFunction::WorldEncode,
        &[Parameter::new("snapshot: WorldSnapshot")],
        "Encode a detached world snapshot.",
    ),
    geometry(
        GeometryFunction::WorldDecode,
        &[
            Parameter::with_type("tokens: [string]", &Type::StringList),
            Parameter::new("empty: WorldSnapshot"),
        ],
        "Validate and decode a world snapshot.",
    ),
    geometry(
        GeometryFunction::BundleEncode,
        &[Parameter::new(
            "bundle: GameSaveBundle | InventorySavePayload | ObjectiveSavePayload",
        )],
        "Encode named save sections, inventory stacks or objective events.",
    ),
    geometry(
        GeometryFunction::BundleDecode,
        &[
            Parameter::with_type("tokens: [string]", &Type::StringList),
            Parameter::new("empty: GameSaveBundle | InventorySavePayload | ObjectiveSavePayload"),
        ],
        "Decode and validate a save payload using the supplied record layout.",
    ),
    geometry(
        GeometryFunction::CanvasImageData,
        &[Parameter::with_type("source: image", &Type::Image)],
        "Decodes the first frame of an image to straight RGBA8 pixels during a Canvas callback.",
    ),
    geometry(
        GeometryFunction::CanvasGradientEmpty,
        &[],
        "Starts a Canvas gradient. Its default colors span black to white until the first explicit stop.",
    ),
    geometry(
        GeometryFunction::CanvasGradientStop,
        &[
            Parameter::with_type("gradient: brush", &Type::Brush),
            Parameter::with_type("offset: float", &Type::Float),
            Parameter::with_type("color: color", &Type::Color),
        ],
        "Returns a gradient with the specified stop added or replaced. Offsets must lie in 0..1.",
    ),
    geometry(
        GeometryFunction::Matrix2D,
        &[
            Parameter::with_type("a: float", &Type::Float),
            Parameter::with_type("b: float", &Type::Float),
            Parameter::with_type("c: float", &Type::Float),
            Parameter::with_type("d: float", &Type::Float),
            Parameter::with_type("x: length", &Type::Length),
            Parameter::with_type("y: length", &Type::Length),
        ],
        "Constructs an affine transform that maps (u,v) to (a*u+c*v+x,b*u+d*v+y).",
    ),
    geometry(
        GeometryFunction::CanvasPutImageRegion,
        &[
            Parameter::with_type("pixels: texturedata2d", &Type::TextureData2D),
            Parameter::with_type("source-x: float", &Type::Float),
            Parameter::with_type("source-y: float", &Type::Float),
            Parameter::with_type("width: float", &Type::Float),
            Parameter::with_type("height: float", &Type::Float),
        ],
        "Prepares a pixel region for Qt Quick Canvas compositing, including padding when the replayed crop extends outside the first copy.",
    ),
    geometry(
        GeometryFunction::CanvasReadPixels,
        &[
            Parameter::new("drawing: CanvasSnapshotSource"),
            Parameter::new("sources: [CanvasSnapshotSource]"),
            Parameter::with_type("x: int", &Type::Int),
            Parameter::with_type("y: int", &Type::Int),
            Parameter::with_type("width: int", &Type::Int),
            Parameter::with_type("height: int", &Type::Int),
            Parameter::with_type("content-coordinates: bool", &Type::Bool),
        ],
        "Synchronously captures Canvas content or viewport pixels at 1x in a window callback. Two zero dimensions capture the whole viewport when content-coordinates is false.",
    ),
    geometry(
        GeometryFunction::CanvasReadViewportPixels,
        &[
            Parameter::new("drawing: CanvasSnapshotSource"),
            Parameter::new("sources: [CanvasSnapshotSource]"),
            Parameter::with_type("x: int", &Type::Int),
            Parameter::with_type("y: int", &Type::Int),
            Parameter::with_type("width: int", &Type::Int),
            Parameter::with_type("height: int", &Type::Int),
        ],
        "Synchronously captures a rectangle in viewport device pixels. Two zero dimensions capture the complete viewport.",
    ),
    geometry(
        GeometryFunction::CanvasDataUrl,
        &[
            Parameter::new("drawing: CanvasSnapshotSource"),
            Parameter::new("sources: [CanvasSnapshotSource]"),
            Parameter::with_type("mime-type: string", &Type::String),
        ],
        "Exports a Canvas viewport to a data URL in the current window callback. Empty MIME type selects PNG. Failed exports return data:,.",
    ),
    geometry(
        GeometryFunction::CanvasSave,
        &[
            Parameter::new("drawing: CanvasSnapshotSource"),
            Parameter::new("sources: [CanvasSnapshotSource]"),
            Parameter::with_type("path: string", &Type::String),
            Parameter::with_type("width: int", &Type::Int),
            Parameter::with_type("height: int", &Type::Int),
        ],
        "Synchronously saves Canvas pixels to a native file. Positive dimensions specify a crop in device pixels. Nonpositive dimensions use the default viewport capture.",
    ),
    geometry(
        GeometryFunction::CanvasTextWidth,
        &[
            Parameter::with_type("text: string", &Type::String),
            Parameter::with_type("font: font", &Type::Font),
            Parameter::optional("small-caps?: bool", &Type::Bool),
            Parameter::optional("oblique?: bool", &Type::Bool),
        ],
        "Measures the text advance in the current window's font context. Use inside a UI callback.",
    ),
    geometry(
        GeometryFunction::CanvasTextOutline,
        &[
            Parameter::with_type("text: string", &Type::String),
            Parameter::with_type("font: font", &Type::Font),
            Parameter::optional("small-caps?: bool", &Type::Bool),
            Parameter::optional("oblique?: bool", &Type::Bool),
        ],
        "Returns the vector glyph outlines at the left alphabetic baseline. Use inside a UI callback.",
    ),
    geometry(
        GeometryFunction::PathTransform,
        &[
            Parameter::with_type("path: string", &Type::String),
            Parameter::with_type("transform: transform2d", &Type::Transform2D),
            Parameter::optional("continuation?: bool", &Type::Bool),
        ],
        "Applies an affine transform to an SVG path. With continuation enabled, transforms absolute segments without adding a move to the start of the fragment.",
    ),
    geometry(
        GeometryFunction::PathArc,
        &[
            Parameter::with_type("center: point2d", &Type::Point2D),
            Parameter::with_type("radius: length", &Type::Length),
            Parameter::with_type("start: float", &Type::Float),
            Parameter::with_type("end: float", &Type::Float),
            Parameter::with_type("clockwise: bool", &Type::Bool),
            Parameter::with_type("join: bool", &Type::Bool),
        ],
        "Builds a circular SVG arc. Angles use degrees. Join connects the current point to the arc.",
    ),
    geometry(
        GeometryFunction::PathTangentArc,
        &[
            Parameter::with_type("current: point2d", &Type::Point2D),
            Parameter::with_type("corner: point2d", &Type::Point2D),
            Parameter::with_type("next: point2d", &Type::Point2D),
            Parameter::with_type("radius: length", &Type::Length),
        ],
        "Connects the current point through a corner with a circular tangent arc.",
    ),
    geometry(
        GeometryFunction::PathLastPoint,
        &[Parameter::with_type("path: string", &Type::String)],
        "Returns the current point of an SVG path. Close returns to the start of its subpath.",
    ),
    geometry(
        GeometryFunction::TextureRgbaBytes,
        &[Parameter::with_type(
            "image: texturedata2d",
            &Type::TextureData2D,
        )],
        "Creates an editable model over packed top-to-bottom straight-alpha RGBA8 bytes. Edits preserve the original texture snapshot.",
    ),
    geometry(
        GeometryFunction::TexturePixel,
        &[
            Parameter::with_type("image: texturedata2d", &Type::TextureData2D),
            Parameter::with_type("x: int", &Type::Int),
            Parameter::with_type("y: int", &Type::Int),
        ],
        "Reads a straight-alpha pixel, or transparent black outside the image.",
    ),
    geometry(
        GeometryFunction::TileCell,
        &[
            Parameter::with_type("tiles: [int]", &Type::IntList),
            Parameter::with_type("columns: int", &Type::Int),
            Parameter::with_type("column: int", &Type::Int),
            Parameter::with_type("row: int", &Type::Int),
        ],
        "Reads the zero-based tile index at a grid coordinate. Empty, missing, and out-of-map cells return −1.",
    ),
    geometry(
        GeometryFunction::TileCellIndex,
        &[
            Parameter::with_type("tiles: [int]", &Type::IntList),
            Parameter::with_type("columns: int", &Type::Int),
            Parameter::with_type("tile-width: length", &Type::Length),
            Parameter::with_type("tile-height: length", &Type::Length),
            Parameter::with_type("position: point2d", &Type::Point2D),
        ],
        "Converts map-local logical pixels to a row-major cell index, or −1 for empty or out-of-map cells.",
    ),
    geometry(
        GeometryFunction::TileVisibilityPath,
        &[
            Parameter::with_type("tiles: [int]", &Type::IntList),
            Parameter::with_type("columns: int", &Type::Int),
            Parameter::with_type("tile-width: length", &Type::Length),
            Parameter::with_type("tile-height: length", &Type::Length),
            Parameter::with_type("source: point2d", &Type::Point2D),
            Parameter::with_type("radius: length", &Type::Length),
            Parameter::with_type("blocking: [int]", &Type::IntList),
        ],
        "Build a closed SVG path for the part of a map visible from a point. Tiles in blocking cast shadows. The square query extent is clipped to the map. An opaque origin or a region exceeding 4096 cells or 128 cells on either side returns an empty path.",
    ),
    geometry(
        GeometryFunction::TileVisibleCells,
        &[
            Parameter::with_type("tiles: [int]", &Type::IntList),
            Parameter::with_type("columns: int", &Type::Int),
            Parameter::with_type("tile-width: length", &Type::Length),
            Parameter::with_type("tile-height: length", &Type::Length),
            Parameter::with_type("source: point2d", &Type::Point2D),
            Parameter::with_type("radius: length", &Type::Length),
            Parameter::with_type("blocking: [int]", &Type::IntList),
        ],
        "List cells visible within a map-local radius, in row-major order. A ray can reveal its first opaque cell. The source cell is included when valid. Query limits match visibility-path.",
    ),
    geometry(
        GeometryFunction::TileLineOfSight,
        &[
            Parameter::with_type("tiles: [int]", &Type::IntList),
            Parameter::with_type("columns: int", &Type::Int),
            Parameter::with_type("tile-width: length", &Type::Length),
            Parameter::with_type("tile-height: length", &Type::Length),
            Parameter::with_type("source: point2d", &Type::Point2D),
            Parameter::with_type("target: point2d", &Type::Point2D),
            Parameter::with_type("blocking: [int]", &Type::IntList),
        ],
        "Test the exact segment between two map-local positions. Blocking or absent cells obstruct sight, including at diagonal seams. Both endpoints must be in clear cells.",
    ),
    geometry(
        GeometryFunction::TileFogTexture,
        &[
            Parameter::with_type("states: [int]", &Type::IntList),
            Parameter::with_type("columns: int", &Type::Int),
            Parameter::with_type("hidden: color", &Type::Color),
            Parameter::with_type("remembered: color", &Type::Color),
        ],
        "Create a fog texture with one texel per cell. State 0 uses the hidden color, 1 the remembered color and 2 is clear. Missing cells use the hidden color.",
    ),
    geometry(
        GeometryFunction::TileFindPath,
        &[
            Parameter::with_type("tiles: [int]", &Type::IntList),
            Parameter::with_type("columns: int", &Type::Int),
            Parameter::with_type("start: int", &Type::Int),
            Parameter::with_type("goal: int", &Type::Int),
            Parameter::with_type("blocking: [int]", &Type::IntList),
            Parameter::optional("diagonal?: bool", &Type::Bool),
            Parameter::optional("costs?: [int]", &Type::IntList),
        ],
        "Finds a minimum-cost route between row-major cell indices, including both endpoints. Diagonal movement is optional and requires both neighboring cells to be clear. Supply one positive cost multiplier per cell to weight the cost of entering it. Empty costs use unit weights. An invalid cost grid or unreachable goal returns an empty list.",
    ),
    geometry(
        GeometryFunction::TileFindLinkedPath,
        &[
            Parameter::with_type("tiles: [int]", &Type::IntList),
            Parameter::with_type("columns: int", &Type::Int),
            Parameter::with_type("start: int", &Type::Int),
            Parameter::with_type("goal: int", &Type::Int),
            Parameter::with_type("blocking: [int]", &Type::IntList),
            Parameter::with_type("links: [int]", &Type::IntList),
            Parameter::optional("costs?: [int]", &Type::IntList),
            Parameter::optional("enter-goal?: bool", &Type::Bool),
        ],
        "Find a minimum-cost orthogonal route through forced, directed portals. Links contain one landing index per tile, or -1 for ordinary tiles. An empty links model has no portals. Each transit is encoded as entrance, -1, landing. Walking charges the entered tile and landing is free. Set enter-goal to use a goal that is itself a portal entrance. Invalid or unreachable routes return an empty list.",
    ),
    geometry(
        GeometryFunction::TileCheckStageRoute,
        &[
            Parameter::with_type("tiles: [int]", &Type::IntList),
            Parameter::with_type("columns: int", &Type::Int),
            Parameter::with_type("start: int", &Type::Int),
            Parameter::with_type("goal: int", &Type::Int),
            Parameter::with_type("links: [int]", &Type::IntList),
            Parameter::with_type("doors: [int]", &Type::IntList),
            Parameter::with_type("switches: [int]", &Type::IntList),
        ],
        "Check if a standard stage can reach the goal from its entry with all doors initially closed. Tiles use 0 for floor and 1 for wall. Links contain portal landing cells or -1 per tile. Doors lists door cell indices, and switches contains pairs of switch and door cells. Returns 1 for reachable, 0 for unreachable, -1 if the search budget is exhausted, and -2 for invalid input.",
    ),
    geometry(
        GeometryFunction::TileFindStageRoute,
        &[
            Parameter::with_type("tiles: [int]", &Type::IntList),
            Parameter::with_type("columns: int", &Type::Int),
            Parameter::with_type("start: int", &Type::Int),
            Parameter::with_type("goal: int", &Type::Int),
            Parameter::with_type("links: [int]", &Type::IntList),
            Parameter::with_type("doors: [int]", &Type::IntList),
            Parameter::with_type("switches: [int]", &Type::IntList),
        ],
        "Plan an orthogonal route that uses switches to open doors. Tiles use 0 for floor and 1 for wall. Links are portal landing indices or -1 per tile. Doors lists the currently closed door cells, and switches contains switch and door cell pairs for those doors. Each transit is written as entrance, -1, landing. Returns an empty list when no route is found within the search budget.",
    ),
    geometry(
        GeometryFunction::TileFlowField,
        &[
            Parameter::with_type("tiles: [int]", &Type::IntList),
            Parameter::with_type("columns: int", &Type::Int),
            Parameter::with_type("goals: [int]", &Type::IntList),
            Parameter::with_type("blocking: [int]", &Type::IntList),
            Parameter::optional("diagonal?: bool", &Type::Bool),
            Parameter::optional("costs?: [int]", &Type::IntList),
        ],
        "Build a shared minimum-cost next-cell field toward any walkable goal. Goals point to themselves. Blocked or unreachable cells use -1. Invalid or blocked goals are ignored. Positive costs weight entering a cell, and diagonal steps require both adjacent cells to be clear.",
    ),
    geometry(
        GeometryFunction::TilePlanTraffic,
        &[
            Parameter::with_type("tiles: [int]", &Type::IntList),
            Parameter::with_type("columns: int", &Type::Int),
            Parameter::with_type("starts: [int]", &Type::IntList),
            Parameter::with_type("goals: [int]", &Type::IntList),
            Parameter::with_type("blocking: [int]", &Type::IntList),
            Parameter::with_type("horizon: int", &Type::Int),
            Parameter::optional("budget?: int", &Type::Int),
        ],
        "Plan simultaneous grid moves and waits for up to 16 actors with distinct starts and distinct goals. Horizon is 1–64 ticks. Result starts with 1 and one row of horizon+1 cells per actor on success, 0 if no plan fits the horizon, -1 if the search budget is exhausted, or -2 for invalid input. Routes avoid shared cells and opposing edge swaps.",
    ),
    geometry(
        GeometryFunction::TileReachCosts,
        &[
            Parameter::with_type("tiles: [int]", &Type::IntList),
            Parameter::with_type("columns: int", &Type::Int),
            Parameter::with_type("start: int", &Type::Int),
            Parameter::with_type("budget: int", &Type::Int),
            Parameter::with_type("blocking: [int]", &Type::IntList),
            Parameter::optional("costs?: [int]", &Type::IntList),
            Parameter::optional("occupied?: [int]", &Type::IntList),
        ],
        "Return the cheapest orthogonal movement cost from start to each row-major cell within budget. Start costs 0, and blocked, occupied or out-of-range cells use -1. Costs are positive weights per cell, or 1 for empty costs. Occupied lists blocked cell indices. Invalid inputs or an unavailable start return an empty list.",
    ),
    geometry(
        GeometryFunction::TileMoveBox,
        &[
            Parameter::with_type("tiles: [int]", &Type::IntList),
            Parameter::with_type("columns: int", &Type::Int),
            Parameter::with_type("tile-width: length", &Type::Length),
            Parameter::with_type("tile-height: length", &Type::Length),
            Parameter::with_type("center: point2d", &Type::Point2D),
            Parameter::with_type("half-size: vector2d", &Type::Vector2D),
            Parameter::with_type("motion: vector2d", &Type::Vector2D),
            Parameter::with_type("blocking: [int]", &Type::IntList),
            Parameter::optional("one-way?: [int]", &Type::IntList),
            Parameter::optional("ignored-platform-row?: int", &Type::Int),
            Parameter::optional("rise-right?: [int]", &Type::IntList),
            Parameter::optional("rise-left?: [int]", &Type::IntList),
        ],
        "Sweeps an axis-aligned box in local tile coordinates and returns its new center. One-way tiles stop descent from above. With slope IDs supplied, the box can walk along triangle surfaces. The slope rises to the right or left in Y-down coordinates. Blocking IDs remain solid on every face.",
    ),
    geometry(
        GeometryFunction::PlanNavigationTraffic3D,
        &[
            Parameter::new("points: [record]"),
            Parameter::new("links: [record]"),
            Parameter::with_type("starts: [int]", &Type::IntList),
            Parameter::with_type("goals: [int]", &Type::IntList),
            Parameter::with_type("horizon: int", &Type::Int),
            Parameter::with_type("spacing: float", &Type::Float),
            Parameter::optional("budget?: int", &Type::Int),
        ],
        "Plan simultaneous moves for up to 16 actors on 3D links. Each wait or traversal takes one slot. Linear motion must maintain positive center spacing. Returns 1 and one row of horizon + 1 nodes per actor, 0 if unreachable, -1 on search exhaustion or -2 for invalid input.",
    ),
    geometry(
        GeometryFunction::FindNavigationPath3D,
        &[
            Parameter::new("points: [record]"),
            Parameter::new("links: [record]"),
            Parameter::with_type("start: int", &Type::Int),
            Parameter::with_type("goal: int", &Type::Int),
        ],
        "Finds a minimum-cost path through authored 3D links. Points require position: point3d. Links require from-node and to-node indices, and may set enabled, two-way and a nonnegative penalty. Returns both endpoints or an empty list.",
    ),
    geometry(
        GeometryFunction::NearestReachableWaypoint3D,
        &[
            Parameter::new("points: [record]"),
            Parameter::new("links: [record]"),
            Parameter::with_type("start: int", &Type::Int),
            Parameter::with_type("target: point3d", &Type::Point3D),
            Parameter::with_type("max-distance: float", &Type::Float),
        ],
        "Finds the closest waypoint to a world-space target that is reachable from start. Limits the projection to max-distance and returns −1 when no waypoint qualifies. Ties use the lowest waypoint index.",
    ),
    geometry(
        GeometryFunction::TileContactCell,
        &[
            Parameter::with_type("tiles: [int]", &Type::IntList),
            Parameter::with_type("columns: int", &Type::Int),
            Parameter::with_type("tile-width: length", &Type::Length),
            Parameter::with_type("tile-height: length", &Type::Length),
            Parameter::with_type("center: point2d", &Type::Point2D),
            Parameter::with_type("half-size: vector2d", &Type::Vector2D),
            Parameter::with_type("face: vector2d", &Type::Vector2D),
            Parameter::with_type("blocking: [int]", &Type::IntList),
            Parameter::optional("one-way?: [int]", &Type::IntList),
            Parameter::optional("ignored-platform-row?: int", &Type::Int),
            Parameter::optional("rise-right?: [int]", &Type::IntList),
            Parameter::optional("rise-left?: [int]", &Type::IntList),
        ],
        "Returns a cell touching the selected cardinal face, or −1. A downward face detects sloped ground and one-way top surfaces. Solid contact takes priority and the optional ignored row only affects one-way surfaces.",
    ),
    geometry(
        GeometryFunction::TileBoxClear,
        &[
            Parameter::with_type("tiles: [int]", &Type::IntList),
            Parameter::with_type("columns: int", &Type::Int),
            Parameter::with_type("tile-width: length", &Type::Length),
            Parameter::with_type("tile-height: length", &Type::Length),
            Parameter::with_type("center: point2d", &Type::Point2D),
            Parameter::with_type("half-size: vector2d", &Type::Vector2D),
            Parameter::with_type("blocking: [int]", &Type::IntList),
            Parameter::optional("rise-right?: [int]", &Type::IntList),
            Parameter::optional("rise-left?: [int]", &Type::IntList),
        ],
        "Checks a box footprint against solid tiles and slopes. Touching a face is allowed. Empty and out-of-map cells are passable.",
    ),
    geometry(
        GeometryFunction::TextureRgba8,
        &[
            Parameter::with_type("width: int", &Type::Int),
            Parameter::with_type("height: int", &Type::Int),
            Parameter::with_type("pixels: [int]", &Type::IntList),
        ],
        "Prepares top-to-bottom RGBA8 pixels as a texture snapshot. Pass exactly width × height × 4 bytes, each in 0..255, with the total byte count fitting in a signed 32-bit integer. Invalid data returns an invalid texture with width and height 0. Pixel model edits produce a new snapshot. Material maps and shader input textures support sides up to 4096.",
    ),
    geometry(
        GeometryFunction::PrepareInstanceTable3D,
        &[Parameter::new("rows: [record]")],
        "Creates an immutable instancetable3d from model rows. Fields are optional: position (point3d), scale and rotation (vector3d), color, and data-x through data-w (float). Bind the table to one or more scene model rows. Rotation uses degrees with X pitch, Y yaw and Z roll.",
    ),
    geometry(
        GeometryFunction::RandomInstanceTable3D,
        &[Parameter::new("settings: record")],
        "Creates a seeded instancetable3d from the same settings as random-instances. Count must be an int. Bounds, grid spacing, tint and custom channels are sampled by index. A disabled generator returns an unloaded table.",
    ),
    geometry(
        GeometryFunction::Hit3D,
        ORBIT_HIT,
        "Returns the nearest visible surface along the pointer ray from the orbit camera. Read valid before using object-id, world and local position, normals, distance, or UV.",
    ),
    geometry(
        GeometryFunction::HitCamera3D,
        CAMERA_HIT,
        "Returns the nearest triangle, point or line under a logical-pixel position using the named camera and its clip planes.",
    ),
    geometry(
        GeometryFunction::RayHit3D,
        WORLD_RAY,
        "Traces a world-space ray with a nonzero direction up to max-distance world units. Returns a hit3d value with valid false when the ray misses.",
    ),
    geometry(
        GeometryFunction::HitAll3D,
        ORBIT_HIT,
        "Returns front-to-back hits along the pointer ray, preserving each imported glTF instance.",
    ),
    geometry(
        GeometryFunction::HitAllCamera3D,
        CAMERA_HIT,
        "Returns front-to-back hits under a pointer using a named camera. This includes points and lines at their rendered size, distinct instances and camera clipping.",
    ),
    geometry(
        GeometryFunction::RayHitAll3D,
        WORLD_RAY,
        "Returns front-to-back hits along a world-space ray, including distinct instances behind other surfaces.",
    ),
    geometry(
        GeometryFunction::HitRow3D,
        &restrict_pick::<8>(ORBIT_HIT, &[HIT_ROW]),
        "Returns the hit on a single scene row at a local logical-pixel point using the orbit camera. Rows outside the model or excluded by picking and clip planes return a miss.",
    ),
    geometry(
        GeometryFunction::HitRowCamera3D,
        &restrict_pick::<6>(CAMERA_HIT, &[HIT_ROW]),
        "Returns the hit on a single scene row under a pointer using the named camera.",
    ),
    geometry(
        GeometryFunction::RayHitRow3D,
        &restrict_pick::<6>(WORLD_RAY, &[HIT_ROW]),
        "Traces a world ray against the selected scene row, up to the given maximum distance.",
    ),
    geometry(
        GeometryFunction::HitInstance3D,
        &restrict_pick::<10>(ORBIT_HIT, HIT_INSTANCE),
        "Picks one glTF instance under a pointer using the orbit camera. Pass row-index, mesh-node-index and instance-index from a hit3d value.",
    ),
    geometry(
        GeometryFunction::HitInstanceCamera3D,
        &restrict_pick::<8>(CAMERA_HIT, HIT_INSTANCE),
        "Picks one glTF instance under a pointer using a named camera and its clip planes. All three address indices are zero-based.",
    ),
    geometry(
        GeometryFunction::RayHitInstance3D,
        &restrict_pick::<8>(WORLD_RAY, HIT_INSTANCE),
        "Traces a world ray against the glTF instance identified by row, source node and instance indices. Other geometry is skipped.",
    ),
    geometry(
        GeometryFunction::HitSubset3D,
        &restrict_pick::<8>(ORBIT_HIT, &[HIT_ROWS]),
        "Returns front-to-back pointer hits for the selected scene rows. The rows can come from pick-in-rect.",
    ),
    geometry(
        GeometryFunction::HitSubsetCamera3D,
        &restrict_pick::<6>(CAMERA_HIT, &[HIT_ROWS]),
        "Returns front-to-back pointer hits for the selected rows using the named camera.",
    ),
    geometry(
        GeometryFunction::RayHitSubset3D,
        &restrict_pick::<6>(WORLD_RAY, &[HIT_ROWS]),
        "Returns front-to-back hits along a world ray, restricted to the selected rows.",
    ),
    geometry(
        GeometryFunction::PickInRect3D,
        ORBIT_RECT,
        "Returns the zero-based scene row indices of pickable models intersecting a logical-pixel view rectangle. Uses the orbit camera and includes obscured models.",
    ),
    geometry(
        GeometryFunction::PickInRectCamera3D,
        CAMERA_RECT,
        "Returns scene row indices selected by a logical-pixel rectangle with the named camera. Respects camera clipping, letterboxing, and the layer mask.",
    ),
    geometry(
        GeometryFunction::ClosestPoint3D,
        WORLD_CLOSEST_POINT,
        "Finds the nearest point on a pickable posed triangle within a world-space radius. Read valid before using position, distance, object-id, normals or UV.",
    ),
    geometry(
        GeometryFunction::ClosestPointOn3D,
        WORLD_CLOSEST_POINT_ON,
        "Finds the nearest surface on pickable models with the specified object ID, within a world-space radius.",
    ),
    geometry(
        GeometryFunction::SphereCast3D,
        WORLD_SPHERE_CAST,
        "Sweeps a world-space sphere along a nonzero direction and returns the first contact. Distance is center travel; position is the contact on the collider.",
    ),
    geometry(
        GeometryFunction::SphereOverlap3D,
        WORLD_SPHERE_OVERLAP,
        "Returns one contact for each authored collider overlapping a world-space sphere, in model row order.",
    ),
    geometry(
        GeometryFunction::SphereSlide3D,
        WORLD_SPHERE_SLIDE,
        "Moves a world-space sphere, clips remaining displacement against blocking contacts, and returns its new center.",
    ),
    geometry(
        GeometryFunction::SphereWalk3D,
        WORLD_SPHERE_WALK,
        "Resolves a world-space sphere while walking. Limits uphill slopes in degrees, steps when grounded, and follows nearby walkable ground.",
    ),
    geometry(
        GeometryFunction::CapsuleCast3D,
        WORLD_CAPSULE_CAST,
        "Sweeps a upright world-space capsule along a nonzero direction and returns the first contact. Distance is center travel; position is the contact on the collider.",
    ),
    geometry(
        GeometryFunction::CapsuleSupports3D,
        WORLD_CAPSULE_SUPPORTS,
        "Finds standable capsule centers below an origin, highest first, including under decks. Each hit's distance measures the downward displacement to the standing center.",
    ),
    geometry(
        GeometryFunction::CapsuleOverlap3D,
        WORLD_CAPSULE_OVERLAP,
        "Returns one contact for each authored collider overlapping a upright world-space capsule, in model row order.",
    ),
    geometry(
        GeometryFunction::CapsuleTriggerOverlap3D,
        WORLD_CAPSULE_OVERLAP,
        "Returns non-blocking trigger volumes overlapping a vertical capsule.",
    ),
    geometry(
        GeometryFunction::CapsuleTriggerCrossings3D,
        WORLD_TRIGGER_PATH,
        "Reports both entries and exits along a straight capsule movement in travel order. Use each hit's entering field to distinguish the events.",
    ),
    geometry(
        GeometryFunction::CapsuleWalkResult3D,
        WORLD_CAPSULE_WALK,
        "Resolves one capsule walk. Returns the final position, grounded state, wall and ceiling flags, and ordered trigger crossings.",
    ),
    geometry(
        GeometryFunction::CapsuleWalkWithContacts3D,
        WORLD_CAPSULE_WALK,
        "Resolves one capsule walk with ordered blocking hits in contacts and the final ground contact in support. A stationary query can identify the supporting body.",
    ),
    geometry(
        GeometryFunction::CapsuleSlide3D,
        WORLD_CAPSULE_SLIDE,
        "Moves a upright world-space capsule, clips remaining displacement against blocking contacts, and returns its new center.",
    ),
    geometry(
        GeometryFunction::CapsuleWalk3D,
        WORLD_CAPSULE_WALK,
        "Resolves a upright world-space capsule while walking. Limits uphill slopes in degrees, steps when grounded, and follows nearby walkable ground.",
    ),
    geometry(
        GeometryFunction::Project3D,
        &[
            ORBIT_VIEW[0],
            ORBIT_VIEW[1],
            ORBIT_VIEW[2],
            ORBIT_VIEW[3],
            WORLD_POINT,
        ],
        "Maps a world point into logical pixels using the orbit camera. The result has point, depth, valid, and inside fields.",
    ),
    geometry(
        GeometryFunction::ProjectCamera3D,
        &[NAMED_VIEW[0], NAMED_VIEW[1], NAMED_VIEW[2], WORLD_POINT],
        "Maps a world point into logical pixels using a named scene camera. The result has point, depth, valid, and inside fields.",
    ),
    geometry(
        GeometryFunction::Unproject3D,
        &[
            ORBIT_VIEW[0],
            ORBIT_VIEW[1],
            ORBIT_VIEW[2],
            ORBIT_VIEW[3],
            POINTER,
            VIEW_DEPTH,
            WORLD_FALLBACK,
        ],
        "Maps a logical-pixel point at a positive forward-axis depth into world space. Returns fallback for an invalid viewport, point, or depth.",
    ),
    geometry(
        GeometryFunction::UnprojectCamera3D,
        &[
            NAMED_VIEW[0],
            NAMED_VIEW[1],
            NAMED_VIEW[2],
            POINTER,
            VIEW_DEPTH,
            WORLD_FALLBACK,
        ],
        "Maps a logical-pixel point at a positive forward-axis depth into world space using a named camera. Returns fallback if the camera or input is invalid.",
    ),
    geometry(
        GeometryFunction::MapPosition3D,
        &[
            SCENE_ENDPOINTS[0],
            SCENE_ENDPOINTS[1],
            SCENE_ENDPOINTS[2],
            Parameter::with_type("position: point3d", &Type::Point3D),
            WORLD_FALLBACK,
        ],
        "Converts a position between scene node IDs, including inherited scale and pivots. An empty ID denotes world space. Invalid inputs return fallback.",
    ),
    geometry(
        GeometryFunction::MapDirection3D,
        &[
            SCENE_ENDPOINTS[0],
            SCENE_ENDPOINTS[1],
            SCENE_ENDPOINTS[2],
            Parameter::with_type("direction: vector3d", &Type::Vector3D),
            Parameter::with_type("fallback: vector3d", &Type::Vector3D),
        ],
        "Converts a direction between scene node IDs using inherited rotations and preserving length. An empty ID denotes world space. Invalid inputs return fallback.",
    ),
    geometry(
        GeometryFunction::MapVector3D,
        &[
            SCENE_ENDPOINTS[0],
            SCENE_ENDPOINTS[1],
            SCENE_ENDPOINTS[2],
            Parameter::with_type("vector: vector3d", &Type::Vector3D),
            Parameter::with_type("fallback: vector3d", &Type::Vector3D),
        ],
        "Maps a displacement through the full affine basis, including inherited nonuniform scale, reflections and shear. An empty endpoint is world space. Accepts unique node names and stable references.",
    ),
    geometry(
        GeometryFunction::NodePosition3D,
        &[
            SCENE_ENDPOINTS[0],
            Parameter::with_type("node: string", &Type::String),
            WORLD_FALLBACK,
        ],
        "Returns the world position of the node's local origin, including its pivot. Accepts a unique name or stable reference. Returns fallback if the node cannot be resolved.",
    ),
    geometry(
        GeometryFunction::NodeOrientation3D,
        &[
            SCENE_ENDPOINTS[0],
            Parameter::with_type("node: string", &Type::String),
            Parameter::with_type("fallback: quaternion3d", &Type::Quaternion3D),
        ],
        "Returns the inherited world rotation used by map-direction. Accepts a unique name or stable reference. Returns fallback if the node cannot be resolved.",
    ),
    geometry(
        GeometryFunction::NodeScale3D,
        &[
            SCENE_ENDPOINTS[0],
            Parameter::with_type("node: string", &Type::String),
            Parameter::with_type("fallback: vector3d", &Type::Vector3D),
        ],
        "Returns the lengths of the three world basis vectors. Use map-vector to retain reflection and shear. Returns fallback if the node cannot be resolved.",
    ),
    geometry(
        GeometryFunction::PathLength3D,
        &SCENE_PATH,
        "Returns the world-space length of a visible Path3D given its scene ID or stable node reference. Returns zero when the path is unavailable or degenerate.",
    ),
    geometry(
        GeometryFunction::PathPosition3D,
        &[SCENE_PATH[0], SCENE_PATH[1], PATH_PROGRESS, WORLD_FALLBACK],
        "Samples a visible Path3D in world space by normalized distance. Open paths clamp progress and closed paths wrap. Invalid inputs return fallback.",
    ),
    geometry(
        GeometryFunction::PathTangent3D,
        &[
            SCENE_PATH[0],
            SCENE_PATH[1],
            PATH_PROGRESS,
            Parameter::with_type("fallback: vector3d", &Type::Vector3D),
        ],
        "Returns the world-space unit tangent at a normalized distance along a visible Path3D. Accepts scene IDs and stable node references. Invalid inputs return fallback.",
    ),
    geometry(
        GeometryFunction::SliceInstanceTable3D,
        &[
            Parameter::with_type("table: instancetable3d", &Type::InstanceTable3D),
            Parameter::with_type("start: int", &Type::Int),
            Parameter::with_type("count: int", &Type::Int),
        ],
        "Takes a window of an instance table without copying placements. Start is a zero-based index in the input table and is clamped to its bounds. A negative count takes all remaining rows. Overlapping windows preserve source instance indices and Repeater3D delegate identities.",
    ),
    geometry(
        GeometryFunction::TableInstance3D,
        &[
            Parameter::with_type("table: instancetable3d", &Type::InstanceTable3D),
            Parameter::with_type("index: int", &Type::Int),
        ],
        "Reads a zero-based row in the current table window, keeping its original source instance-index. Returns origin, affine axes, color and data-x through data-w. An unloaded table or an index outside the table returns valid: false.",
    ),
    geometry(
        GeometryFunction::SceneInstance3D,
        &INSTANCE_QUERY,
        "Reads the resolved primary instance by the three source indices from a hit. Use -1 for a missing mesh node or instance-table index. Returns an immutable instance3d with valid, color, origin, world axes and data-x through data-w.",
    ),
    geometry(
        GeometryFunction::SceneInstanceCamera3D,
        &INSTANCE_CAMERA_QUERY,
        "Reads an instance using the LOD selected by a named camera, regardless of viewport culling. An invalid camera or address yields valid: false.",
    ),
    geometry(
        GeometryFunction::SceneInstanceOrbit3D,
        &INSTANCE_ORBIT_QUERY,
        "Reads an instance using the LOD selected by the orbit camera and viewport size.",
    ),
    geometry(
        GeometryFunction::Pick3D,
        ORBIT_HIT,
        "Uses the SceneView3D camera and local logical coordinates to return the nearest visible object ID, or an empty string. Parent transforms, pivots, and inherited visibility are shared with drawing.",
    ),
    geometry(
        GeometryFunction::PickCamera3D,
        CAMERA_HIT,
        "Picks the nearest visible object inside the named camera's clip planes. The camera ID, hierarchy and projection are the same as SceneView3D.camera.",
    ),
    geometry(
        GeometryFunction::Point,
        XY,
        "Creates a point in logical pixels.",
    ),
    geometry(
        GeometryFunction::Vector,
        XY,
        "Creates a displacement in logical pixels.",
    ),
    geometry(
        GeometryFunction::IdentityTransform3D,
        &[],
        "Returns the identity affine transform in scene units.",
    ),
    geometry(
        GeometryFunction::BasisTransform3D,
        &[
            Parameter::with_type("origin: point3d", &Type::Point3D),
            Parameter::with_type("basis-x: vector3d", &Type::Vector3D),
            Parameter::with_type("basis-y: vector3d", &Type::Vector3D),
            Parameter::with_type("basis-z: vector3d", &Type::Vector3D),
        ],
        "Constructs an affine map from the origin and three linear columns, including signed scale and shear.",
    ),
    geometry(
        GeometryFunction::TrsTransform3D,
        &[
            Parameter::with_type("position: point3d", &Type::Point3D),
            Parameter::with_type("orientation: quaternion3d", &Type::Quaternion3D),
            Parameter::with_type("scale: vector3d", &Type::Vector3D),
        ],
        "Constructs a transform that applies scale, orientation, and translation in that order.",
    ),
    geometry(
        GeometryFunction::ComposeTransform3D,
        &[
            Parameter::with_type("first: transform3d", &Type::Transform3D),
            Parameter::with_type("second: transform3d", &Type::Transform3D),
        ],
        "Applies first, then second, retaining the complete affine basis.",
    ),
    geometry(
        GeometryFunction::InverseTransform3D,
        &[TRANSFORM_3D, TRANSFORM_3D_FALLBACK],
        "Returns the inverse affine transform, or fallback if its inverse is unavailable.",
    ),
    geometry(
        GeometryFunction::InvertibleTransform3D,
        &[TRANSFORM_3D],
        "Tests whether this affine transform has a finite inverse.",
    ),
    geometry(
        GeometryFunction::DeterminantTransform3D,
        &[TRANSFORM_3D],
        "Returns the signed determinant of the linear part.",
    ),
    geometry(
        GeometryFunction::MapPointTransform3D,
        &[
            TRANSFORM_3D,
            Parameter::with_type("point: point3d", &Type::Point3D),
        ],
        "Maps a point by the affine transform.",
    ),
    geometry(
        GeometryFunction::MapVectorTransform3D,
        &[
            TRANSFORM_3D,
            Parameter::with_type("vector: vector3d", &Type::Vector3D),
        ],
        "Maps a displacement by the linear basis.",
    ),
    geometry(
        GeometryFunction::MapNormalTransform3D,
        &[
            TRANSFORM_3D,
            Parameter::with_type("normal: vector3d", &Type::Vector3D),
            Parameter::with_type("fallback: vector3d", &Type::Vector3D),
        ],
        "Maps a normal by the inverse transpose, normalizes it, and uses fallback if the result is undefined.",
    ),
    geometry(
        GeometryFunction::NodeTransform3D,
        &[
            SCENE_ENDPOINTS[0],
            Parameter::with_type("node: string", &Type::String),
            TRANSFORM_3D_FALLBACK,
        ],
        "Returns the full affine world transform of a named node or stable reference. Uses fallback when the node cannot be resolved.",
    ),
    geometry(
        GeometryFunction::Identity,
        &[],
        "Returns the identity transform.",
    ),
    geometry(
        GeometryFunction::Translation,
        XY,
        "Moves points by a logical-pixel offset.",
    ),
    geometry(
        GeometryFunction::Rotation,
        &[Parameter::with_type("degrees: float", &Type::Float)],
        "Rotates clockwise by the given angle in degrees.",
    ),
    geometry(
        GeometryFunction::Scale,
        &[
            Parameter::with_type("x: float", &Type::Float),
            Parameter::with_type("y: float", &Type::Float),
        ],
        "Scales the two axes independently.",
    ),
    geometry(
        GeometryFunction::Compose,
        &[
            Parameter::with_type("first: transform2d", &Type::Transform2D),
            Parameter::with_type("second: transform2d", &Type::Transform2D),
        ],
        "Applies the first transform and then the second.",
    ),
    geometry(
        GeometryFunction::Around,
        &[TRANSFORM, POINT],
        "Applies a transform around a point in local coordinates.",
    ),
    geometry(
        GeometryFunction::MapPoint,
        &[TRANSFORM, POINT],
        "Maps a point including translation.",
    ),
    geometry(
        GeometryFunction::Inverse2D,
        &[TRANSFORM],
        "Returns the inverse affine map, or the identity for a singular or non-finite map.",
    ),
    geometry(
        GeometryFunction::IsInvertible2D,
        &[TRANSFORM],
        "Returns whether the affine map has a finite inverse.",
    ),
    geometry(
        GeometryFunction::IsNonsingular2D,
        &[TRANSFORM],
        "Returns whether a finite affine map preserves both dimensions, even when its inverse matrix would overflow.",
    ),
    geometry(
        GeometryFunction::UnmapDirection2D,
        &[TRANSFORM, VECTOR],
        "Returns a unit local direction for a displacement, including when the local magnitude would overflow. A zero displacement stays zero.",
    ),
    geometry(
        GeometryFunction::MapVector,
        &[TRANSFORM, VECTOR],
        "Maps a displacement by the linear part.",
    ),
];
