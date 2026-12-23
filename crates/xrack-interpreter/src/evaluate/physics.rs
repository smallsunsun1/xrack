use super::*;

pub(super) fn physics_function(
    kind: xrack_syntax::builtins::PhysicsFunction,
    inputs: &[Value],
    count_limit: Option<i64>,
    program: &Program,
    lifetime: &ComponentLifetime,
) -> Result<Value> {
    use xrack_syntax::builtins::PhysicsFunction::*;
    fn declaration_group(tail: &[Value]) -> Result<Option<&str>> {
        match tail {
            [] => Ok(None),
            [Value::String(group)] => Ok(Some(group.as_str())),
            _ => Err(evaluation("invalid physics group argument")),
        }
    }
    let value = match (kind, inputs) {
        (CaptureGroupMotion, [Value::PhysicsWorld3D(world), Value::String(group)]) => {
            Value::StringModel(world.capture_group_motion(group).into())
        }
        (RestoreGroupMotion, [Value::PhysicsWorld3D(world), Value::String(group), tokens]) => {
            let tokens = match tokens {
                Value::StringList(values) => std::borrow::Cow::Borrowed(values.as_slice()),
                Value::StringModel(model) => std::borrow::Cow::Owned(model.snapshot()),
                _ => return Err(evaluation("group motion requires [string] tokens")),
            };
            world.restore_group_motion(group, &tokens).into()
        }
        (
            SyncOwnedBodies,
            [
                Value::PhysicsWorld3D(world),
                Value::RecordList(bodies),
                Value::String(group),
            ],
        ) => lifetime
            .sync_owned_body_records(world, bodies, group, |key| {
                program.scene_assets.meshes.get(key).cloned()
            })
            .into(),
        (
            SyncOwnedScene,
            [
                Value::PhysicsWorld3D(world),
                Value::RecordList(bodies),
                Value::RecordList(joints),
                Value::String(group),
            ],
        ) => lifetime
            .sync_owned_scene_records(world, bodies, joints, group, |key| {
                program.scene_assets.meshes.get(key).cloned()
            })
            .into(),
        (
            SyncBodies,
            [
                Value::PhysicsWorld3D(world),
                Value::RecordList(bodies),
                tail @ ..,
            ],
        ) => world
            .sync_body_records(bodies, declaration_group(tail)?, |key| {
                program.scene_assets.meshes.get(key).cloned()
            })
            .into(),
        (
            SyncScene,
            [
                Value::PhysicsWorld3D(world),
                Value::RecordList(bodies),
                Value::RecordList(joints),
                tail @ ..,
            ],
        ) => world
            .sync_scene_records(bodies, joints, declaration_group(tail)?, |key| {
                program.scene_assets.meshes.get(key).cloned()
            })
            .into(),
        (JointById, [Value::PhysicsWorld3D(world), Value::String(id)]) => {
            world.joint_by_id(id).into()
        }
        (
            JointById,
            [
                Value::PhysicsWorld3D(world),
                Value::String(id),
                Value::String(group),
            ],
        ) => world.joint_by_id_in_group(id, group).into(),
        (BodyById, [Value::PhysicsWorld3D(world), Value::String(id)]) => {
            world.body_by_id(id).into()
        }
        (
            BodyById,
            [
                Value::PhysicsWorld3D(world),
                Value::String(id),
                Value::String(group),
            ],
        ) => world.body_by_id_in_group(id, group).into(),
        (RayCastAll | ShapeCastAll | ShapeOverlap, _) => {
            spatial_query(kind, inputs, program, count_limit)?.into_value()
        }
        (
            kind @ (AddBody | AddKinematicBody | AddTrigger | ShapeCast),
            [
                Value::PhysicsWorld3D(world),
                Value::Point3D(center),
                Value::Vector3D(rotation),
                Value::RecordList(shapes),
                tail @ ..,
            ],
        ) => {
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
        (
            kind @ (AddFixedJoint | AddSphericalJoint),
            [
                Value::PhysicsWorld3D(world),
                Value::Int(first),
                Value::Int(second),
                Value::Point3D(anchor),
            ],
        ) => if kind == AddFixedJoint {
            world.add_fixed_joint(*first, *second, *anchor)
        } else {
            world.add_spherical_joint(*first, *second, *anchor)
        }
        .into(),
        (
            kind @ (AddRevoluteJoint | AddPrismaticJoint),
            [
                Value::PhysicsWorld3D(world),
                Value::Int(first),
                Value::Int(second),
                Value::Point3D(anchor),
                Value::Vector3D(axis),
                Value::Float(min),
                Value::Float(max),
            ],
        ) => if kind == AddRevoluteJoint {
            world.add_revolute_joint(*first, *second, *anchor, *axis, *min, *max)
        } else {
            world.add_prismatic_joint(*first, *second, *anchor, *axis, *min, *max)
        }
        .into(),
        (
            AddDistanceJoint,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(first),
                Value::Int(second),
                Value::Point3D(first_anchor),
                Value::Point3D(second_anchor),
                Value::Float(min),
                Value::Float(max),
            ],
        ) => world
            .add_distance_joint(*first, *second, *first_anchor, *second_anchor, *min, *max)
            .into(),
        (
            kind @ (SetJointLimits | SetJointMotor),
            [
                Value::PhysicsWorld3D(world),
                Value::Int(joint),
                Value::Float(first),
                Value::Float(second),
            ],
        ) => if kind == SetJointLimits {
            world.set_joint_limits(*joint, *first, *second)
        } else {
            world.set_joint_motor(*joint, *first, *second)
        }
        .into(),
        (
            SetJointPositionMotor,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(joint),
                Value::Float(target),
                Value::Float(stiffness),
                Value::Float(damping),
                Value::Float(max_force),
            ],
        ) => world
            .set_joint_position_motor(*joint, *target, *stiffness, *damping, *max_force)
            .into(),
        (
            SetJointBreakImpulse,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(joint),
                Value::Float(linear_limit),
                Value::Float(angular_limit),
            ],
        ) => world
            .set_joint_break_impulse(*joint, *linear_limit, *angular_limit)
            .into(),
        (JointLinearImpulse, [Value::PhysicsWorld3D(world), Value::Int(joint)]) => {
            world.joint_linear_impulse(*joint).into()
        }
        (JointAngularImpulse, [Value::PhysicsWorld3D(world), Value::Int(joint)]) => {
            world.joint_angular_impulse(*joint).into()
        }
        (JointBroken, [Value::PhysicsWorld3D(world), Value::Int(joint)]) => {
            world.joint_broken(*joint).into()
        }
        (JointActive, [Value::PhysicsWorld3D(world), Value::Int(joint)]) => {
            world.joint_active(*joint).into()
        }
        (
            JointAnchor,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(joint),
                Value::Int(endpoint),
            ],
        ) => world.joint_anchor(*joint, *endpoint).into(),
        (BrokenJoints, [Value::PhysicsWorld3D(world)]) => Value::IntList(world.broken_joints()),
        (JointPosition, [Value::PhysicsWorld3D(world), Value::Int(joint)]) => {
            world.joint_position(*joint).into()
        }
        (RemoveJoint, [Value::PhysicsWorld3D(world), Value::Int(joint)]) => {
            world.remove_joint(*joint).into()
        }
        (TriggerCount, [Value::PhysicsWorld3D(world), Value::Int(trigger)]) => {
            world.trigger_count(*trigger).into()
        }
        (TriggerBodies, [Value::PhysicsWorld3D(world), Value::Int(trigger)]) => {
            Value::IntModel(world.trigger_bodies(*trigger).into())
        }
        (
            TriggerOverlaps,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(trigger),
                Value::Int(body),
            ],
        ) => world.trigger_overlaps(*trigger, *body).into(),
        (TriggerEntered, [Value::PhysicsWorld3D(world), Value::Int(trigger)]) => {
            Value::IntList(world.trigger_entered(*trigger))
        }
        (TriggerExited, [Value::PhysicsWorld3D(world), Value::Int(trigger)]) => {
            Value::IntList(world.trigger_exited(*trigger))
        }
        (TriggerEvents, [Value::PhysicsWorld3D(world), Value::Int(trigger)]) => {
            Value::IntList(world.trigger_events(*trigger))
        }
        (IsKinematic, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.is_kinematic(*body).into()
        }
        (
            SetKinematic,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Bool(enabled),
            ],
        ) => world.set_kinematic(*body, *enabled).into(),
        (
            SetKinematicTargetWithPivot,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Point3D(position),
                Value::Vector3D(rotation),
                Value::Vector3D(pivot),
            ],
        ) => world
            .set_kinematic_target_with_pivot(*body, *position, *rotation, *pivot)
            .into(),
        (
            SetKinematicTarget,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Point3D(center),
                Value::Vector3D(rotation),
            ],
        ) => world.set_kinematic_target(*body, *center, *rotation).into(),
        (
            SetKinematicContactReports,
            [
                Value::PhysicsWorld3D(world),
                Value::Bool(fixed),
                Value::Bool(kinematic),
            ],
        ) => world
            .set_kinematic_contact_reports(*fixed, *kinematic)
            .into(),
        (ReportStaticKinematicCollisions, [Value::PhysicsWorld3D(world)]) => {
            world.report_static_kinematic_collisions().into()
        }
        (ReportKinematicKinematicCollisions, [Value::PhysicsWorld3D(world)]) => {
            world.report_kinematic_kinematic_collisions().into()
        }
        (
            SetContactReports,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Bool(send),
                Value::Bool(receive),
            ],
        ) => world.set_contact_reports(*body, *send, *receive).into(),
        (
            SetContactEvents,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Bool(enabled),
            ],
        ) => world.set_contact_events(*body, *enabled).into(),
        (
            kind @ (ContactBodies | ContactEntered | ContactExited | ContactEvents),
            [Value::PhysicsWorld3D(world), Value::Int(body)],
        ) => {
            let result = match kind {
                ContactBodies => world.contact_bodies(*body),
                ContactEntered => world.contact_entered(*body),
                ContactEvents => world.contact_events(*body),
                _ => world.contact_exited(*body),
            };
            Value::IntModel(result.into())
        }
        (Contacts, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            Value::PhysicsContact3DList(world.contacts(*body).into())
        }
        (Step, [Value::PhysicsWorld3D(world)]) => world.step().into(),
        (
            Advance,
            [
                Value::PhysicsWorld3D(world),
                Value::Float(elapsed),
                Value::Int(max_steps),
            ],
        ) => world.advance(*elapsed, *max_steps).into(),
        (AdvanceRealtime, [Value::PhysicsWorld3D(world), Value::Int(max_steps)]) => {
            world.advance_realtime(*max_steps).into()
        }
        (SetRunning, [Value::PhysicsWorld3D(world), Value::Bool(running)]) => {
            world.set_running(*running).into()
        }
        (SetTimeScale, [Value::PhysicsWorld3D(world), Value::Float(scale)]) => {
            world.set_time_scale(*scale).into()
        }
        (
            SetPoseInterpolation,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Bool(enabled),
            ],
        ) => world.set_pose_interpolation(*body, *enabled).into(),
        (IsRunning, [Value::PhysicsWorld3D(world)]) => world.is_running().into(),
        (TimeScale, [Value::PhysicsWorld3D(world)]) => world.time_scale().into(),
        (SimulationTime, [Value::PhysicsWorld3D(world)]) => world.simulation_time().into(),
        (Timestep, [Value::PhysicsWorld3D(world)]) => world.timestep().into(),
        (StepCount, [Value::PhysicsWorld3D(world)]) => world.step_count().into(),
        (StepBatchId, [Value::PhysicsWorld3D(world)]) => world.step_batch_id().into(),
        (DroppedTime, [Value::PhysicsWorld3D(world)]) => world.dropped_time().into(),
        (InterpolationAlpha, [Value::PhysicsWorld3D(world)]) => world.interpolation_alpha().into(),
        (InterpolatedPosition, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.interpolated_position(*body).into()
        }
        (InterpolatedRotation, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.interpolated_rotation(*body).into()
        }
        (Clear, [Value::PhysicsWorld3D(world)]) => world.clear().into(),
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
        (
            AddCharacter,
            [
                Value::PhysicsWorld3D(world),
                Value::Point3D(center),
                Value::Float(radius),
                Value::Float(segment),
            ],
        ) => world.add_character(*center, *radius, *segment).into(),
        (
            SetCharacterMovement,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Vector3D(velocity),
            ],
        ) => world.set_character_movement(*body, *velocity).into(),
        (
            SetCharacterGravity,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Vector3D(gravity),
            ],
        ) => world.set_character_gravity(*body, *gravity).into(),
        (
            SetCharacterMidAirControl,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Bool(enabled),
            ],
        ) => world.set_character_mid_air_control(*body, *enabled).into(),
        (
            SetCharacterInheritPlatformVelocity,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Bool(enabled),
            ],
        ) => world
            .set_character_inherit_platform_velocity(*body, *enabled)
            .into(),
        (
            SetCharacterClimbing,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Bool(enabled),
            ],
        ) => world.set_character_climbing(*body, *enabled).into(),
        (CharacterClimbing, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_climbing(*body).into()
        }
        (
            SetCharacterShape,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Float(radius),
                Value::Float(segment_height),
            ],
        ) => world
            .set_character_shape(*body, *radius, *segment_height)
            .into(),
        (
            SetCharacterOptions,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Float(step_height),
                Value::Float(snap_distance),
                Value::Float(max_slope),
                Value::Float(push_mass),
            ],
        ) => world
            .set_character_options(*body, *step_height, *snap_distance, *max_slope, *push_mass)
            .into(),
        (
            SetCharacterWallOptions,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Float(slide),
                Value::Float(jump),
                Value::Float(lock),
            ],
        ) => world
            .set_character_wall_options(*body, *slide, *jump, *lock)
            .into(),
        (
            JumpCharacter,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Float(speed),
            ],
        ) => world.jump_character(*body, *speed).into(),
        (
            RequestCharacterJump,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Float(speed),
                Value::Float(buffer_seconds),
                Value::Float(coyote_seconds),
            ],
        ) => world
            .request_character_jump(*body, *speed, *buffer_seconds, *coyote_seconds)
            .into(),
        (
            ReleaseCharacterJump,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Float(factor),
            ],
        ) => world.release_character_jump(*body, *factor).into(),
        (
            SetCharacterAirJumps,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Int(count),
                Value::Float(speed),
            ],
        ) => world.set_character_air_jumps(*body, *count, *speed).into(),
        (CharacterAirJumpsLeft, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_air_jumps_left(*body).into()
        }
        (CharacterAirJumpCount, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_air_jump_count(*body).into()
        }
        (
            TeleportCharacter,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Point3D(center),
            ],
        ) => world.teleport_character(*body, *center).into(),
        (IsCharacter, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.is_character(*body).into()
        }
        (CharacterGrounded, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_grounded(*body).into()
        }
        (CharacterHitWall, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_hit_wall(*body).into()
        }
        (CharacterWallNormal, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_wall_normal(*body).into()
        }
        (CharacterWallSliding, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_wall_sliding(*body).into()
        }
        (CharacterWallJumpCount, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_wall_jump_count(*body).into()
        }
        (CharacterHitCeiling, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_hit_ceiling(*body).into()
        }
        (CharacterCollisions, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_collisions(*body).into()
        }
        (CharacterSupport, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_support(*body).into()
        }
        (CharacterCarriedMotion, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_carried_motion(*body).into()
        }
        (CharacterJumpCount, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_jump_count(*body).into()
        }
        (
            SetCharacterHitReports,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Bool(enabled),
            ],
        ) => world.set_character_hit_reports(*body, *enabled).into(),
        (
            SightExposure,
            [
                Value::PhysicsWorld3D(world),
                Value::Point3D(origin),
                Value::Vector3D(forward),
                Value::Float(fov),
                Value::Float(distance),
                Value::RecordList(samples),
                Value::Int(mask),
                Value::Int(ignore),
                Value::Int(target),
            ],
        ) => {
            let model = samples.model();
            if model.len() > xrack_runtime::MAX_PHYSICS_SIGHT_SAMPLES {
                return Ok(0.0.into());
            }
            let samples = model
                .snapshot()
                .into_iter()
                .map(|row| match (row.field("position"), row.field("weight")) {
                    (Some(Value::Point3D(position)), Some(Value::Float(weight))) => {
                        Some(xrack_runtime::PhysicsSightSample3D {
                            position: *position,
                            weight: *weight,
                        })
                    }
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| evaluation("invalid sight sample position or weight"))?;
            world
                .sight_exposure(
                    *origin,
                    *forward,
                    [*fov, *distance],
                    samples,
                    xrack_runtime::PhysicsQueryFilter3D::new(*mask, *ignore, false),
                    *target,
                )
                .into()
        }
        (
            ApplyBuoyancy,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Point3D(center),
                Value::Vector3D(size),
                Value::Float(density),
                Value::Float(drag),
                Value::Vector3D(flow),
                Value::RecordList(samples),
            ],
        ) => {
            let model = samples.model();
            if model.len() > xrack_runtime::MAX_BUOYANCY_SAMPLES {
                return Ok((-1.0).into());
            }
            let samples = model
                .snapshot()
                .into_iter()
                .map(|row| {
                    match (
                        row.field("position"),
                        row.field("height"),
                        row.field("volume"),
                    ) {
                        (
                            Some(Value::Point3D(position)),
                            Some(Value::Float(height)),
                            Some(Value::Float(volume)),
                        ) => Some(xrack_runtime::PhysicsBuoyancySample3D {
                            position: *position,
                            height: *height,
                            volume: *volume,
                        }),
                        _ => None,
                    }
                })
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| evaluation("invalid buoyancy sample"))?;
            world
                .apply_buoyancy(
                    *body,
                    xrack_runtime::PhysicsFluid3D {
                        center: *center,
                        size: *size,
                        density: *density,
                        drag: *drag,
                        flow: *flow,
                    },
                    samples,
                )
                .into()
        }
        (SetForceFields, [Value::PhysicsWorld3D(world), Value::RecordList(fields)]) => {
            let model = fields.model();
            if model.len() > xrack_runtime::MAX_PHYSICS_FORCE_FIELDS {
                return Ok(false.into());
            }
            let fields = model
                .snapshot()
                .into_iter()
                .map(|row| {
                    let (
                        Some(Value::Point3D(center)),
                        Some(Value::Vector3D(size)),
                        Some(Value::Vector3D(rotation)),
                        Some(Value::Float(radius)),
                        Some(Value::Vector3D(acceleration)),
                        Some(Value::Float(attraction)),
                        Some(Value::Float(drag)),
                        Some(Value::Int(group_mask)),
                        Some(Value::Int(priority)),
                        Some(Value::Bool(replace_gravity)),
                    ) = (
                        row.field("center"),
                        row.field("size"),
                        row.field("rotation"),
                        row.field("radius"),
                        row.field("acceleration"),
                        row.field("attraction"),
                        row.field("drag"),
                        row.field("group-mask"),
                        row.field("priority"),
                        row.field("replace-gravity"),
                    )
                    else {
                        return Err(evaluation("invalid force field record"));
                    };
                    Ok(xrack_runtime::PhysicsForceField3D {
                        center: *center,
                        size: *size,
                        rotation: *rotation,
                        radius: *radius,
                        acceleration: *acceleration,
                        attraction: *attraction,
                        drag: *drag,
                        group_mask: *group_mask,
                        priority: *priority,
                        replace_gravity: *replace_gravity,
                    })
                })
                .collect::<Result<Vec<_>>>()?;
            world.set_force_fields(fields).into()
        }
        (
            RayCast,
            [
                Value::PhysicsWorld3D(world),
                Value::Point3D(origin),
                Value::Vector3D(direction),
                Value::Float(distance),
                Value::Int(mask),
                Value::Int(ignore),
                Value::Bool(sensors),
            ],
        ) => world
            .ray_cast(*origin, *direction, *distance, *mask, *ignore, *sensors)
            .into(),
        (CharacterHits, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            Value::PhysicsContact3DList(world.character_hits(*body).into())
        }
        _ => return Err(evaluation("invalid physics function arguments")),
    };
    Ok(value)
}

/// The query finishes and releases the physics world before an iteration
/// starts. Only an escaping list needs a reactive model.
pub(super) enum SpatialResult {
    Count(i64),
    Bodies(Vec<i64>),
    Hits(Vec<xrack_runtime::PhysicsHit3D>),
}

impl SpatialResult {
    fn into_value(self) -> Value {
        match self {
            Self::Count(n) => Value::Int(n),
            Self::Bodies(rows) => Value::IntModel(rows.into()),
            Self::Hits(rows) => Value::PhysicsHit3DList(rows.into()),
        }
    }

    pub(super) fn into_items(self) -> Result<Box<dyn Iterator<Item = Value>>> {
        match self {
            Self::Bodies(rows) => Ok(Box::new(rows.into_iter().map(Value::Int))),
            Self::Hits(rows) => Ok(Box::new(rows.into_iter().map(Value::PhysicsHit3D))),
            Self::Count(_) => Err(evaluation("a count cannot be used as a spatial snapshot")),
        }
    }
}

pub(super) fn spatial_query(
    kind: xrack_syntax::builtins::PhysicsFunction,
    inputs: &[Value],
    program: &Program,
    limit: Option<i64>,
) -> Result<SpatialResult> {
    use SpatialResult::*;
    use xrack_syntax::builtins::PhysicsFunction::*;
    let [
        Value::PhysicsWorld3D(world),
        Value::Point3D(center),
        args @ ..,
        Value::Int(mask),
        Value::Int(ignore),
        Value::Bool(sensors),
    ] = inputs
    else {
        return Err(evaluation("invalid spatial query arguments"));
    };
    let filter = xrack_runtime::PhysicsQueryFilter3D::new(*mask, *ignore, *sensors);
    let collider = |shapes: &xrack_runtime::RecordList| {
        xrack_runtime::PhysicsCollider3D::from_records_with_meshes(shapes, |key| {
            program.scene_assets.meshes.get(key).cloned()
        })
    };
    Ok(match (kind, args) {
        (RayCastAll, [Value::Vector3D(direction), Value::Float(distance)]) => match limit {
            Some(n) => Count(world.ray_cast_count(*center, *direction, *distance, filter, n)),
            None => {
                Hits(world.ray_cast_all(*center, *direction, *distance, *mask, *ignore, *sensors))
            }
        },
        (
            ShapeCastAll,
            [
                Value::Vector3D(rotation),
                Value::RecordList(shapes),
                Value::Vector3D(direction),
                Value::Float(distance),
            ],
        ) => match limit {
            Some(n) => Count(world.shape_cast_count(
                *center,
                *rotation,
                collider(shapes),
                (*direction, *distance),
                filter,
                n,
            )),
            None => Hits(world.shape_cast_all(
                *center,
                *rotation,
                collider(shapes),
                *direction,
                *distance,
                filter,
            )),
        },
        (ShapeOverlap, [Value::Vector3D(rotation), Value::RecordList(shapes)]) => match limit {
            Some(n) => {
                Count(world.shape_overlap_count(*center, *rotation, collider(shapes), filter, n))
            }
            None => Bodies(world.shape_overlap(*center, *rotation, collider(shapes), filter)),
        },
        _ => return Err(evaluation("invalid spatial query shape or direction")),
    })
}
