//! Generate Rust expressions for physics.

use crate::{
    ExpressionContext, Generator, OperationRef, PhysicsFunction, TokenStream, ident,
    physics_shape_fields, quote, scene_field, value_type,
};
impl<'a> Generator<'a> {
    pub(super) fn emit_spatial_batch(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
        value: &str,
    ) -> Result<TokenStream, String> {
        let arg = |i| self.expr_in(self.operand(op, i)?, context);
        let (rows, world, axis, probe) = (arg(0)?, arg(1)?, arg(2)?, arg(3)?);
        let (mask, ignore, sensors) = (arg(4)?, arg(5)?, arg(6)?);
        let empty = op.attr("predicate")? == "empty";
        let field = ident(value);
        let filter = quote!(::xrack_runtime::PhysicsQueryFilter3D::new(#mask,#ignore,#sensors));
        let ty = value_type(self.operand(op, 3)?)?;
        let call = if ty == crate::Type::Float {
            quote!((#world).agent_ray_count(&__xr_centers,#axis,#probe,#filter,#empty))
        } else {
            let [position, size, angles, mesh] =
                physics_shape_fields(self.scene_record_fields(&ty));
            quote!((#world).agent_overlap_count(&__xr_centers,#axis,
                ::xrack_runtime::PhysicsCollider3D::prepare(&(#probe), |shape| {
                    ::xrack_runtime::PhysicsShape3D::new_with_mesh(
                        &shape.shape, #position, #size, #angles, &#mesh, __xr_scene_mesh,
                    )
                }),#filter,#empty))
        };
        Ok(quote!({
            let __xr_centers: ::std::vec::Vec<::xrack_runtime::Point3D> =
                (#rows).into_snapshot().into_iter().map(|row|row.#field).collect();
            if __xr_centers.is_empty() {0i64} else {#call}
        }))
    }

    pub(crate) fn emit_physics_function(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
        value: &str,
        snapshot: bool,
    ) -> Result<TokenStream, String> {
        let receiver = context.receiver;
        let arg = |i| self.expr_in(self.operand(op, i)?, context);

        let kind = PhysicsFunction::parse(value).ok_or("unknown physics function")?;
        let mut args = (0..op.operand_count())
            .map(arg)
            .collect::<Result<Vec<_>, _>>()?;
        let group_index = match (kind, args.len()) {
            (PhysicsFunction::SyncScene | PhysicsFunction::SyncOwnedScene, 4) => Some(3),
            (
                PhysicsFunction::SyncBodies
                | PhysicsFunction::SyncOwnedBodies
                | PhysicsFunction::BodyById
                | PhysicsFunction::JointById,
                3,
            ) => Some(2),
            _ => None,
        };
        if let Some(index) = group_index {
            let group = &args[index];
            args[index] = quote!(&(#group));
        }
        if kind.syncs_body_declarations() {
            let ty = value_type(self.operand(op, 1)?)?;
            let fields = self.scene_record_fields(&ty);
            let shapes = fields
                .iter()
                .find(|field| field.name == "shapes")
                .ok_or("missing body collision shapes")?;
            let [position, size, angles, mesh] =
                physics_shape_fields(self.scene_record_fields(&shapes.ty));
            let body_kind = ident("body-kind");
            let rotation = scene_field(
                fields,
                "rotation",
                "row",
                quote!(::xrack_runtime::Vector3D::default()),
            );
            let has_field = |name| fields.iter().any(|field| field.name == name);
            let orientation = if has_field("orientation") {
                quote!(::core::option::Option::Some(row.orientation))
            } else {
                quote!(::core::option::Option::None)
            };
            let optional_pair = |first, second, first_default, second_default| {
                if has_field(first) || has_field(second) {
                    let first = scene_field(fields, first, "row", first_default);
                    let second = scene_field(fields, second, "row", second_default);
                    quote!(::core::option::Option::Some((#first, #second)))
                } else {
                    quote!(::core::option::Option::None)
                }
            };
            let collision = optional_pair(
                "collision-layer",
                "collision-mask",
                quote!(1i64),
                quote!(4294967295i64),
            );
            let axis_locks = optional_pair(
                "linear-axis-lock",
                "angular-axis-lock",
                quote!(0i64),
                quote!(0i64),
            );
            let mass = scene_field(fields, "mass", "row", quote!(1.0));
            let friction = scene_field(fields, "friction", "row", quote!(0.5));
            let restitution = scene_field(fields, "restitution", "row", quote!(0.0));
            let model = args.get(1).ok_or("missing body declarations")?;
            args[1] = quote!((#model).inspect_rows(0, ::core::primitive::usize::MAX, |row| {
                        ::xrack_runtime::PhysicsBodySpec {
                            id: row.id.clone(),
                            kind: row.#body_kind.clone(),
                            position: row.position,
                            rotation: #rotation,
                            orientation: #orientation,
                            collision: #collision,
                            axis_locks: #axis_locks,
                            shapes: row.shapes.inspect_rows(0, ::core::primitive::usize::MAX, |shape| {
                                ::xrack_runtime::PhysicsShapeSpec {
                                    shape: shape.shape.clone(),
                                    position: #position,
                                    size: #size,
                                    angles: #angles,
                                    mesh: (#mesh).to_owned(),
                                }
                            }).1,
                            mass: #mass,
                            friction: #friction,
                            restitution: #restitution,
                        }
                    }).1);
            if kind.syncs_joint_declarations() {
                let ty = value_type(self.operand(op, 2)?)?;
                let fields = self.scene_record_fields(&ty);
                let joint_kind = ident("joint-kind");
                let first_anchor = ident("first-anchor");
                let second_anchor = ident("second-anchor");
                let rotation = |name| {
                    scene_field(
                        fields,
                        name,
                        "row",
                        quote!(::xrack_runtime::Vector3D::default()),
                    )
                };
                let bound = |name| {
                    if fields.iter().any(|field| field.name == name) {
                        let field = ident(name);
                        quote!(::core::option::Option::Some(row.#field))
                    } else {
                        quote!(::core::option::Option::None)
                    }
                };
                let first_rotation = rotation("first-rotation");
                let second_rotation = rotation("second-rotation");
                let min = bound("min");
                let max = bound("max");
                let model = args.get(2).ok_or("missing joint declarations")?;
                args[2] = quote!((#model).inspect_rows(0, ::core::primitive::usize::MAX, |row| {
                            ::xrack_runtime::PhysicsJointSpec {
                                id: row.id.clone(), kind: row.#joint_kind.clone(),
                                first: row.first.clone(), second: row.second.clone(),
                                first_anchor: row.#first_anchor, second_anchor: row.#second_anchor,
                                first_rotation: #first_rotation, second_rotation: #second_rotation,
                                min: #min, max: #max,
                            }
                        }).1);
            }
            args.push(quote!(__xr_scene_mesh));
        } else if matches!(kind, PhysicsFunction::BodyById | PhysicsFunction::JointById) {
            let id = args.get(1).ok_or("missing physics declaration id")?;
            args[1] = quote!(&(#id));
        } else if kind.uses_shape_list() {
            let ty = value_type(self.operand(op, 3)?)?;
            let schema = self.scene_record_fields(&ty);
            let model = args.get(3).ok_or("missing collision shapes")?;
            let [position, size, angles, mesh] = physics_shape_fields(schema);
            args[3] = quote!(::xrack_runtime::PhysicsCollider3D::prepare(&(#model), |shape| {
                ::xrack_runtime::PhysicsShape3D::new_with_mesh(
                    &shape.shape, #position, #size, #angles, &#mesh, __xr_scene_mesh,
                )
            }));
            if let Some(filter_offset) = kind.query_filter_offset() {
                let filter_args = args.split_off(filter_offset);
                args.push(quote!(::xrack_runtime::PhysicsQueryFilter3D::new(#(#filter_args),*)));
            }
        }
        if let Some(limit) = op.integer_attribute("xr.count_limit") {
            return match (kind, args.as_slice()) {
                (PhysicsFunction::ShapeOverlap, [world, center, rotation, shapes, filter]) => Ok(
                    quote!((#world).shape_overlap_count(#center, #rotation, #shapes, #filter, #limit)),
                ),
                (
                    PhysicsFunction::ShapeCastAll,
                    [world, center, rotation, shapes, direction, distance, filter],
                ) => Ok(
                    quote!((#world).shape_cast_count(#center, #rotation, #shapes, (#direction, #distance), #filter, #limit)),
                ),
                (
                    PhysicsFunction::RayCastAll,
                    [world, origin, direction, distance, mask, ignore, sensors],
                ) => Ok(
                    quote!((#world).ray_cast_count(#origin, #direction, #distance,
                        ::xrack_runtime::PhysicsQueryFilter3D::new(#mask, #ignore, #sensors), #limit)),
                ),
                _ => Err("invalid spatial count operation".into()),
            };
        }
        Ok(if kind == PhysicsFunction::SightExposure {
            let [
                world,
                origin,
                forward,
                fov,
                distance,
                samples,
                mask,
                ignore,
                target,
            ] = args.as_slice()
            else {
                return Err("invalid sight exposure arguments".into());
            };
            quote!({
                let __xr_samples = #samples;
                if __xr_samples.len() > ::xrack_runtime::MAX_PHYSICS_SIGHT_SAMPLES {
                    0.0
                } else {
                    (#world).sight_exposure(
                        #origin, #forward, [#fov, #distance],
                        __xr_samples.snapshot().into_iter().map(
                            |row| ::xrack_runtime::PhysicsSightSample3D {
                                position: row.position,
                                weight: row.weight,
                            }),
                        ::xrack_runtime::PhysicsQueryFilter3D::new(#mask, #ignore, false),
                        #target,
                    )
                }
            })
        } else if kind == PhysicsFunction::ApplyBuoyancy {
            quote!({
                let (__xr_world, __xr_body, center, size, density, drag, flow, __xr_samples) =
                    (#(#args),*);
                if __xr_samples.len() > ::xrack_runtime::MAX_BUOYANCY_SAMPLES {
                    -1.0
                } else {
                    __xr_world.apply_buoyancy(
                        __xr_body,
                        ::xrack_runtime::PhysicsFluid3D { center, size, density, drag, flow },
                        __xr_samples.snapshot().into_iter().map(
                            |row| ::xrack_runtime::PhysicsBuoyancySample3D {
                                position: row.position, height: row.height, volume: row.volume,
                            }),
                    )
                }
            })
        } else if kind == PhysicsFunction::DriveBodies {
            quote!({
                let (__xr_world, __xr_bodies) = (#(#args),*);
                let __xr_targets = __xr_bodies.snapshot().into_iter().map(|row| {
                    ::xrack_runtime::PhysicsBodyDrive3D {
                        body: row.body,
                        kinematic: row.kinematic,
                        position: row.position,
                        orientation: row.orientation,
                    }
                }).collect::<::std::vec::Vec<_>>();
                __xr_world.drive_bodies(&__xr_targets)
            })
        } else if kind == PhysicsFunction::RestoreMotion {
            quote!({
                let (__xr_world, __xr_bodies) = (#(#args),*);
                let __xr_motions: ::std::vec::Vec<_> = __xr_bodies.snapshot().into_iter().map(|row| {
                    ::xrack_runtime::PhysicsBodyMotion3D {
                        body: row.body,
                        position: row.position,
                        orientation: row.orientation,
                        velocity: row.velocity,
                        angular_velocity: row.angular_velocity,
                    }
                }).collect();
                __xr_world.restore_motion(&__xr_motions)
            })
        } else if kind == PhysicsFunction::SetForceFields {
            quote!({
                let (__xr_world, __xr_fields) = (#(#args),*);
                __xr_fields.len() <= ::xrack_runtime::MAX_PHYSICS_FORCE_FIELDS
                    && __xr_world.set_force_fields(
                        __xr_fields.snapshot().into_iter().map(|row| {
                            ::xrack_runtime::PhysicsForceField3D {
                                center: row.center, size: row.size, rotation: row.rotation,
                                radius: row.radius, acceleration: row.acceleration,
                                attraction: row.attraction, drag: row.drag,
                                group_mask: row.group_mask, priority: row.priority,
                                replace_gravity: row.replace_gravity,
                            }
                        }),
                    )
            })
        } else if kind == PhysicsFunction::CaptureGroupMotion {
            let [world, group] = args.as_slice() else {
                return Err("invalid group motion capture arguments".into());
            };
            quote!(::xrack_runtime::VecModel::from((#world).capture_group_motion(&(#group))))
        } else if kind == PhysicsFunction::RestoreGroupMotion {
            let [world, group, tokens] = args.as_slice() else {
                return Err("invalid group motion restore arguments".into());
            };
            quote!((#world).restore_group_motion(&(#group), &(#tokens).snapshot()))
        } else if kind == PhysicsFunction::New {
            quote!(::xrack_runtime::PhysicsWorld3D::new(#(#args),*))
        } else if kind == PhysicsFunction::SyncOwnedBodies {
            let (world, inputs) = args.split_first().ok_or("missing owned physics world")?;
            quote!(#receiver.__state.__binding_lifetime.sync_owned_bodies(&(#world), #(#inputs),*))
        } else if kind == PhysicsFunction::SyncOwnedScene {
            let (world, inputs) = args.split_first().ok_or("missing owned physics world")?;
            quote!(#receiver.__state.__binding_lifetime.sync_owned_scene(&(#world), #(#inputs),*))
        } else {
            let (world, inputs) = args.split_first().ok_or("missing physics world")?;
            let method = if group_index.is_some() {
                ident(&format!("{}_in_group", kind.name().replace('-', "_")))
            } else if kind == PhysicsFunction::WarpBody && inputs.len() == 4 {
                ident("warp_body_through")
            } else {
                ident(&kind.name().replace('-', "_"))
            };
            let call = quote!((#world).#method(#(#inputs),*));
            if !snapshot && kind.result().list_item().is_some() {
                quote!(::xrack_runtime::VecModel::from(#call))
            } else {
                call
            }
        })
    }
}
