use super::*;
use xrack_syntax::builtins::PhysicsFunction::*;

pub(super) fn collider(
    kind: PhysicsFunction,
    inputs: &[Value],
    program: &Program,
) -> Result<Value> {
    Ok(match inputs {
        [
            Value::PhysicsWorld3D(world),
            Value::Point3D(center),
            Value::Vector3D(rotation),
            Value::RecordList(shapes),
            tail @ ..,
        ] => {
            let shapes =
                xrack_runtime::PhysicsCollider3D::from_records_with_meshes(shapes, |key| {
                    program.scene_assets.meshes.get(key).cloned()
                });
            match (kind, tail) {
                (
                    AddBody,
                    [
                        Value::Float(mass),
                        Value::Float(friction),
                        Value::Float(restitution),
                    ],
                ) => world
                    .add_body(*center, *rotation, shapes, *mass, *friction, *restitution)
                    .into(),
                (AddKinematicBody, [Value::Float(friction), Value::Float(restitution)]) => world
                    .add_kinematic_body(*center, *rotation, shapes, *friction, *restitution)
                    .into(),
                (AddTrigger, []) => world.add_trigger(*center, *rotation, shapes).into(),
                (
                    ShapeCast,
                    [
                        Value::Vector3D(direction),
                        Value::Float(distance),
                        Value::Int(mask),
                        Value::Int(ignore),
                        Value::Bool(sensors),
                    ],
                ) => world
                    .shape_cast(
                        *center,
                        *rotation,
                        shapes,
                        *direction,
                        *distance,
                        xrack_runtime::PhysicsQueryFilter3D::new(*mask, *ignore, *sensors),
                    )
                    .into(),
                _ => return Err(evaluation("invalid compound physics argument count")),
            }
        }
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn create(kind: PhysicsFunction, inputs: &[Value]) -> Result<Value> {
    Ok(match (kind, inputs) {
        (New, [Value::Vector3D(gravity), Value::Float(timestep)]) => {
            xrack_runtime::PhysicsWorld3D::new(*gravity, *timestep).into()
        }
        (
            AddBox,
            [
                Value::PhysicsWorld3D(world),
                Value::Point3D(center),
                Value::Vector3D(size),
                Value::Float(mass),
                Value::Float(friction),
                Value::Float(restitution),
            ],
        ) => world
            .add_box(*center, *size, *mass, *friction, *restitution)
            .into(),
        (
            AddSphere,
            [
                Value::PhysicsWorld3D(world),
                Value::Point3D(center),
                Value::Float(radius),
                Value::Float(mass),
                Value::Float(friction),
                Value::Float(restitution),
            ],
        ) => world
            .add_sphere(*center, *radius, *mass, *friction, *restitution)
            .into(),
        (
            AddKinematicBox,
            [
                Value::PhysicsWorld3D(world),
                Value::Point3D(center),
                Value::Vector3D(size),
                Value::Vector3D(rotation),
                Value::Float(friction),
                Value::Float(restitution),
            ],
        ) => world
            .add_kinematic_box(*center, *size, *rotation, *friction, *restitution)
            .into(),
        (
            AddBoxTrigger,
            [
                Value::PhysicsWorld3D(world),
                Value::Point3D(center),
                Value::Vector3D(size),
                Value::Vector3D(rotation),
            ],
        ) => world.add_box_trigger(*center, *size, *rotation).into(),
        (
            SetCollisionFilter,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Int(group),
                Value::Int(ignore_groups),
            ],
        ) => world
            .set_collision_filter(*body, *group, *ignore_groups)
            .into(),
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn motion(kind: PhysicsFunction, inputs: &[Value]) -> Result<Value> {
    Ok(match (kind, inputs) {
        (Position, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.position(*body).into()
        }
        (Rotation, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.rotation(*body).into()
        }
        (Orientation, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.orientation(*body).into()
        }
        (IsDynamic, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.is_dynamic(*body).into()
        }
        (Velocity, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.velocity(*body).into()
        }
        (Remove, [Value::PhysicsWorld3D(world), Value::Int(body)]) => world.remove(*body).into(),
        (
            kind @ (ApplyImpulse | ApplyForce | ApplyTorque | ApplyTorqueImpulse
            | SetLinearVelocity | SetAngularVelocity),
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Vector3D(value),
            ],
        ) => match kind {
            ApplyImpulse => world.apply_impulse(*body, *value),
            ApplyForce => world.apply_force(*body, *value),
            ApplyTorque => world.apply_torque(*body, *value),
            ApplyTorqueImpulse => world.apply_torque_impulse(*body, *value),
            SetLinearVelocity => world.set_linear_velocity(*body, *value),
            SetAngularVelocity => world.set_angular_velocity(*body, *value),
            _ => return Err(evaluation("invalid rigid body vector operation")),
        }
        .into(),
        (
            kind @ (ApplyForceAt | ApplyImpulseAt),
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Vector3D(value),
                Value::Point3D(point),
            ],
        ) => if kind == ApplyForceAt {
            world.apply_force_at(*body, *value, *point)
        } else {
            world.apply_impulse_at(*body, *value, *point)
        }
        .into(),
        (
            SetContinuousLoad,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Vector3D(force),
                Value::Vector3D(torque),
            ],
        ) => world.set_continuous_load(*body, *force, *torque).into(),
        (
            ResetBody,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Point3D(center),
                Value::Vector3D(rotation),
            ],
        ) => world.reset_body(*body, *center, *rotation).into(),
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn batch(kind: PhysicsFunction, inputs: &[Value]) -> Result<Value> {
    Ok(match (kind, inputs) {
        (DriveBodies, [Value::PhysicsWorld3D(world), Value::RecordList(bodies)]) => {
            let targets = bodies
                .model()
                .snapshot()
                .into_iter()
                .map(|row| {
                    let (
                        Some(Value::Int(body)),
                        Some(Value::Bool(kinematic)),
                        Some(Value::Point3D(position)),
                        Some(Value::Quaternion3D(orientation)),
                    ) = (
                        row.field("body"),
                        row.field("kinematic"),
                        row.field("position"),
                        row.field("orientation"),
                    )
                    else {
                        return Err(evaluation("invalid rigid body drive record"));
                    };
                    Ok(xrack_runtime::PhysicsBodyDrive3D {
                        body: *body,
                        kinematic: *kinematic,
                        position: *position,
                        orientation: *orientation,
                    })
                })
                .collect::<Result<Vec<_>>>()?;
            world.drive_bodies(&targets).into()
        }
        (RestoreMotion, [Value::PhysicsWorld3D(world), Value::RecordList(bodies)]) => {
            let motions = bodies
                .model()
                .snapshot()
                .into_iter()
                .map(|row| {
                    let (
                        Some(Value::Int(body)),
                        Some(Value::Point3D(position)),
                        Some(Value::Quaternion3D(orientation)),
                        Some(Value::Vector3D(velocity)),
                        Some(Value::Vector3D(angular_velocity)),
                    ) = (
                        row.field("body"),
                        row.field("position"),
                        row.field("orientation"),
                        row.field("velocity"),
                        row.field("angular-velocity"),
                    )
                    else {
                        return Err(evaluation("invalid rigid body motion record"));
                    };
                    Ok(xrack_runtime::PhysicsBodyMotion3D {
                        body: *body,
                        position: *position,
                        orientation: *orientation,
                        velocity: *velocity,
                        angular_velocity: *angular_velocity,
                    })
                })
                .collect::<Result<Vec<_>>>()?;
            world.restore_motion(&motions).into()
        }
        (
            WarpBody,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Point3D(center),
                Value::Quaternion3D(rotation_delta),
                tail @ ..,
            ],
        ) => match tail {
            [] => world.warp_body(*body, *center, *rotation_delta),
            [Value::Point3D(arrival)] => {
                world.warp_body_through(*body, *center, *rotation_delta, *arrival)
            }
            _ => return Err(evaluation("invalid warp arrival point")),
        }
        .into(),
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn mass(kind: PhysicsFunction, inputs: &[Value]) -> Result<Value> {
    Ok(match (kind, inputs) {
        (
            SetMass,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Float(mass),
            ],
        ) => world.set_mass(*body, *mass).into(),
        (
            SetDensity,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Float(density),
            ],
        ) => world.set_density(*body, *density).into(),
        (SetDefaultDensity, [Value::PhysicsWorld3D(world), Value::Float(density)]) => {
            world.set_default_density(*density).into()
        }
        (DefaultDensity, [Value::PhysicsWorld3D(world)]) => world.default_density().into(),
        (UseDefaultDensity, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.use_default_density(*body).into()
        }
        (
            SetMassProperties,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Float(mass),
                Value::Point3D(center),
                Value::Vector3D(inertia),
                Value::Vector3D(rotation),
            ],
        ) => world
            .set_mass_properties(*body, *mass, *center, *inertia, *rotation)
            .into(),
        (
            SetInertiaMatrix,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Float(mass),
                Value::Point3D(center),
                Value::Vector3D(x),
                Value::Vector3D(y),
                Value::Vector3D(z),
            ],
        ) => world
            .set_inertia_matrix(*body, *mass, *center, *x, *y, *z)
            .into(),
        (Mass, [Value::PhysicsWorld3D(world), Value::Int(body)]) => world.mass(*body).into(),
        (CenterOfMass, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.center_of_mass(*body).into()
        }
        (LocalCenterOfMass, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.local_center_of_mass(*body).into()
        }
        (PrincipalInertia, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.principal_inertia(*body).into()
        }
        (
            InertiaColumn,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Int(column),
            ],
        ) => world.inertia_column(*body, *column).into(),
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn properties(kind: PhysicsFunction, inputs: &[Value]) -> Result<Value> {
    Ok(match (kind, inputs) {
        (
            SetMaterial,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Float(stick),
                Value::Float(slide),
                Value::Float(bounce),
            ],
        ) => world.set_material(*body, *stick, *slide, *bounce).into(),
        (StaticFriction, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.static_friction(*body).into()
        }
        (DynamicFriction, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.dynamic_friction(*body).into()
        }
        (Restitution, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.restitution(*body).into()
        }
        (
            SetDamping,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Float(linear),
                Value::Float(angular),
            ],
        ) => world.set_damping(*body, *linear, *angular).into(),
        (
            SetGravityScale,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Float(scale),
            ],
        ) => world.set_gravity_scale(*body, *scale).into(),
        (SetCcdSubsteps, [Value::PhysicsWorld3D(world), Value::Int(maximum)]) => {
            world.set_ccd_substeps(*maximum).into()
        }
        (CcdSubsteps, [Value::PhysicsWorld3D(world)]) => world.ccd_substeps().into(),
        (
            SetBodyCcd,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Bool(enabled),
            ],
        ) => world.set_body_ccd(*body, *enabled).into(),
        (BodyCcd, [Value::PhysicsWorld3D(world), Value::Int(body)]) => world.body_ccd(*body).into(),
        (
            SetSoftCcd,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Float(distance),
            ],
        ) => world.set_soft_ccd(*body, *distance).into(),
        (SoftCcd, [Value::PhysicsWorld3D(world), Value::Int(body)]) => world.soft_ccd(*body).into(),
        (SetLengthUnit, [Value::PhysicsWorld3D(world), Value::Float(length)]) => {
            world.set_length_unit(*length).into()
        }
        (LengthUnit, [Value::PhysicsWorld3D(world)]) => world.length_unit().into(),
        (SetGravity, [Value::PhysicsWorld3D(world), Value::Vector3D(gravity)]) => {
            world.set_gravity(*gravity).into()
        }
        (Gravity, [Value::PhysicsWorld3D(world)]) => world.gravity().into(),
        (UseCharacterWorldGravity, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.use_character_world_gravity(*body).into()
        }
        (CharacterGravity, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_gravity(*body).into()
        }
        (
            SetAxisLocks,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Int(linear),
                Value::Int(angular),
            ],
        ) => world.set_axis_locks(*body, *linear, *angular).into(),
        (ClearForces, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.clear_forces(*body).into()
        }
        (AngularVelocity, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.angular_velocity(*body).into()
        }
        (IsSleeping, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.is_sleeping(*body).into()
        }
        _ => return Err(invalid_operands()),
    })
}
