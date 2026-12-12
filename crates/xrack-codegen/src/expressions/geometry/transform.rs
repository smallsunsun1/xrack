//! Generate transform operations from typed geometry operands.

use crate::{Generator, GeometryFunction, OperationRef, TokenStream, quote};
impl<'a> Generator<'a> {
    pub(super) fn geometry_rotation(
        &self,
        kind: GeometryFunction,
        args: &[TokenStream],
    ) -> Result<TokenStream, String> {
        use GeometryFunction::*;
        Ok(match (kind, args) {
            (GridIndices3D, [columns, count]) => {
                quote!(::xrack_runtime::scene3d::grid_indices(#columns, #count))
            }
            (QuaternionIdentity, []) => quote!(::xrack_runtime::Quaternion3D::IDENTITY),
            (QuaternionNew, [x, y, z, w]) => {
                quote!(::xrack_runtime::Quaternion3D::new(#x, #y, #z, #w))
            }
            (QuaternionAxisAngle, [axis, degrees]) => {
                quote!(::xrack_runtime::Quaternion3D::from_axis_angle(#axis, #degrees))
            }
            (QuaternionEuler, [angles]) => {
                quote!(::xrack_runtime::Quaternion3D::from_euler(#angles))
            }
            (QuaternionLookRotation, [forward, up @ ..]) => {
                let up = up
                    .first()
                    .cloned()
                    .unwrap_or_else(|| quote!(::xrack_runtime::Vector3D::new(0.0, 1.0, 0.0)));
                quote!(::xrack_runtime::Quaternion3D::look_rotation(#forward, #up))
            }
            (QuaternionLookAt, [from, target, up @ ..]) => {
                let up = up
                    .first()
                    .cloned()
                    .unwrap_or_else(|| quote!(::xrack_runtime::Vector3D::new(0.0, 1.0, 0.0)));
                quote!(::xrack_runtime::Quaternion3D::look_at(#from, #target, #up))
            }
            (QuaternionCompose, [first, next]) => quote!((#first).then(#next)),
            (QuaternionInverse, [rotation]) => quote!((#rotation).inverse()),
            (QuaternionSlerp, [from, to, progress]) => {
                quote!((#from).slerp(#to, #progress))
            }
            (QuaternionRotate, [rotation, vector]) => quote!((#rotation).rotate(#vector)),
            (QuaternionTrack, [keys]) => quote! {
                __XR_SCENE_PROJECTIONS.with(|cache| cache.rotation_track(&(#keys), |key| {
                    ::core::option::Option::Some((key.time, key.orientation))
                }))
            },
            (QuaternionTrackKeys, keys) => {
                let (pairs, remainder) = keys.as_chunks::<2>();
                if pairs.is_empty() || !remainder.is_empty() {
                    return Err("invalid rotation track key pairs".into());
                }
                let pairs = pairs
                    .iter()
                    .map(|[time, orientation]| quote!((#time, #orientation)));
                quote!(::xrack_runtime::RotationTrack3D::new(
                    ::std::vec![#(#pairs),*]
                ))
            }
            (QuaternionSample, [track, time]) => quote!((#track).sample(#time)),

            _ => return Err("invalid geometry operands".into()),
        })
    }

    pub(super) fn geometry_transforms(
        &self,
        op: OperationRef<'a>,
        kind: GeometryFunction,
        args: &[TokenStream],
    ) -> Result<TokenStream, String> {
        use GeometryFunction::*;
        Ok(match (kind, args) {
            (BasisTransform3D, [origin, x, y, z]) => {
                quote!(::xrack_runtime::Transform3D::from_basis(#origin, #x, #y, #z))
            }
            (TrsTransform3D, [position, orientation, scale]) => {
                quote!(::xrack_runtime::Transform3D::from_trs(#position, #orientation, #scale))
            }
            (ComposeTransform3D, [a, b]) => quote!((#a).then(#b)),
            (InverseTransform3D, [transform, fallback]) => {
                quote!((#transform).inverse().unwrap_or(#fallback))
            }
            (InvertibleTransform3D, [transform]) => quote!((#transform).is_invertible()),
            (DeterminantTransform3D, [transform]) => quote!((#transform).determinant()),
            (MapPointTransform3D, [transform, point]) => {
                quote!((#transform).map_point(#point))
            }
            (MapVectorTransform3D, [transform, vector]) => {
                quote!((#transform).map_vector(#vector))
            }
            (MapNormalTransform3D, [transform, normal, fallback]) => {
                quote!((#transform).map_normal(#normal).unwrap_or(#fallback))
            }
            (Identity, []) => quote!(::xrack_runtime::Transform2D::IDENTITY),
            (Translation, [x, y]) => {
                quote!(::xrack_runtime::Transform2D::translation(#x, #y))
            }
            (Rotation, [degrees]) => {
                quote!(::xrack_runtime::Transform2D::rotation(#degrees))
            }
            (Scale, [x, y]) => quote!(::xrack_runtime::Transform2D::scale(#x, #y)),
            (Compose, [a, b]) => quote!((#a).then(#b)),
            (Around, [transform, point]) => quote!((#transform).around(#point)),
            (MapPoint, [transform, point]) => quote!((#transform).map_point(#point)),
            (Inverse2D, [transform]) => quote!((#transform).inverse().unwrap_or_default()),
            (IsInvertible2D, [transform]) => quote!((#transform).inverse().is_some()),
            (IsNonsingular2D, [transform]) => quote!((#transform).is_nonsingular()),
            (MapVector, [transform, vector]) => quote!((#transform).map_vector(#vector)),
            (UnmapDirection2D, [transform, vector]) => {
                quote!((#transform).unmap_direction(#vector))
            }
            (
                PickCamera3D | HitCamera3D | HitAllCamera3D,
                [model, camera, viewport, pointer, layers @ ..],
            ) => {
                let query = match kind {
                    HitAllCamera3D => quote!(hit_all_camera),
                    HitCamera3D => quote!(hit_camera),
                    _ => quote!(pick_camera),
                };
                let objects = self.query_model(op, kind, model, false)?;
                let layers = Self::optional_layers(layers);
                quote!(::xrack_runtime::scene3d::#query(&#objects, &(#camera), #viewport, #pointer, #layers))
            }
            (
                Pick3D | Hit3D | HitAll3D,
                [model, yaw, pitch, distance, viewport, pointer, layers @ ..],
            ) => {
                let query = match kind {
                    HitAll3D => quote!(hit_all_objects),
                    Hit3D => quote!(hit_model),
                    _ => quote!(pick_model),
                };
                let objects = self.query_model(op, kind, model, false)?;
                let layers = Self::optional_layers(layers);
                quote!(::xrack_runtime::scene3d::#query(&#objects, #yaw, #pitch, #distance, #viewport, #pointer, #layers))
            }

            _ => return Err("invalid geometry operands".into()),
        })
    }
}
