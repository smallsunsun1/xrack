//! Dispatch geometry operations and share model projections across the scene queries.

use crate::{
    ExpressionContext, Generator, GeometryFunction, OperationRef, Parameter, TokenStream, Type,
    project_scene_objects, quote, scene_field, value_type,
};
mod canvas;
mod navigation;
mod query;
mod scene;
mod transform;
impl<'a> Generator<'a> {
    pub(super) fn emit_geometry(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
        value: &str,
    ) -> Result<TokenStream, String> {
        let arg = |i| self.expr_in(self.operand(op, i)?, context);
        let kind = GeometryFunction::parse(value).ok_or("unknown geometry function")?;
        let args = (0..op.operand_count())
            .map(arg)
            .collect::<Result<Vec<_>, _>>()?;
        use GeometryFunction::*;
        // Keep this match exhaustive. Operand shape checks belong to the domain emitters.
        match kind {
            Native(op) if op.signature().direct() => {
                let signature = op.signature();
                let module = crate::ident(signature.module);
                let method = crate::ident(signature.function);
                Ok(quote!(::xrack_runtime::native::#module::#method(#(#args),*)))
            }
            Native(_) | SpawnApply | SpawnInspect | SpawnBodies | SpawnSensors | WorldApply
            | WorldQuery | WorldEncode | WorldDecode | BundleEncode | BundleDecode => {
                let receiver = context.receiver;
                let values = args
                    .iter()
                    .enumerate()
                    .map(|(i, arg)| {
                        Ok(match value_type(self.operand(op, i)?)? {
                            Type::Record(_) => {
                                quote!(::xrack_runtime::Value::Record((#arg).__xr_into_record()))
                            }
                            Type::StringList => quote!(::xrack_runtime::Value::StringModel(#arg)),
                            Type::PhysicsWorld3D => {
                                quote!(::xrack_runtime::Value::PhysicsWorld3D(#arg))
                            }
                            Type::IntList => quote!(::xrack_runtime::Value::IntModel(#arg)),
                            _ => quote!(::xrack_runtime::Value::from(#arg)),
                        })
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                let operation = match kind {
                    Native(call) => {
                        let name = quote::format_ident!("{call:?}");
                        quote!(::xrack_runtime::world::bridge::GeometryFunction::Native(::xrack_runtime::world::bridge::NativeOp::#name))
                    }
                    _ => {
                        let method = quote::format_ident!("{kind:?}");
                        quote!(::xrack_runtime::world::bridge::GeometryFunction::#method)
                    }
                };
                let result = match value_type(op)? {
                    Type::Record(name) => {
                        let ident = crate::ident(&name);
                        quote!(::core::option::Option::Some(::xrack_runtime::Value::Record(data))=>#ident::__xr_from_record(&data).unwrap_or_default(),)
                    }
                    Type::StringList => {
                        quote!(::core::option::Option::Some(::xrack_runtime::Value::StringModel(tokens))=>tokens,)
                    }
                    Type::IntList => {
                        quote!(::core::option::Option::Some(::xrack_runtime::Value::IntModel(rows))=>rows,)
                    }
                    output => {
                        let variant = quote::format_ident!("{}", output.variant_name());
                        quote!(::core::option::Option::Some(::xrack_runtime::Value::#variant(value))=>value,)
                    }
                };
                Ok(quote!(
                    match ::xrack_runtime::world::bridge::evaluate(
                        #operation,
                        &[#(#values),*],
                        &__xr_world_type,
                        &#receiver.__state.__binding_lifetime,
                    ) {
                        #result
                        _ => ::core::default::Default::default(),
                    }
                ))
            }
            GridIndices3D
            | QuaternionIdentity
            | QuaternionNew
            | QuaternionAxisAngle
            | QuaternionEuler
            | QuaternionLookRotation
            | QuaternionLookAt
            | QuaternionCompose
            | QuaternionInverse
            | QuaternionSlerp
            | QuaternionRotate
            | QuaternionTrack
            | QuaternionTrackKeys
            | QuaternionSample => self.geometry_rotation(kind, &args),
            MaterialMapNames3D
            | MaterialMap3D
            | MaterialWithMap3D
            | MaterialWithoutMap3D
            | CreateMaterial3D
            | MaterialWithProperties3D
            | MeshMaterial3D
            | MeshAnimationNode3D => self.geometry_meshes(op, kind, &args),
            MeshAnimationClips3D
            | MeshAnimationDuration3D
            | MeshMaterialSlots3D
            | MeshMaterialVariants3D
            | MeshNode3D
            | MeshNodeIndices3D
            | MeshTexture3D
            | MeshTextureSelectors3D => self.geometry_resources(op, kind, &args),
            SceneNode3D
            | GeometryStatus3D
            | GeometryError3D
            | Bounds3D
            | VectorDot3D
            | VectorAngle3D
            | VectorCross3D
            | VectorNormalized3D
            | PlaneHit3D
            | SubtreeBounds3D
            | Combine3D
            | NodeReference3D
            | ResolveSurfaceAnchor3D
            | ResolveNode3D
            | Prepare3D
            | Fragment3D
            | Mount3D
            | Attach3D
            | Repeat3D
            | RepeatRows3D
            | SliceInstanceTable3D
            | TableInstance3D
            | RandomInstanceTable3D => self.geometry_scene(op, kind, &args),
            PathContains
            | CanvasGradientEmpty
            | CanvasGradientStop
            | Matrix2D
            | TextureTransparent
            | CanvasPutImageRegion
            | CanvasImageUrl
            | CanvasFrameHandle
            | CanvasFrameTimestamp
            | CanvasFrameCutoff
            | CanvasPinSource
            | CanvasSourceItemSize
            | CanvasImageData
            | CanvasReadPixels
            | CanvasReadViewportPixels
            | CanvasDataUrl
            | CanvasSave
            | CanvasTextWidth
            | CanvasTextOutline
            | PathTransform
            | PathArc
            | PathTangentArc
            | PathLastPoint => self.geometry_canvas(op, kind, &args),
            TileCell
            | TileCellIndex
            | TileVisibilityPath
            | TileVisibleCells
            | TileFogTexture
            | TileLineOfSight
            | TileFindPath
            | TileFindLinkedPath
            | TileCheckStageRoute
            | TileFindStageRoute
            | TileFlowField
            | TilePlanTraffic
            | TileReachCosts
            | PlanNavigationTraffic3D
            | FindNavigationPath3D
            | NearestReachableWaypoint3D
            | TileMoveBox
            | TileContactCell
            | TileBoxClear => self.geometry_tiles(op, kind, &args),
            TextureRgba8
            | TexturePixel
            | TextureRgbaBytes
            | VolumeRgba8
            | PrepareInstanceTable3D
            | Point
            | Point3D
            | Vector3D => self.geometry_values(op, kind, &args),
            RayHit3D | RayHitAll3D | HitInstance3D | HitInstanceCamera3D | RayHitInstance3D
            | HitRow3D | HitSubset3D | HitRowCamera3D | HitSubsetCamera3D | RayHitRow3D
            | RayHitSubset3D | PickInRect3D | PickInRectCamera3D | ClosestPoint3D
            | ClosestPointOn3D => self.geometry_picking(op, kind, &args),
            SphereCast3D
            | SphereOverlap3D
            | SphereSlide3D
            | SphereWalk3D
            | CapsuleCast3D
            | CapsuleSupports3D
            | CapsuleOverlap3D
            | CapsuleTriggerOverlap3D
            | CapsuleTriggerCrossings3D
            | CapsuleSlide3D
            | CapsuleWalk3D
            | CapsuleWalkResult3D
            | CapsuleWalkWithContacts3D => self.geometry_collision(op, kind, &args),
            Project3D
            | Unproject3D
            | ProjectCamera3D
            | UnprojectCamera3D
            | MapPosition3D
            | MapDirection3D
            | MapVector3D
            | NodePosition3D
            | NodeOrientation3D
            | NodeScale3D
            | NodeTransform3D
            | PathLength3D
            | PathPosition3D
            | PathTangent3D
            | SceneInstance3D
            | SceneInstanceCamera3D
            | SceneInstanceOrbit3D
            | Vector
            | IdentityTransform3D => self.geometry_projection(op, kind, &args),
            BasisTransform3D
            | TrsTransform3D
            | ComposeTransform3D
            | InverseTransform3D
            | InvertibleTransform3D
            | DeterminantTransform3D
            | MapPointTransform3D
            | MapVectorTransform3D
            | MapNormalTransform3D
            | Identity
            | Translation
            | Rotation
            | Scale
            | Compose
            | Around
            | MapPoint
            | Inverse2D
            | IsInvertible2D
            | IsNonsingular2D
            | MapVector
            | UnmapDirection2D
            | PickCamera3D
            | HitCamera3D
            | HitAllCamera3D
            | Pick3D
            | Hit3D
            | HitAll3D => self.geometry_transforms(op, kind, &args),
        }
    }

    fn instance_pose(fields: &[Parameter]) -> TokenStream {
        let field = |name, default| scene_field(fields, name, "row", default);
        let position = field("position", quote!(defaults.position));
        let scale = field("scale", quote!(defaults.scale));
        let rotation = field("rotation", quote!(defaults.rotation));
        let orientation = if fields.iter().any(|field| field.name == "orientation") {
            quote!(::core::option::Option::Some(row.orientation))
        } else {
            quote!(::core::option::Option::None)
        };
        quote!(position: #position, scale: #scale, rotation: #rotation, orientation: #orientation,)
    }

    fn optional_layers(tail: &[TokenStream]) -> TokenStream {
        tail.first().map_or_else(
            || quote!(::core::option::Option::None),
            |mask| quote!(::core::option::Option::Some(#mask)),
        )
    }

    fn query_model(
        &self,
        op: OperationRef<'a>,
        kind: GeometryFunction,
        model: &TokenStream,
        cameras_only: bool,
    ) -> Result<TokenStream, String> {
        let ty = value_type(self.operand(op, 0)?)?;
        if ty == Type::SceneModel3D {
            return Ok::<TokenStream, String>(quote!((#model)));
        }
        Ok(project_scene_objects(
            model,
            &ty,
            self.scene_record_fields(&ty),
            self.records,
            cameras_only,
            kind == GeometryFunction::Fragment3D,
            kind == GeometryFunction::Prepare3D,
        ))
    }
}
