//! Dispatch by operation before decoding operands. The exhaustive match keeps new
//! builtins visible here. Each handler validates its own overloads and defaults.
use super::*;
use xrack_syntax::builtins::GeometryFunction;

mod assets;
mod canvas;
mod collision;
mod picking;
mod scene;
mod textures;
mod tiles;
mod transforms;

pub(super) fn geometry_function(
    kind: GeometryFunction,
    inputs: &[Value],
    program: &Program,
    lifetime: &xrack_runtime::ComponentLifetime,
) -> Result<Value> {
    use GeometryFunction::*;
    match kind {
        Native(_) | SpawnApply | SpawnInspect | SpawnBodies | SpawnSensors | WorldApply
        | WorldQuery | WorldEncode | WorldDecode | BundleEncode | BundleDecode => {
            evaluate_world(kind, inputs, program, lifetime)
        }
        QuaternionIdentity
        | QuaternionNew
        | QuaternionAxisAngle
        | QuaternionEuler
        | QuaternionLookRotation
        | QuaternionLookAt
        | QuaternionCompose
        | QuaternionInverse
        | QuaternionSlerp
        | QuaternionRotate => transforms::quaternion(kind, inputs),
        MaterialMapNames3D
        | MaterialMap3D
        | MaterialWithMap3D
        | MaterialWithoutMap3D
        | CreateMaterial3D
        | MaterialWithProperties3D => assets::material(kind, inputs, program),
        MeshNode3D
        | MeshNodeIndices3D
        | MeshMaterialSlots3D
        | MeshMaterial3D
        | MeshMaterialVariants3D
        | MeshAnimationClips3D
        | MeshAnimationDuration3D
        | MeshAnimationNode3D
        | MeshTextureSelectors3D
        | MeshTexture3D => assets::mesh(kind, inputs, program),
        SceneNode3D | GeometryStatus3D | GeometryError3D | Bounds3D => {
            scene::nodes(kind, inputs, program)
        }
        VectorDot3D | VectorAngle3D | VectorCross3D | VectorNormalized3D | PlaneHit3D => {
            transforms::vector(kind, inputs)
        }
        SubtreeBounds3D
        | Combine3D
        | NodeReference3D
        | ResolveSurfaceAnchor3D
        | ResolveNode3D
        | Fragment3D
        | Mount3D
        | Attach3D => scene::composition(kind, inputs, program),
        Repeat3D | RepeatRows3D | GridIndices3D | Prepare3D => scene::repeat(kind, inputs, program),
        QuaternionTrack | QuaternionTrackKeys | QuaternionSample => {
            transforms::track(kind, inputs, program)
        }
        PathContains | PathTransform | PathArc | PathTangentArc | PathLastPoint => {
            canvas::path(kind, inputs)
        }
        CanvasReadPixels | CanvasReadViewportPixels | CanvasDataUrl | CanvasSave => {
            canvas::readback(kind, inputs)
        }
        CanvasGradientEmpty | CanvasGradientStop | Matrix2D | CanvasPutImageRegion
        | CanvasImageUrl | CanvasFrameHandle | CanvasFrameTimestamp | CanvasFrameCutoff
        | CanvasSourceItemSize | CanvasPinSource | CanvasImageData => canvas::drawing(kind, inputs),
        CanvasTextWidth | CanvasTextOutline => canvas::text(kind, inputs),
        TextureTransparent | TextureRgbaBytes | TexturePixel | TextureRgba8 | VolumeRgba8 => {
            textures::image(kind, inputs)
        }
        TileCell | TileCellIndex | TileVisibilityPath | TileVisibleCells | TileFogTexture
        | TileLineOfSight => tiles::visibility(kind, inputs),
        TileFindPath | TileFindLinkedPath | TileCheckStageRoute | TileFindStageRoute => {
            tiles::paths(kind, inputs)
        }
        TileFlowField | TilePlanTraffic | TileReachCosts => tiles::traffic(kind, inputs),
        FindNavigationPath3D | PlanNavigationTraffic3D | NearestReachableWaypoint3D => {
            tiles::waypoints(kind, inputs)
        }
        TileMoveBox | TileContactCell | TileBoxClear => tiles::collision(kind, inputs),
        PrepareInstanceTable3D | SliceInstanceTable3D | TableInstance3D | RandomInstanceTable3D => {
            scene::instance_table(kind, inputs, program)
        }
        Point | Vector | Identity | Translation | Rotation | Scale | Compose | Around
        | MapPoint | Inverse2D | IsInvertible2D | IsNonsingular2D | MapVector
        | UnmapDirection2D | Point3D | Vector3D => transforms::affine(kind, inputs),
        IdentityTransform3D
        | BasisTransform3D
        | TrsTransform3D
        | ComposeTransform3D
        | InverseTransform3D
        | InvertibleTransform3D
        | DeterminantTransform3D
        | MapPointTransform3D
        | MapVectorTransform3D
        | MapNormalTransform3D => transforms::spatial(kind, inputs),
        Hit3D | HitCamera3D | RayHit3D => picking::hit(kind, inputs, program),
        HitAll3D | HitAllCamera3D | RayHitAll3D => picking::all_hits(kind, inputs, program),
        HitInstance3D | HitInstanceCamera3D | RayHitInstance3D => {
            picking::instance(kind, inputs, program)
        }
        HitRow3D | HitSubset3D | HitRowCamera3D | HitSubsetCamera3D | RayHitRow3D
        | RayHitSubset3D => picking::subset(kind, inputs, program),
        PickInRect3D | PickInRectCamera3D | PickCamera3D | Pick3D => {
            picking::pick(kind, inputs, program)
        }
        ClosestPoint3D | ClosestPointOn3D => collision::closest(kind, inputs, program),
        SphereCast3D | SphereOverlap3D | SphereSlide3D | SphereWalk3D => {
            collision::sphere(kind, inputs, program)
        }
        CapsuleCast3D | CapsuleSupports3D | CapsuleOverlap3D => {
            collision::capsule(kind, inputs, program)
        }
        CapsuleTriggerOverlap3D | CapsuleTriggerCrossings3D => {
            collision::triggers(kind, inputs, program)
        }
        CapsuleSlide3D | CapsuleWalk3D | CapsuleWalkResult3D | CapsuleWalkWithContacts3D => {
            collision::movement(kind, inputs, program)
        }
        Project3D | Unproject3D | ProjectCamera3D | UnprojectCamera3D => {
            scene::projection(kind, inputs, program)
        }
        SceneInstance3D | SceneInstanceCamera3D | SceneInstanceOrbit3D => {
            scene::instance(kind, inputs, program)
        }
        PathLength3D | PathPosition3D | PathTangent3D => scene::path(kind, inputs),
        MapPosition3D | MapDirection3D | MapVector3D | NodePosition3D | NodeOrientation3D
        | NodeTransform3D | NodeScale3D => scene::coordinates(kind, inputs, program),
    }
}

fn invalid_operands() -> Error {
    evaluation("invalid geometry operands")
}

fn optional_layers(tail: &[Value]) -> Result<Option<i64>> {
    match tail {
        [] => Ok(None),
        [Value::Int(mask)] => Ok(Some(*mask)),
        _ => Err(evaluation("invalid scene layer mask")),
    }
}

fn query_rows(value: &Value) -> Result<std::borrow::Cow<'_, [i64]>> {
    match value {
        Value::IntList(rows) => Ok(std::borrow::Cow::Borrowed(rows)),
        Value::IntModel(rows) => Ok(std::borrow::Cow::Owned(rows.snapshot())),
        _ => Err(evaluation("invalid scene row list")),
    }
}

fn query_model(
    program: &Program,
    value: &Value,
    renderables: bool,
) -> Result<std::sync::Arc<xrack_runtime::scene3d::SceneModel>> {
    match value {
        Value::RecordList(records) => Ok(program.prepare_scene(records, renderables)),
        Value::SceneObjects(scene) => Ok(scene.clone()),
        _ => Err(evaluation(
            "expected scene object records or a prepared scene model",
        )),
    }
}

fn evaluate_world(
    kind: GeometryFunction,
    inputs: &[Value],
    program: &Program,
    lifetime: &ComponentLifetime,
) -> Result<Value> {
    xrack_runtime::world::bridge::evaluate_shared(
        kind,
        inputs,
        &|parent, name| {
            let field = program
                .records
                .get(parent)?
                .fields
                .iter()
                .find(|f| f.name == name)?;
            match &field.ty {
                ValueType::Record(child) | ValueType::RecordList(child) => Some(child.clone()),
                _ => None,
            }
        },
        lifetime,
    )
    .ok_or_else(|| evaluation("invalid world operation or frame"))
}
