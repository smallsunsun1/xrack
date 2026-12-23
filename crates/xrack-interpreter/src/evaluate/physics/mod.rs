//! Dispatch by operation before decoding operands. The exhaustive match keeps new
//! builtins visible here. Each handler validates its own overloads and defaults.
use super::*;
use xrack_syntax::builtins::PhysicsFunction;

mod body;
mod character;
mod contacts;
mod forces;
mod joints;
mod world;

pub(super) fn physics_function(
    kind: PhysicsFunction,
    inputs: &[Value],
    count_limit: Option<i64>,
    program: &Program,
    lifetime: &ComponentLifetime,
) -> Result<Value> {
    use PhysicsFunction::*;
    match kind {
        RayCastAll | ShapeCastAll | ShapeOverlap => {
            Ok(spatial_query(kind, inputs, program, count_limit)?.into_value())
        }
        CaptureGroupMotion | RestoreGroupMotion | SyncOwnedBodies | SyncOwnedScene | SyncBodies
        | SyncScene => world::synchronize(kind, inputs, program, lifetime),
        JointById | BodyById => world::lookup(kind, inputs),
        AddBody | AddKinematicBody | AddTrigger | ShapeCast => {
            body::collider(kind, inputs, program)
        }
        New | AddBox | AddSphere | AddKinematicBox | AddBoxTrigger | SetCollisionFilter => {
            body::create(kind, inputs)
        }
        AddFixedJoint | AddSphericalJoint | AddRevoluteJoint | AddPrismaticJoint
        | AddDistanceJoint => joints::create(kind, inputs),
        SetJointLimits | SetJointMotor | SetJointPositionMotor | SetJointBreakImpulse => {
            joints::configure(kind, inputs)
        }
        JointLinearImpulse | JointAngularImpulse | JointBroken | JointActive | JointAnchor
        | BrokenJoints | JointPosition | RemoveJoint => joints::read(kind, inputs),
        TriggerCount | TriggerBodies | TriggerOverlaps | TriggerEntered | TriggerExited
        | TriggerEvents => contacts::triggers(kind, inputs),
        IsKinematic
        | SetKinematic
        | SetKinematicTargetWithPivot
        | SetKinematicTarget
        | SetKinematicContactReports
        | ReportStaticKinematicCollisions
        | ReportKinematicKinematicCollisions
        | SetContactReports
        | SetContactEvents
        | ContactBodies
        | ContactEntered
        | ContactExited
        | ContactEvents
        | Contacts => contacts::reporting(kind, inputs),
        Step | Advance | AdvanceRealtime | SetRunning | SetTimeScale | SetPoseInterpolation
        | IsRunning | TimeScale | SimulationTime | Timestep | StepCount | StepBatchId
        | DroppedTime | InterpolationAlpha | InterpolatedPosition | InterpolatedRotation
        | Clear => world::clock(kind, inputs),
        Position | Rotation | Orientation | IsDynamic | Velocity | Remove | ApplyImpulse
        | ApplyForce | ApplyTorque | ApplyTorqueImpulse | SetLinearVelocity
        | SetAngularVelocity | ApplyForceAt | ApplyImpulseAt | SetContinuousLoad | ResetBody => {
            body::motion(kind, inputs)
        }
        DriveBodies | RestoreMotion | WarpBody => body::batch(kind, inputs),
        SetMass | SetDensity | SetDefaultDensity | DefaultDensity | UseDefaultDensity
        | SetMassProperties | SetInertiaMatrix | Mass | CenterOfMass | LocalCenterOfMass
        | PrincipalInertia | InertiaColumn => body::mass(kind, inputs),
        SetMaterial
        | StaticFriction
        | DynamicFriction
        | Restitution
        | SetDamping
        | SetGravityScale
        | SetCcdSubsteps
        | CcdSubsteps
        | SetBodyCcd
        | BodyCcd
        | SetSoftCcd
        | SoftCcd
        | SetLengthUnit
        | LengthUnit
        | SetGravity
        | Gravity
        | UseCharacterWorldGravity
        | CharacterGravity
        | SetAxisLocks
        | ClearForces
        | AngularVelocity
        | IsSleeping => body::properties(kind, inputs),
        AddCharacter
        | SetCharacterMovement
        | SetCharacterGravity
        | SetCharacterMidAirControl
        | SetCharacterInheritPlatformVelocity
        | SetCharacterClimbing
        | CharacterClimbing
        | SetCharacterShape => character::controller(kind, inputs),
        SetCharacterOptions
        | SetCharacterWallOptions
        | JumpCharacter
        | RequestCharacterJump
        | ReleaseCharacterJump
        | SetCharacterAirJumps
        | CharacterAirJumpsLeft
        | CharacterAirJumpCount
        | TeleportCharacter => character::movement(kind, inputs),
        IsCharacter
        | CharacterGrounded
        | CharacterHitWall
        | CharacterWallNormal
        | CharacterWallSliding
        | CharacterWallJumpCount
        | CharacterHitCeiling
        | CharacterCollisions
        | CharacterSupport
        | CharacterCarriedMotion
        | CharacterJumpCount
        | SetCharacterHitReports
        | CharacterHits => character::state(kind, inputs),
        SightExposure => forces::sight(kind, inputs),
        ApplyBuoyancy => forces::buoyancy(kind, inputs),
        SetForceFields => forces::fields(kind, inputs),
        RayCast => contacts::ray_cast(kind, inputs),
    }
}

fn invalid_operands() -> Error {
    evaluation("invalid physics function arguments")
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
