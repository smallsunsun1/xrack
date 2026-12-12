//! Generate query operations from typed geometry operands.

use crate::{Generator, GeometryFunction, OperationRef, TokenStream, quote};
impl<'a> Generator<'a> {
    pub(super) fn geometry_projection(
        &self,
        op: OperationRef<'a>,
        kind: GeometryFunction,
        args: &[TokenStream],
    ) -> Result<TokenStream, String> {
        use GeometryFunction::*;
        Ok(match (kind, args) {
            (Project3D, [yaw, pitch, distance, viewport, point]) => {
                quote!(::xrack_runtime::scene3d::project(#yaw, #pitch, #distance, #viewport, #point))
            }
            (Unproject3D, [yaw, pitch, distance, viewport, point, depth, fallback]) => {
                quote!(::xrack_runtime::scene3d::unproject(#yaw, #pitch, #distance, #viewport, #point, #depth, #fallback))
            }
            (ProjectCamera3D, [model, camera, viewport, point]) => {
                let objects = self.query_model(op, kind, model, true)?;
                quote!(::xrack_runtime::scene3d::project_camera(&#objects, &(#camera), #viewport, #point))
            }
            (UnprojectCamera3D, [model, camera, viewport, point, depth, fallback]) => {
                let objects = self.query_model(op, kind, model, true)?;
                quote!(::xrack_runtime::scene3d::unproject_camera(&#objects, &(#camera), #viewport, #point, #depth, #fallback))
            }
            (
                kind @ (MapPosition3D | MapDirection3D | MapVector3D),
                [model, from, to, value, fallback],
            ) => {
                let objects = self.query_model(op, kind, model, true)?;
                let method = match kind {
                    MapPosition3D => quote!(map_position),
                    MapDirection3D => quote!(map_direction),
                    _ => quote!(map_vector),
                };
                quote!((#objects).#method(&(#from), &(#to), #value).unwrap_or(#fallback))
            }
            (
                kind @ (NodePosition3D | NodeOrientation3D | NodeScale3D | NodeTransform3D),
                [model, node, fallback],
            ) => {
                let objects = self.query_model(op, kind, model, true)?;
                let method = match kind {
                    NodePosition3D => quote!(node_position),
                    NodeOrientation3D => quote!(node_orientation),
                    NodeTransform3D => quote!(node_transform),
                    _ => quote!(node_scale),
                };
                quote!((#objects).#method(&(#node)).unwrap_or(#fallback))
            }
            (PathLength3D, [model, path]) => {
                quote!((#model).path_length(&(#path)))
            }
            (kind @ (PathPosition3D | PathTangent3D), [model, path, progress, fallback]) => {
                let method = if kind == PathPosition3D {
                    quote!(path_position)
                } else {
                    quote!(path_tangent)
                };
                quote!((#model).#method(&(#path), #progress).unwrap_or(#fallback))
            }
            (SceneInstance3D, [model, row, node, instance]) => {
                let objects = self.query_model(op, kind, model, false)?;
                quote!((#objects).instance([#row, #node, #instance]))
            }
            (SceneInstanceCamera3D, [model, camera, viewport, row, node, instance]) => {
                let objects = self.query_model(op, kind, model, false)?;
                quote!((#objects).instance_camera(&(#camera), #viewport, [#row, #node, #instance]))
            }
            (
                SceneInstanceOrbit3D,
                [model, yaw, pitch, distance, viewport, row, node, instance],
            ) => {
                let objects = self.query_model(op, kind, model, false)?;
                quote!((#objects).instance_orbit([#yaw, #pitch, #distance], #viewport, [#row, #node, #instance]))
            }
            (Vector, [x, y]) => quote!(::xrack_runtime::Vector2D::new(#x, #y)),
            (IdentityTransform3D, []) => quote!(::xrack_runtime::Transform3D::IDENTITY),

            _ => return Err("invalid geometry operands".into()),
        })
    }
    pub(super) fn geometry_picking(
        &self,
        op: OperationRef<'a>,
        kind: GeometryFunction,
        args: &[TokenStream],
    ) -> Result<TokenStream, String> {
        use GeometryFunction::*;
        Ok(match (kind, args) {
            (RayHit3D | RayHitAll3D, [model, origin, direction, distance, layers @ ..]) => {
                let query = if kind == RayHitAll3D {
                    quote!(ray_hit_all)
                } else {
                    quote!(ray_hit_model)
                };
                let objects = self.query_model(op, kind, model, false)?;
                let layers = Self::optional_layers(layers);
                quote!(::xrack_runtime::scene3d::#query(&#objects, #origin, #direction, #distance, #layers))
            }
            (
                HitInstance3D,
                [
                    model,
                    yaw,
                    pitch,
                    distance,
                    viewport,
                    pointer,
                    row,
                    node,
                    instance,
                    layers @ ..,
                ],
            ) => {
                let objects = self.query_model(op, kind, model, false)?;
                let layers = Self::optional_layers(layers);
                quote!(::xrack_runtime::scene3d::hit_instance(&#objects, [#yaw, #pitch, #distance],
                            #viewport, #pointer, [#row, #node, #instance], #layers))
            }
            (
                HitInstanceCamera3D,
                [
                    model,
                    camera,
                    viewport,
                    pointer,
                    row,
                    node,
                    instance,
                    layers @ ..,
                ],
            ) => {
                let objects = self.query_model(op, kind, model, false)?;
                let layers = Self::optional_layers(layers);
                quote!(::xrack_runtime::scene3d::hit_instance_camera(&#objects, &#camera,
                            #viewport, #pointer, [#row, #node, #instance], #layers))
            }
            (
                RayHitInstance3D,
                [
                    model,
                    origin,
                    direction,
                    distance,
                    row,
                    node,
                    instance,
                    layers @ ..,
                ],
            ) => {
                let objects = self.query_model(op, kind, model, false)?;
                let layers = Self::optional_layers(layers);
                quote!(::xrack_runtime::scene3d::ray_hit_instance(&#objects, #origin,
                            #direction, #distance, [#row, #node, #instance], #layers))
            }
            (
                HitRow3D | HitSubset3D,
                [
                    model,
                    yaw,
                    pitch,
                    distance,
                    viewport,
                    pointer,
                    selector,
                    layers @ ..,
                ],
            ) => {
                let objects = self.query_model(op, kind, model, false)?;
                let layers = Self::optional_layers(layers);
                let (function, selector) = if kind == HitRow3D {
                    (quote!(hit_row), quote!(#selector))
                } else {
                    (quote!(hit_subset), quote!(&(#selector).snapshot()))
                };
                quote!(::xrack_runtime::scene3d::#function(&#objects, [#yaw, #pitch, #distance],
                            #viewport, #pointer, #selector, #layers))
            }
            (
                HitRowCamera3D | HitSubsetCamera3D,
                [model, camera, viewport, pointer, selector, layers @ ..],
            ) => {
                let objects = self.query_model(op, kind, model, false)?;
                let layers = Self::optional_layers(layers);
                let (function, selector) = if kind == HitRowCamera3D {
                    (quote!(hit_row_camera), quote!(#selector))
                } else {
                    (quote!(hit_subset_camera), quote!(&(#selector).snapshot()))
                };
                quote!(::xrack_runtime::scene3d::#function(&#objects, &#camera,
                            #viewport, #pointer, #selector, #layers))
            }
            (
                RayHitRow3D | RayHitSubset3D,
                [model, origin, direction, distance, selector, layers @ ..],
            ) => {
                let objects = self.query_model(op, kind, model, false)?;
                let layers = Self::optional_layers(layers);
                let (function, selector) = if kind == RayHitRow3D {
                    (quote!(ray_hit_row), quote!(#selector))
                } else {
                    (quote!(ray_hit_subset), quote!(&(#selector).snapshot()))
                };
                quote!(::xrack_runtime::scene3d::#function(&#objects, #origin,
                            #direction, #distance, #selector, #layers))
            }
            (
                PickInRect3D,
                [
                    model,
                    yaw,
                    pitch,
                    distance,
                    viewport,
                    start,
                    end,
                    layers @ ..,
                ],
            ) => {
                let objects = self.query_model(op, kind, model, false)?;
                let layers = Self::optional_layers(layers);
                quote!(::xrack_runtime::scene3d::pick_in_rect(&#objects, #yaw, #pitch,
                            #distance, #viewport, [#start, #end], #layers))
            }
            (PickInRectCamera3D, [model, camera, viewport, start, end, layers @ ..]) => {
                let objects = self.query_model(op, kind, model, false)?;
                let layers = Self::optional_layers(layers);
                quote!(::xrack_runtime::scene3d::pick_in_rect_camera(&#objects, &#camera,
                            #viewport, [#start, #end], #layers))
            }
            (ClosestPoint3D, [model, origin, radius, layers @ ..])
            | (ClosestPointOn3D, [model, _, origin, radius, layers @ ..]) => {
                let objects = self.query_model(op, kind, model, false)?;
                let layers = Self::optional_layers(layers);
                if kind == ClosestPointOn3D {
                    let object_id = &args[1];
                    quote!(::xrack_runtime::scene3d::closest_point_on(&#objects, &#object_id, #origin, #radius, #layers))
                } else {
                    quote!(::xrack_runtime::scene3d::closest_point(&#objects, #origin, #radius, #layers))
                }
            }

            _ => return Err("invalid geometry operands".into()),
        })
    }
    pub(super) fn geometry_collision(
        &self,
        op: OperationRef<'a>,
        kind: GeometryFunction,
        args: &[TokenStream],
    ) -> Result<TokenStream, String> {
        use GeometryFunction::*;
        Ok(match (kind, args) {
            (SphereCast3D, [model, origin, direction, distance, radius, layers @ ..]) => {
                let objects = self.query_model(op, kind, model, false)?;
                let layers = Self::optional_layers(layers);
                quote!(::xrack_runtime::scene3d::sphere_cast(&#objects, #origin, #direction, #distance, #radius, #layers))
            }
            (SphereOverlap3D, [model, center, radius, layers @ ..]) => {
                let objects = self.query_model(op, kind, model, false)?;
                let layers = Self::optional_layers(layers);
                quote!(::xrack_runtime::scene3d::sphere_overlap(&#objects, #center, #radius, #layers))
            }
            (SphereSlide3D, [model, origin, displacement, radius, layers @ ..]) => {
                let objects = self.query_model(op, kind, model, false)?;
                let layers = Self::optional_layers(layers);
                quote!(::xrack_runtime::scene3d::sphere_slide(&#objects, #origin, #displacement, #radius, #layers))
            }
            (
                SphereWalk3D,
                [
                    model,
                    origin,
                    displacement,
                    radius,
                    step,
                    snap,
                    slope,
                    layers @ ..,
                ],
            ) => {
                let objects = self.query_model(op, kind, model, false)?;
                let layers = Self::optional_layers(layers);
                quote!(::xrack_runtime::scene3d::sphere_walk(
                    &#objects, #origin, #displacement,
                    ::xrack_runtime::scene3d::WalkOptions {
                        radius: #radius, step_height: #step, snap_distance: #snap, max_slope: #slope,
                    }, #layers,
                ))
            }
            (
                CapsuleCast3D,
                [
                    model,
                    origin,
                    direction,
                    distance,
                    radius,
                    height,
                    layers @ ..,
                ],
            ) => {
                let objects = self.query_model(op, kind, model, false)?;
                let layers = Self::optional_layers(layers);
                quote!(::xrack_runtime::scene3d::capsule_cast(&#objects, #origin, #direction, #distance, #radius, #height, #layers))
            }
            (
                CapsuleSupports3D,
                [
                    model,
                    origin,
                    depth,
                    radius,
                    height,
                    slope,
                    limit,
                    layers @ ..,
                ],
            ) => {
                let objects = self.query_model(op, kind, model, false)?;
                let layers = Self::optional_layers(layers);
                quote!(::xrack_runtime::scene3d::capsule_supports(
                    &#objects, #origin,
                    ::xrack_runtime::scene3d::CapsuleSupportOptions {
                        depth: #depth, radius: #radius, segment_height: #height, max_slope: #slope, limit: #limit,
                    },
                    #layers,
                ))
            }
            (CapsuleOverlap3D, [model, center, radius, height, layers @ ..]) => {
                let objects = self.query_model(op, kind, model, false)?;
                let layers = Self::optional_layers(layers);
                quote!(::xrack_runtime::scene3d::capsule_overlap(&#objects, #center, #radius, #height, #layers))
            }
            (CapsuleTriggerOverlap3D, [model, center, radius, height, layers @ ..]) => {
                let objects = self.query_model(op, kind, model, false)?;
                let layers = Self::optional_layers(layers);
                quote!(::xrack_runtime::scene3d::capsule_trigger_overlap(&#objects, #center, #radius, #height, #layers))
            }
            (CapsuleTriggerCrossings3D, [model, from, to, radius, height, layers @ ..]) => {
                let objects = self.query_model(op, kind, model, false)?;
                let layers = Self::optional_layers(layers);
                quote!(::xrack_runtime::scene3d::capsule_trigger_crossings(&#objects, #from, #to, #radius, #height, #layers))
            }
            (CapsuleSlide3D, [model, origin, displacement, radius, height, layers @ ..]) => {
                let objects = self.query_model(op, kind, model, false)?;
                let layers = Self::optional_layers(layers);
                quote!(::xrack_runtime::scene3d::capsule_slide(&#objects, #origin, #displacement, #radius, #height, #layers))
            }
            (
                kind @ (CapsuleWalk3D | CapsuleWalkResult3D | CapsuleWalkWithContacts3D),
                [
                    model,
                    origin,
                    displacement,
                    radius,
                    height,
                    step,
                    snap,
                    slope,
                    layers @ ..,
                ],
            ) => {
                let objects = self.query_model(op, kind, model, false)?;
                let layers = Self::optional_layers(layers);
                let walk = match kind {
                    CapsuleWalk3D => quote!(capsule_walk),
                    CapsuleWalkWithContacts3D => quote!(capsule_walk_with_contacts),
                    _ => quote!(capsule_walk_result),
                };
                quote!(::xrack_runtime::scene3d::#walk(
                    &#objects, #origin, #displacement, #height,
                    ::xrack_runtime::scene3d::WalkOptions {
                        radius: #radius, step_height: #step, snap_distance: #snap, max_slope: #slope,
                    }, #layers,
                ))
            }

            _ => return Err("invalid geometry operands".into()),
        })
    }
}
