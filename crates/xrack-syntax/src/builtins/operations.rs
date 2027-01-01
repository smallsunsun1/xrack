//! Stable identities for XR function calls, independent of the signature catalog.

use super::*;

pub const NAMESPACES: &[&str] = &[
    "Math",
    "Strings",
    "Model",
    "Colors",
    "Dates",
    "Times",
    "I18n",
    "System",
    "Log",
    "Point2D",
    "Point3D",
    "Vector3D",
    "Quaternion3D",
    "Vector2D",
    "Transform2D",
    "Transform3D",
    "PathGeometry",
    "CanvasText",
    "CanvasPixels",
    "CanvasFrames",
    "CanvasGradient",
    "TextureData2D",
    "Tiles2D",
    "WorldRuntime",
    "Native",
    "Navigation3D",
    "TextureData3D",
    "Scene3D",
    "Physics3D",
];
pub const LOG_LEVELS: &[&str] = Type::LogLevel.enum_variants();

#[derive(Clone, Copy)]
pub enum FunctionKind {
    Round,
    Math(MathFunction),
    Geometry(GeometryFunction),
    Physics(PhysicsFunction),
    String(StringFunction),
    ModelCount,
    ModelIsEmpty,
    ModelAt,
    ModelSumPrefix,
    ModelMinField,
    ModelMaxField,
    ModelNearestIndex,
    ModelIndexOf,
    ModelFilter,
    ModelLookup,
    ModelSortBy,
    SceneMeasurePath,
    ModelEdit(ModelEditKind),
    Color(ColorFunction),
    DateIsValid,
    DateAddDays,
    DateAddMonths,
    DateWeekday,
    DateMonths,
    DateMonthIndex,
    DateParseIso,
    DateIsSelectable,
    TimeParseIso,
    TimeIsValidIso,
    TimeFormatIso,
    TimeInRange,
    Locale,
    SystemAppearance(SystemAppearanceProperty),
    FormatNumber,
    ParseNumber,
    Format,
    Log,
    LogAt(&'static str),
}

macro_rules! operations {
    (@parse $name:ident) => { None };
    (@parse $name:ident, $native:ident) => { crate::native::$native::parse($name).map(Self::Native) };
    ($name:ident $(+ $native:ident)? { $($variant:ident => $spelling:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name { $($variant),+ $(, Native(crate::native::$native))? }

        impl $name {
            pub const fn name(self) -> &'static str {
                match self { $(Self::$variant => $spelling,)+ $(Self::Native(value) => crate::native::$native::name(value),)? }
            }

            pub fn parse(name: &str) -> Option<Self> {
                match name { $($spelling => Some(Self::$variant),)+ _ => operations!(@parse name $(, $native)?) }
            }
        }
    };
}

operations!(ModelEditKind {
    Append => "append",
    Insert => "insert",
    Set => "set",
    Remove => "remove",
    Move => "move",
    Clear => "clear",
});

operations!(SystemAppearanceProperty {
    ColorScheme => "color-scheme",
    LayoutDirection => "layout-direction",
    IncreasedContrast => "increased-contrast",
    ReduceMotion => "reduce-motion",
});

operations!(WindowGeometryProperty {
    ContentWidth => "content-width",
    ContentHeight => "content-height",
    SafeAreaLeft => "safe-area-left",
    SafeAreaTop => "safe-area-top",
    SafeAreaRight => "safe-area-right",
    SafeAreaBottom => "safe-area-bottom",
    KeyboardX => "keyboard-x",
    KeyboardY => "keyboard-y",
    KeyboardWidth => "keyboard-width",
    KeyboardHeight => "keyboard-height",
    KeyboardVisible => "keyboard-visible",
});

impl WindowGeometryProperty {
    pub const fn result(self) -> Type {
        match self {
            Self::KeyboardVisible => Type::Bool,
            _ => Type::Length,
        }
    }
}

impl SystemAppearanceProperty {
    pub const fn operation(self) -> &'static str {
        match self {
            Self::ColorScheme => "system_color_scheme",
            Self::LayoutDirection => "system_layout_direction",
            Self::IncreasedContrast => "system_increased_contrast",
            Self::ReduceMotion => "system_reduce_motion",
        }
    }

    pub fn from_operation(name: &str) -> Option<Self> {
        Self::from_operation_kind(crate::operation::OperationKind::parse(name))
    }

    pub fn from_operation_kind(operation: crate::operation::OperationKind) -> Option<Self> {
        use crate::operation::OperationKind;
        match operation {
            OperationKind::SystemColorScheme => Some(Self::ColorScheme),
            OperationKind::SystemLayoutDirection => Some(Self::LayoutDirection),
            OperationKind::SystemIncreasedContrast => Some(Self::IncreasedContrast),
            OperationKind::SystemReduceMotion => Some(Self::ReduceMotion),
            _ => None,
        }
    }

    pub const fn result(self) -> Type {
        match self {
            Self::ColorScheme => Type::ColorScheme,
            Self::LayoutDirection => Type::LayoutDirection,
            Self::IncreasedContrast | Self::ReduceMotion => Type::Bool,
        }
    }
}

operations!(GeometryFunction + NativeOp {
    Point => "point",
    Vector => "vector",
    Identity => "identity",
    Matrix2D => "matrix-2d",
    Translation => "translation",
    Rotation => "rotation",
    Scale => "scale",
    Compose => "compose",
    Around => "around",
    MapPoint => "map-point",
    Inverse2D => "inverse-2d",
    IsInvertible2D => "is-invertible-2d",
    IsNonsingular2D => "is-nonsingular-2d",
    UnmapDirection2D => "unmap-direction-2d",
    PathContains => "path-contains",
    PathTransform => "path-transform",
    PathArc => "path-arc",
    PathTangentArc => "path-tangent-arc",
    PathLastPoint => "path-last-point",
    CanvasGradientEmpty => "canvas-gradient-empty",
    CanvasGradientStop => "canvas-gradient-stop",
    CanvasPutImageRegion => "canvas-put-image-region",
    CanvasReadPixels => "canvas-read-pixels",
    CanvasReadViewportPixels => "canvas-read-viewport-pixels",
    CanvasDataUrl => "canvas-data-url",
    CanvasSave => "canvas-save",
    CanvasImageData => "canvas-image-data",
    CanvasImageUrl => "canvas-image-url",
    CanvasFrameHandle => "canvas-frame-handle",
    CanvasFrameTimestamp => "canvas-frame-timestamp",
    CanvasFrameCutoff => "canvas-frame-cutoff",
    CanvasPinSource => "canvas-pin-source",
    CanvasSourceItemSize => "canvas-source-item-size",
    TextureTransparent => "texture-transparent",
    CanvasTextWidth => "canvas-text-width",
    CanvasTextOutline => "canvas-text-outline",
    MapVector => "map-vector",
    Prepare3D => "prepare-3d",
    Combine3D => "combine-3d",
    NodeReference3D => "node-reference-3d",
    ResolveNode3D => "resolve-node-3d",
    ResolveSurfaceAnchor3D => "resolve-surface-anchor-3d",
    Fragment3D => "fragment-3d",
    Mount3D => "mount-3d",
    Attach3D => "attach-3d",
    Repeat3D => "repeat-3d",
    RepeatRows3D => "repeat-rows-3d",
    Bounds3D => "bounds-3d",
    PlaneHit3D => "plane-hit-3d",
    SubtreeBounds3D => "subtree-bounds-3d",
    GeometryStatus3D => "geometry-status-3d",
    GeometryError3D => "geometry-error-3d",
    MeshNode3D => "mesh-node-3d",
    SceneNode3D => "scene-node-3d",
    MeshNodeIndices3D => "mesh-node-indices-3d",
    GridIndices3D => "grid-indices-3d",
    MeshMaterialSlots3D => "mesh-material-slots-3d",
    MeshMaterial3D => "mesh-material-3d",
    MaterialMapNames3D => "material-maps-3d",
    MaterialMap3D => "material-map-3d",
    MaterialWithMap3D => "with-material-map-3d",
    MaterialWithoutMap3D => "without-material-map-3d",
    CreateMaterial3D => "material-3d",
    MaterialWithProperties3D => "with-material-3d",
    MeshMaterialVariants3D => "mesh-material-variants-3d",
    MeshAnimationClips3D => "mesh-animation-clips-3d",
    MeshAnimationDuration3D => "mesh-animation-duration-3d",
    MeshAnimationNode3D => "mesh-animation-node-3d",
    MeshTextureSelectors3D => "mesh-textures-3d",
    MeshTexture3D => "mesh-texture-3d",
    PrepareInstanceTable3D => "prepare-instance-table-3d",
    TextureRgba8 => "texture-rgba8",
    TileCell => "tile-cell",
    TileCellIndex => "tile-cell-index",
    TileVisibilityPath => "tile-visibility-path",
    TileVisibleCells => "tile-visible-cells",
    TileLineOfSight => "tile-line-of-sight",
    TileFogTexture => "tile-fog-texture",
    TileFindPath => "tile-find-path",
    TileFindLinkedPath => "tile-find-linked-path",
    TileCheckStageRoute => "tile-check-stage-route",
    TileFindStageRoute => "tile-find-stage-route",
    TileFlowField => "tile-flow-field",
    TilePlanTraffic => "tile-plan-traffic",
    TileReachCosts => "tile-reach-costs",
    SpawnApply => "spawn-apply", SpawnInspect => "spawn-inspect",
    SpawnBodies => "spawn-bodies", SpawnSensors => "spawn-sensors",
    WorldApply => "world-apply", WorldQuery => "world-query",
    WorldEncode => "world-encode", WorldDecode => "world-decode",
    BundleEncode => "bundle-encode", BundleDecode => "bundle-decode",
    FindNavigationPath3D => "find-navigation-path-3d",
    PlanNavigationTraffic3D => "plan-navigation-traffic-3d",
    NearestReachableWaypoint3D => "nearest-reachable-waypoint-3d",
    TileMoveBox => "tile-move-box",
    TileContactCell => "tile-contact-cell",
    TileBoxClear => "tile-box-clear",
    TexturePixel => "texture-pixel",
    TextureRgbaBytes => "texture-rgba-bytes",
    VolumeRgba8 => "volume-rgba8",
    RandomInstanceTable3D => "random-instance-table-3d",
    SliceInstanceTable3D => "slice-instance-table-3d",
    TableInstance3D => "table-instance-3d",
    Pick3D => "pick-3d",
    PickCamera3D => "pick-camera-3d",
    PickInRect3D => "pick-in-rect-3d",
    PickInRectCamera3D => "pick-in-rect-camera-3d",
    Point3D => "point-3d",
    Vector3D => "vector-3d",
    VectorDot3D => "vector-dot-3d",
    VectorCross3D => "vector-cross-3d",
    VectorAngle3D => "vector-angle-3d",
    VectorNormalized3D => "vector-normalized-3d",
    QuaternionIdentity => "quaternion-identity",
    QuaternionNew => "quaternion-new",
    QuaternionAxisAngle => "quaternion-axis-angle",
    QuaternionEuler => "quaternion-euler",
    QuaternionLookRotation => "quaternion-look-rotation",
    QuaternionLookAt => "quaternion-look-at",
    QuaternionCompose => "quaternion-compose",
    QuaternionInverse => "quaternion-inverse",
    QuaternionSlerp => "quaternion-slerp",
    QuaternionRotate => "quaternion-rotate",
    QuaternionTrack => "quaternion-track",
    QuaternionTrackKeys => "quaternion-track-keys",
    QuaternionSample => "quaternion-sample",
    Hit3D => "hit-3d",
    HitCamera3D => "hit-camera-3d",
    RayHit3D => "ray-hit-3d",
    HitAll3D => "hit-all-3d",
    HitAllCamera3D => "hit-all-camera-3d",
    RayHitAll3D => "ray-hit-all-3d",
    HitRow3D => "hit-row-3d",
    HitRowCamera3D => "hit-row-camera-3d",
    RayHitRow3D => "ray-hit-row-3d",
    HitInstance3D => "hit-instance-3d",
    HitInstanceCamera3D => "hit-instance-camera-3d",
    RayHitInstance3D => "ray-hit-instance-3d",
    HitSubset3D => "hit-subset-3d",
    HitSubsetCamera3D => "hit-subset-camera-3d",
    RayHitSubset3D => "ray-hit-subset-3d",
    ClosestPoint3D => "closest-point-3d",
    ClosestPointOn3D => "closest-point-on-3d",
    SphereCast3D => "sphere-cast-3d",
    CapsuleCast3D => "capsule-cast-3d",
    CapsuleSupports3D => "capsule-supports-3d",
    SphereOverlap3D => "sphere-overlap-3d",
    CapsuleOverlap3D => "capsule-overlap-3d",
    CapsuleTriggerOverlap3D => "capsule-trigger-overlap-3d",
    CapsuleTriggerCrossings3D => "capsule-trigger-crossings-3d",
    CapsuleWalkResult3D => "capsule-walk-result-3d",
    CapsuleWalkWithContacts3D => "capsule-walk-with-contacts-3d",
    SphereSlide3D => "sphere-slide-3d",
    CapsuleSlide3D => "capsule-slide-3d",
    SphereWalk3D => "sphere-walk-3d",
    CapsuleWalk3D => "capsule-walk-3d",
    Project3D => "project-3d",
    ProjectCamera3D => "project-camera-3d",
    Unproject3D => "unproject-3d",
    UnprojectCamera3D => "unproject-camera-3d",
    MapPosition3D => "map-position-3d",
    MapDirection3D => "map-direction-3d",
    MapVector3D => "map-vector-3d",
    NodePosition3D => "node-position-3d",
    NodeOrientation3D => "node-orientation-3d",
    NodeScale3D => "node-scale-3d",
    NodeTransform3D => "node-transform-3d",
    IdentityTransform3D => "identity-transform-3d",
    BasisTransform3D => "basis-transform-3d",
    TrsTransform3D => "trs-transform-3d",
    ComposeTransform3D => "compose-transform-3d",
    InverseTransform3D => "inverse-transform-3d",
    InvertibleTransform3D => "invertible-transform-3d",
    DeterminantTransform3D => "determinant-transform-3d",
    MapPointTransform3D => "map-point-transform-3d",
    MapVectorTransform3D => "map-vector-transform-3d",
    MapNormalTransform3D => "map-normal-transform-3d",
    PathLength3D => "path-length-3d",
    PathPosition3D => "path-position-3d",
    PathTangent3D => "path-tangent-3d",
    SceneInstance3D => "scene-instance-3d",
    SceneInstanceCamera3D => "scene-instance-camera-3d",
    SceneInstanceOrbit3D => "scene-instance-orbit-3d",
});

impl GeometryFunction {
    pub fn world_layouts(self) -> Option<(&'static [&'static str], Option<usize>)> {
        Some(match self {
            Self::Native(op) => (op.signature().layouts, op.signature().template),
            Self::SpawnApply => (&["PoolRequest", "PoolUpdate"], Some(1)),
            Self::SpawnInspect => (&["PoolRequest", "PoolRead"], Some(1)),
            Self::SpawnBodies => (&["BodyRequest", "BodyUpdate", ""], Some(1)),
            Self::SpawnSensors => (&["SensorRequest", "SensorUpdate", ""], Some(1)),
            Self::WorldApply => (&["WorldConfig", "WorldFrame", "WorldRequest", ""], Some(1)),
            Self::WorldQuery => (&["WorldFrame", "WorldRequest"], Some(0)),
            Self::WorldEncode => (&["WorldSnapshot"], None),
            Self::WorldDecode => (&["", "WorldSnapshot"], Some(1)),
            Self::BundleEncode => (&["SavePayload"], None),
            Self::BundleDecode => (&["", "SavePayload"], Some(1)),
            _ => return None,
        })
    }
    pub fn result(self) -> Type {
        match self {
            Self::Native(op) => op.signature().output(),
            Self::SpawnApply => Type::Record("PoolUpdate".into()),
            Self::SpawnInspect => Type::Record("PoolRead".into()),
            Self::SpawnBodies => Type::Record("BodyUpdate".into()),
            Self::SpawnSensors => Type::Record("SensorUpdate".into()),
            Self::WorldApply | Self::WorldQuery => Type::Record("WorldFrame".into()),
            Self::WorldDecode => Type::Record("WorldSnapshot".into()),
            Self::BundleDecode => Type::Record("GameSaveBundle".into()),
            Self::WorldEncode | Self::BundleEncode => Type::StringList,
            Self::Point
            | Self::MapPoint
            | Self::PathLastPoint
            | Self::CanvasSourceItemSize
            | Self::TileMoveBox => Type::Point2D,
            Self::PathContains
            | Self::IsInvertible2D
            | Self::IsNonsingular2D
            | Self::InvertibleTransform3D
            | Self::CanvasSave
            | Self::TileLineOfSight
            | Self::TileBoxClear
            | Self::CanvasPinSource => Type::Bool,
            Self::CanvasGradientEmpty | Self::CanvasGradientStop => Type::Brush,
            Self::CanvasTextWidth => Type::Length,
            Self::PathTransform
            | Self::PathArc
            | Self::PathTangentArc
            | Self::TileVisibilityPath
            | Self::CanvasTextOutline
            | Self::CanvasDataUrl
            | Self::CanvasImageUrl => Type::String,
            Self::Vector | Self::MapVector | Self::UnmapDirection2D => Type::Vector2D,
            Self::Prepare3D
            | Self::Combine3D
            | Self::Fragment3D
            | Self::Mount3D
            | Self::Attach3D
            | Self::Repeat3D
            | Self::RepeatRows3D => Type::SceneModel3D,
            Self::Bounds3D | Self::SubtreeBounds3D => Type::Bounds3D,
            Self::GeometryStatus3D | Self::GeometryError3D | Self::NodeReference3D => Type::String,
            Self::ResolveNode3D
            | Self::TileCell
            | Self::TileContactCell
            | Self::TileCellIndex
            | Self::TileCheckStageRoute
            | Self::NearestReachableWaypoint3D
            | Self::CanvasFrameHandle
            | Self::CanvasFrameTimestamp
            | Self::CanvasFrameCutoff => Type::Int,
            Self::MeshNode3D | Self::SceneNode3D | Self::MeshAnimationNode3D => Type::MeshNode3D,
            Self::MeshMaterial3D
            | Self::MaterialWithMap3D
            | Self::MaterialWithoutMap3D
            | Self::CreateMaterial3D
            | Self::MaterialWithProperties3D => Type::MeshMaterial3D,
            Self::MeshNodeIndices3D
            | Self::GridIndices3D
            | Self::TileFindPath
            | Self::TileFindLinkedPath
            | Self::TileFindStageRoute
            | Self::TileFlowField
            | Self::TilePlanTraffic
            | Self::TileReachCosts
            | Self::TileVisibleCells
            | Self::PlanNavigationTraffic3D
            | Self::FindNavigationPath3D => Type::IntList,
            Self::MeshMaterialSlots3D
            | Self::MaterialMapNames3D
            | Self::MeshMaterialVariants3D
            | Self::MeshAnimationClips3D
            | Self::MeshTextureSelectors3D => Type::StringList,
            Self::MeshAnimationDuration3D
            | Self::PathLength3D
            | Self::VectorDot3D
            | Self::VectorAngle3D
            | Self::DeterminantTransform3D => Type::Float,
            Self::PrepareInstanceTable3D
            | Self::RandomInstanceTable3D
            | Self::SliceInstanceTable3D => Type::InstanceTable3D,
            Self::TextureRgba8
            | Self::MeshTexture3D
            | Self::MaterialMap3D
            | Self::CanvasReadPixels
            | Self::CanvasReadViewportPixels
            | Self::CanvasImageData
            | Self::TextureTransparent
            | Self::TileFogTexture
            | Self::CanvasPutImageRegion => Type::TextureData2D,
            Self::TexturePixel => Type::Color,
            Self::TextureRgbaBytes => Type::IntList,
            Self::VolumeRgba8 => Type::TextureData3D,
            Self::TableInstance3D
            | Self::SceneInstance3D
            | Self::SceneInstanceCamera3D
            | Self::SceneInstanceOrbit3D => Type::Instance3D,
            Self::Pick3D | Self::PickCamera3D => Type::String,
            Self::PickInRect3D | Self::PickInRectCamera3D => Type::IntList,
            Self::Point3D
            | Self::Unproject3D
            | Self::UnprojectCamera3D
            | Self::MapPosition3D
            | Self::MapPointTransform3D
            | Self::NodePosition3D
            | Self::PathPosition3D
            | Self::SphereSlide3D
            | Self::SphereWalk3D
            | Self::CapsuleSlide3D
            | Self::CapsuleWalk3D => Type::Point3D,
            Self::Project3D | Self::ProjectCamera3D => Type::ProjectedPoint3D,
            Self::ResolveSurfaceAnchor3D => Type::SurfaceAnchor3D,
            Self::CapsuleWalkResult3D | Self::CapsuleWalkWithContacts3D => Type::WalkResult3D,
            Self::Vector3D
            | Self::MapDirection3D
            | Self::MapVector3D
            | Self::NodeScale3D
            | Self::PathTangent3D
            | Self::VectorCross3D
            | Self::VectorNormalized3D
            | Self::MapVectorTransform3D
            | Self::MapNormalTransform3D => Type::Vector3D,
            Self::IdentityTransform3D
            | Self::BasisTransform3D
            | Self::TrsTransform3D
            | Self::ComposeTransform3D
            | Self::InverseTransform3D
            | Self::NodeTransform3D => Type::Transform3D,
            Self::QuaternionRotate => Type::Vector3D,
            Self::NodeOrientation3D
            | Self::QuaternionIdentity
            | Self::QuaternionNew
            | Self::QuaternionAxisAngle
            | Self::QuaternionEuler
            | Self::QuaternionLookRotation
            | Self::QuaternionLookAt
            | Self::QuaternionCompose
            | Self::QuaternionInverse
            | Self::QuaternionSlerp
            | Self::QuaternionSample => Type::Quaternion3D,
            Self::QuaternionTrack | Self::QuaternionTrackKeys => Type::RotationTrack3D,
            Self::PlaneHit3D
            | Self::Hit3D
            | Self::HitCamera3D
            | Self::RayHit3D
            | Self::HitRow3D
            | Self::HitRowCamera3D
            | Self::RayHitRow3D
            | Self::HitInstance3D
            | Self::HitInstanceCamera3D
            | Self::RayHitInstance3D
            | Self::ClosestPoint3D
            | Self::ClosestPointOn3D
            | Self::SphereCast3D
            | Self::CapsuleCast3D => Type::Hit3D,
            Self::HitAll3D
            | Self::HitAllCamera3D
            | Self::RayHitAll3D
            | Self::SphereOverlap3D
            | Self::CapsuleOverlap3D
            | Self::CapsuleSupports3D
            | Self::CapsuleTriggerOverlap3D
            | Self::CapsuleTriggerCrossings3D
            | Self::HitSubset3D
            | Self::HitSubsetCamera3D
            | Self::RayHitSubset3D => Type::Hit3DList,
            _ => Type::Transform2D,
        }
    }
    pub const fn uses_mesh_asset(self) -> bool {
        matches!(
            self,
            Self::MeshNode3D
                | Self::MeshNodeIndices3D
                | Self::MeshMaterialSlots3D
                | Self::MeshMaterial3D
                | Self::MeshMaterialVariants3D
                | Self::MeshAnimationClips3D
                | Self::MeshAnimationDuration3D
                | Self::MeshAnimationNode3D
                | Self::MeshTextureSelectors3D
                | Self::MeshTexture3D
        )
    }

    pub const fn uses_material_record(self) -> bool {
        matches!(
            self,
            Self::CreateMaterial3D | Self::MaterialWithProperties3D
        )
    }

    pub const fn uses_scene_model(self) -> bool {
        matches!(
            self,
            Self::Prepare3D
                | Self::Fragment3D
                | Self::Bounds3D
                | Self::SubtreeBounds3D
                | Self::GeometryStatus3D
                | Self::GeometryError3D
                | Self::SceneNode3D
                | Self::ResolveSurfaceAnchor3D
                | Self::Pick3D
                | Self::PickCamera3D
                | Self::PickInRect3D
                | Self::PickInRectCamera3D
                | Self::ProjectCamera3D
                | Self::UnprojectCamera3D
                | Self::MapPosition3D
                | Self::MapDirection3D
                | Self::MapVector3D
                | Self::NodePosition3D
                | Self::NodeTransform3D
                | Self::NodeOrientation3D
                | Self::NodeScale3D
                | Self::PathLength3D
                | Self::PathPosition3D
                | Self::PathTangent3D
                | Self::SceneInstance3D
                | Self::SceneInstanceCamera3D
                | Self::SceneInstanceOrbit3D
                | Self::Hit3D
                | Self::HitCamera3D
                | Self::RayHit3D
                | Self::HitAll3D
                | Self::HitAllCamera3D
                | Self::RayHitAll3D
                | Self::HitRow3D
                | Self::HitRowCamera3D
                | Self::RayHitRow3D
                | Self::HitInstance3D
                | Self::HitInstanceCamera3D
                | Self::RayHitInstance3D
                | Self::HitSubset3D
                | Self::HitSubsetCamera3D
                | Self::RayHitSubset3D
                | Self::ClosestPoint3D
                | Self::ClosestPointOn3D
                | Self::SphereCast3D
                | Self::SphereOverlap3D
                | Self::SphereSlide3D
                | Self::SphereWalk3D
                | Self::CapsuleCast3D
                | Self::CapsuleSupports3D
                | Self::CapsuleOverlap3D
                | Self::CapsuleTriggerOverlap3D
                | Self::CapsuleTriggerCrossings3D
                | Self::CapsuleWalkResult3D
                | Self::CapsuleWalkWithContacts3D
                | Self::CapsuleSlide3D
                | Self::CapsuleWalk3D
        )
    }
}

operations!(PhysicsFunction {
    New => "new",
    AddBox => "add-box",
    AddSphere => "add-sphere",
    AddKinematicBox => "add-kinematic-box",
    AddBoxTrigger => "add-box-trigger",
    AddBody => "add-body",
    AddKinematicBody => "add-kinematic-body",
    AddTrigger => "add-trigger",
    SyncBodies => "sync-bodies",
    SyncOwnedBodies => "sync-owned-bodies",
    BodyById => "body-by-id",
    SyncScene => "sync-scene",
    SyncOwnedScene => "sync-owned-scene",
    JointById => "joint-by-id",
    SetCollisionFilter => "set-collision-filter",
    SetContactReports => "set-contact-reports",
    SetKinematicContactReports => "set-kinematic-contact-reports",
    ReportStaticKinematicCollisions => "report-static-kinematic-collisions",
    ReportKinematicKinematicCollisions => "report-kinematic-kinematic-collisions",
    Contacts => "contacts",
    SetContactEvents => "set-contact-events",
    ContactBodies => "contact-bodies",
    ContactEntered => "contact-entered",
    ContactExited => "contact-exited",
    ContactEvents => "contact-events",
    AddFixedJoint => "add-fixed-joint",
    AddSphericalJoint => "add-spherical-joint",
    AddRevoluteJoint => "add-revolute-joint",
    AddPrismaticJoint => "add-prismatic-joint",
    AddDistanceJoint => "add-distance-joint",
    SetJointLimits => "set-joint-limits",
    SetJointMotor => "set-joint-motor",
    SetJointPositionMotor => "set-joint-position-motor",
    SetJointBreakImpulse => "set-joint-break-impulse",
    JointPosition => "joint-position",
    JointActive => "joint-active",
    JointAnchor => "joint-anchor",
    JointLinearImpulse => "joint-linear-impulse",
    JointAngularImpulse => "joint-angular-impulse",
    JointBroken => "joint-broken",
    BrokenJoints => "broken-joints",
    RemoveJoint => "remove-joint",
    TriggerCount => "trigger-count",
    TriggerBodies => "trigger-bodies",
    TriggerOverlaps => "trigger-overlaps",
    TriggerEntered => "trigger-entered",
    TriggerExited => "trigger-exited",
    TriggerEvents => "trigger-events",
    SetKinematicTarget => "set-kinematic-target",
    SetKinematicTargetWithPivot => "set-kinematic-target-with-pivot",
    SetKinematic => "set-kinematic",
    IsKinematic => "is-kinematic",
    Step => "step",
    Advance => "advance",
    AdvanceRealtime => "advance-realtime",
    SetRunning => "set-running",
    SetTimeScale => "set-time-scale",
    SetPoseInterpolation => "set-pose-interpolation",
    IsRunning => "is-running",
    TimeScale => "time-scale",
    SimulationTime => "simulation-time",
    Timestep => "timestep",
    StepCount => "step-count",
    StepBatchId => "step-batch-id",
    DroppedTime => "dropped-time",
    InterpolationAlpha => "interpolation-alpha",
    InterpolatedPosition => "interpolated-position",
    InterpolatedRotation => "interpolated-rotation",
    Position => "position",
    Rotation => "rotation",
    Orientation => "orientation",
    Velocity => "velocity",
    ApplyImpulse => "apply-impulse",
    ApplyForce => "apply-force",
    ApplyForceAt => "apply-force-at",
    ApplyBuoyancy => "apply-buoyancy",
    SetForceFields => "set-force-fields",
    ApplyTorque => "apply-torque",
    SetContinuousLoad => "set-continuous-load",
    ClearForces => "clear-forces",
    ApplyImpulseAt => "apply-impulse-at",
    ApplyTorqueImpulse => "apply-torque-impulse",
    SetLinearVelocity => "set-linear-velocity",
    SetAngularVelocity => "set-angular-velocity",
    ResetBody => "reset-body",
    DriveBodies => "drive-bodies",
    RestoreMotion => "restore-motion",
    CaptureGroupMotion => "capture-group-motion",
    RestoreGroupMotion => "restore-group-motion",
    IsDynamic => "is-dynamic",
    WarpBody => "warp-body",
    SetGravityScale => "set-gravity-scale",
    SetDamping => "set-damping",
    SetMass => "set-mass",
    SetDensity => "set-density",
    UseDefaultDensity => "use-default-density",
    SetDefaultDensity => "set-default-density",
    SetMassProperties => "set-mass-properties",
    SetInertiaMatrix => "set-inertia-matrix",
    Mass => "mass",
    DefaultDensity => "default-density",
    CenterOfMass => "center-of-mass",
    LocalCenterOfMass => "local-center-of-mass",
    PrincipalInertia => "principal-inertia",
    InertiaColumn => "inertia-column",
    SetMaterial => "set-material",
    StaticFriction => "static-friction",
    DynamicFriction => "dynamic-friction",
    Restitution => "restitution",
    SetAxisLocks => "set-axis-locks",
    SetCcdSubsteps => "set-ccd-substeps",
    CcdSubsteps => "ccd-substeps",
    SetBodyCcd => "set-body-ccd",
    BodyCcd => "body-ccd",
    SetSoftCcd => "set-soft-ccd",
    SoftCcd => "soft-ccd",
    SetLengthUnit => "set-length-unit",
    LengthUnit => "length-unit",
    SetGravity => "set-gravity",
    Gravity => "gravity",
    UseCharacterWorldGravity => "use-character-world-gravity",
    CharacterGravity => "character-gravity",
    AngularVelocity => "angular-velocity",
    IsSleeping => "is-sleeping",
    AddCharacter => "add-character",
    SetCharacterMovement => "set-character-movement",
    SetCharacterGravity => "set-character-gravity",
    SetCharacterMidAirControl => "set-character-mid-air-control",
    SetCharacterInheritPlatformVelocity => "set-character-inherit-platform-velocity",
    SetCharacterShape => "set-character-shape",
    SetCharacterClimbing => "set-character-climbing",
    CharacterClimbing => "character-climbing",
    SetCharacterOptions => "set-character-options",
    SetCharacterWallOptions => "set-character-wall-options",
    JumpCharacter => "jump-character",
    RequestCharacterJump => "request-character-jump",
    SetCharacterAirJumps => "set-character-air-jumps",
    CharacterAirJumpsLeft => "character-air-jumps-left",
    CharacterAirJumpCount => "character-air-jump-count",
    ReleaseCharacterJump => "release-character-jump",
    TeleportCharacter => "teleport-character",
    IsCharacter => "is-character",
    CharacterGrounded => "character-grounded",
    CharacterHitWall => "character-hit-wall",
    CharacterHitCeiling => "character-hit-ceiling",
    CharacterCollisions => "character-collisions",
    CharacterSupport => "character-support",
    CharacterCarriedMotion => "character-carried-motion",
    CharacterJumpCount => "character-jump-count",
    CharacterWallNormal => "character-wall-normal",
    CharacterWallSliding => "character-wall-sliding",
    CharacterWallJumpCount => "character-wall-jump-count",
    SetCharacterHitReports => "set-character-hit-reports",
    CharacterHits => "character-hits",
    RayCast => "ray-cast",
    RayCastAll => "ray-cast-all",
    SightExposure => "sight-exposure",
    ShapeCast => "shape-cast",
    ShapeCastAll => "shape-cast-all",
    ShapeOverlap => "shape-overlap",
    Remove => "remove",
    Clear => "clear",
});

impl PhysicsFunction {
    pub const fn result(self) -> Type {
        match self {
            Self::New => Type::PhysicsWorld3D,
            Self::AddBox
            | Self::AddSphere
            | Self::AddKinematicBox
            | Self::AddBoxTrigger
            | Self::AddBody
            | Self::AddKinematicBody
            | Self::AddTrigger
            | Self::BodyById
            | Self::JointById
            | Self::AddFixedJoint
            | Self::AddSphericalJoint
            | Self::AddRevoluteJoint
            | Self::AddPrismaticJoint
            | Self::AddDistanceJoint
            | Self::AddCharacter
            | Self::CharacterCollisions
            | Self::CharacterSupport
            | Self::CharacterJumpCount
            | Self::CharacterAirJumpsLeft
            | Self::CharacterAirJumpCount
            | Self::CharacterWallJumpCount
            | Self::TriggerCount
            | Self::StepCount
            | Self::StepBatchId
            | Self::Advance
            | Self::AdvanceRealtime
            | Self::CcdSubsteps => Type::Int,
            Self::JointPosition
            | Self::JointLinearImpulse
            | Self::JointAngularImpulse
            | Self::StaticFriction
            | Self::DynamicFriction
            | Self::Restitution
            | Self::Mass
            | Self::DefaultDensity
            | Self::TimeScale
            | Self::SimulationTime
            | Self::Timestep
            | Self::DroppedTime
            | Self::InterpolationAlpha
            | Self::SightExposure
            | Self::ApplyBuoyancy
            | Self::SoftCcd
            | Self::LengthUnit => Type::Float,
            Self::Contacts | Self::CharacterHits => Type::PhysicsContact3DList,
            Self::CaptureGroupMotion => Type::StringList,
            Self::RayCast | Self::ShapeCast => Type::PhysicsHit3D,
            Self::RayCastAll | Self::ShapeCastAll => Type::PhysicsHit3DList,
            Self::TriggerBodies
            | Self::TriggerEntered
            | Self::TriggerExited
            | Self::TriggerEvents
            | Self::ShapeOverlap
            | Self::ContactBodies
            | Self::ContactEntered
            | Self::ContactEvents
            | Self::BrokenJoints
            | Self::ContactExited => Type::IntList,
            Self::Position
            | Self::JointAnchor
            | Self::CenterOfMass
            | Self::LocalCenterOfMass
            | Self::InterpolatedPosition => Type::Point3D,
            Self::Orientation => Type::Quaternion3D,
            Self::Rotation
            | Self::Velocity
            | Self::AngularVelocity
            | Self::PrincipalInertia
            | Self::InertiaColumn
            | Self::InterpolatedRotation
            | Self::Gravity
            | Self::CharacterWallNormal
            | Self::CharacterCarriedMotion
            | Self::CharacterGravity => Type::Vector3D,
            Self::TriggerOverlaps
            | Self::SyncBodies
            | Self::SyncOwnedBodies
            | Self::SyncScene
            | Self::SyncOwnedScene
            | Self::SetCollisionFilter
            | Self::SetContactReports
            | Self::SetContactEvents
            | Self::SetKinematicContactReports
            | Self::ReportStaticKinematicCollisions
            | Self::ReportKinematicKinematicCollisions
            | Self::SetCharacterHitReports
            | Self::SetJointLimits
            | Self::SetJointMotor
            | Self::SetJointPositionMotor
            | Self::SetJointBreakImpulse
            | Self::JointBroken
            | Self::JointActive
            | Self::RemoveJoint
            | Self::SetKinematicTarget
            | Self::SetKinematicTargetWithPivot
            | Self::SetKinematic
            | Self::IsKinematic
            | Self::Step
            | Self::SetRunning
            | Self::SetTimeScale
            | Self::SetPoseInterpolation
            | Self::IsRunning
            | Self::ApplyImpulse
            | Self::ApplyForce
            | Self::ApplyForceAt
            | Self::SetForceFields
            | Self::ApplyTorque
            | Self::SetContinuousLoad
            | Self::ClearForces
            | Self::ApplyImpulseAt
            | Self::ApplyTorqueImpulse
            | Self::SetLinearVelocity
            | Self::SetAngularVelocity
            | Self::ResetBody
            | Self::DriveBodies
            | Self::RestoreMotion
            | Self::RestoreGroupMotion
            | Self::IsDynamic
            | Self::WarpBody
            | Self::SetGravityScale
            | Self::SetDamping
            | Self::SetMass
            | Self::SetDensity
            | Self::UseDefaultDensity
            | Self::SetDefaultDensity
            | Self::SetMassProperties
            | Self::SetInertiaMatrix
            | Self::SetMaterial
            | Self::SetAxisLocks
            | Self::SetCcdSubsteps
            | Self::SetBodyCcd
            | Self::SetSoftCcd
            | Self::SetLengthUnit
            | Self::SetGravity
            | Self::UseCharacterWorldGravity
            | Self::BodyCcd
            | Self::IsSleeping
            | Self::SetCharacterMovement
            | Self::SetCharacterGravity
            | Self::SetCharacterMidAirControl
            | Self::SetCharacterInheritPlatformVelocity
            | Self::SetCharacterShape
            | Self::SetCharacterClimbing
            | Self::CharacterClimbing
            | Self::SetCharacterOptions
            | Self::SetCharacterWallOptions
            | Self::JumpCharacter
            | Self::RequestCharacterJump
            | Self::SetCharacterAirJumps
            | Self::ReleaseCharacterJump
            | Self::TeleportCharacter
            | Self::IsCharacter
            | Self::CharacterGrounded
            | Self::CharacterWallSliding
            | Self::CharacterHitWall
            | Self::CharacterHitCeiling
            | Self::Remove
            | Self::Clear => Type::Bool,
        }
    }

    pub const fn writes(self) -> bool {
        matches!(
            self,
            Self::AddBox
                | Self::AddSphere
                | Self::AddKinematicBox
                | Self::AddBoxTrigger
                | Self::AddBody
                | Self::AddKinematicBody
                | Self::AddTrigger
                | Self::SyncBodies
                | Self::SyncOwnedBodies
                | Self::SyncScene
                | Self::SyncOwnedScene
                | Self::SetCollisionFilter
                | Self::SetContactReports
                | Self::SetContactEvents
                | Self::SetKinematicContactReports
                | Self::SetCharacterHitReports
                | Self::AddFixedJoint
                | Self::AddSphericalJoint
                | Self::AddRevoluteJoint
                | Self::AddPrismaticJoint
                | Self::AddDistanceJoint
                | Self::SetJointLimits
                | Self::SetJointMotor
                | Self::SetJointPositionMotor
                | Self::SetJointBreakImpulse
                | Self::RemoveJoint
                | Self::SetKinematicTarget
                | Self::SetKinematicTargetWithPivot
                | Self::SetKinematic
                | Self::Step
                | Self::Advance
                | Self::AdvanceRealtime
                | Self::SetRunning
                | Self::SetTimeScale
                | Self::SetPoseInterpolation
                | Self::ApplyImpulse
                | Self::AddCharacter
                | Self::SetCharacterMovement
                | Self::SetCharacterGravity
                | Self::SetCharacterMidAirControl
                | Self::SetCharacterInheritPlatformVelocity
                | Self::SetCharacterShape
                | Self::SetCharacterClimbing
                | Self::SetCharacterOptions
                | Self::SetCharacterWallOptions
                | Self::JumpCharacter
                | Self::RequestCharacterJump
                | Self::SetCharacterAirJumps
                | Self::ReleaseCharacterJump
                | Self::TeleportCharacter
                | Self::ApplyForce
                | Self::ApplyForceAt
                | Self::ApplyBuoyancy
                | Self::SetForceFields
                | Self::ApplyTorque
                | Self::SetContinuousLoad
                | Self::ClearForces
                | Self::ApplyImpulseAt
                | Self::ApplyTorqueImpulse
                | Self::SetLinearVelocity
                | Self::SetAngularVelocity
                | Self::ResetBody
                | Self::DriveBodies
                | Self::RestoreMotion
                | Self::RestoreGroupMotion
                | Self::WarpBody
                | Self::SetGravityScale
                | Self::SetDamping
                | Self::SetMass
                | Self::SetDensity
                | Self::UseDefaultDensity
                | Self::SetDefaultDensity
                | Self::SetMassProperties
                | Self::SetInertiaMatrix
                | Self::SetMaterial
                | Self::SetAxisLocks
                | Self::SetCcdSubsteps
                | Self::SetBodyCcd
                | Self::SetSoftCcd
                | Self::SetLengthUnit
                | Self::SetGravity
                | Self::UseCharacterWorldGravity
                | Self::Remove
                | Self::Clear
        )
    }

    pub const fn syncs_body_declarations(self) -> bool {
        matches!(self, Self::SyncBodies | Self::SyncOwnedBodies) || self.syncs_joint_declarations()
    }

    pub const fn syncs_joint_declarations(self) -> bool {
        matches!(self, Self::SyncScene | Self::SyncOwnedScene)
    }

    pub const fn uses_shape_list(self) -> bool {
        matches!(
            self,
            Self::AddBody
                | Self::AddKinematicBody
                | Self::AddTrigger
                | Self::ShapeCast
                | Self::ShapeCastAll
                | Self::ShapeOverlap
        )
    }

    pub const fn query_filter_offset(self) -> Option<usize> {
        match self {
            Self::RayCast | Self::RayCastAll | Self::ShapeOverlap => Some(4),
            Self::ShapeCast | Self::ShapeCastAll => Some(6),
            _ => None,
        }
    }
}

operations!(MathFunction {
    Min => "min", Max => "max", Clamp => "clamp", Abs => "abs",
    Floor => "floor", Ceil => "ceil", Mod => "mod",
    BitAnd => "bit-and", BitOr => "bit-or",
    Sign => "sign", Sqrt => "sqrt", Pow => "pow", Exp => "exp", Ln => "ln", Log => "log",
    Sin => "sin", Cos => "cos", Tan => "tan", Asin => "asin", Acos => "acos",
    Atan => "atan", Atan2 => "atan2", Hypot => "hypot",
    ToRadians => "to-radians", ToDegrees => "to-degrees",
    IsFinite => "is-finite",
});

operations!(StringFunction {
    Trim => "trim", IsEmpty => "is-empty", Contains => "contains",
    StartsWith => "starts-with", EndsWith => "ends-with", CharacterCount => "character-count",
    ReplaceAll => "replace-all", Lowercase => "lowercase", Uppercase => "uppercase",
    Split => "split", Join => "join",
    FromMarkdown => "from-markdown", FromHtml => "from-html", PlainText => "plain-text",

    InlineImage => "inline-image", TextWithAlternatives => "text-with-alternatives",
    Table => "table",
    ToHtml => "to-html", ToMarkdown => "to-markdown",
    IsInt => "is-int", IsFloat => "is-float", ToInt => "to-int", ToFloat => "to-float",
});

operations!(ColorFunction {
    Rgb => "rgb", Rgba => "rgba", WithAlpha => "with-alpha", Mix => "mix",
});

impl StringFunction {
    /// Size the interpreter's borrowed and owned argument slots from the
    /// same signatures as type checking, completions and reference help.
    pub const MAX_PARAMETERS: usize = {
        let mut largest = 0;
        let mut index = 0;
        while index < FUNCTIONS.len() {
            let f = &FUNCTIONS[index];
            if matches!(f.kind, FunctionKind::String(_)) && f.parameters.len() > largest {
                largest = f.parameters.len();
            }
            index += 1;
        }
        largest
    };

    pub const fn result(self) -> crate::ast::Type {
        use crate::ast::Type;
        match self {
            Self::FromMarkdown | Self::FromHtml | Self::InlineImage | Self::Table => {
                Type::StyledText
            }
            Self::Trim
            | Self::ReplaceAll
            | Self::Lowercase
            | Self::Uppercase
            | Self::Join
            | Self::PlainText
            | Self::TextWithAlternatives
            | Self::ToHtml
            | Self::ToMarkdown => Type::String,
            Self::Split => Type::StringList,
            Self::CharacterCount | Self::ToInt => Type::Int,
            Self::ToFloat => Type::Float,
            _ => Type::Bool,
        }
    }
}
