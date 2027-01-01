//! Physics worlds, bodies, joints, impulses and casts.
use super::*;

const PHYSICS_DIRECTION: Parameter = Parameter::with_type("direction: vector3d", &Type::Vector3D);
const PHYSICS_REACH: Parameter = Parameter::with_type("max-distance: float", &Type::Float);
const PHYSICS_QUERY_MASK: Parameter = Parameter::optional("group-mask?: int", &Type::Int);
const PHYSICS_QUERY_IGNORE: Parameter = Parameter::optional("ignore-body?: int", &Type::Int);
const PHYSICS_QUERY_SENSORS: Parameter = Parameter::optional("include-sensors?: bool", &Type::Bool);
const PHYSICS_RAY: &[Parameter] = &[
    PHYSICS_WORLD,
    Parameter::with_type("origin: point3d", &Type::Point3D),
    PHYSICS_DIRECTION,
    PHYSICS_REACH,
    PHYSICS_QUERY_MASK,
    PHYSICS_QUERY_IGNORE,
    PHYSICS_QUERY_SENSORS,
];
const PHYSICS_SHAPE_SWEEP: &[Parameter] = &[
    PHYSICS_WORLD,
    PHYSICS_CENTER,
    PHYSICS_ROTATION,
    PHYSICS_SHAPES,
    PHYSICS_DIRECTION,
    PHYSICS_REACH,
    PHYSICS_QUERY_MASK,
    PHYSICS_QUERY_IGNORE,
    PHYSICS_QUERY_SENSORS,
];
const PHYSICS_SHAPE_OVERLAP: &[Parameter] = &[
    PHYSICS_WORLD,
    PHYSICS_CENTER,
    PHYSICS_ROTATION,
    PHYSICS_SHAPES,
    PHYSICS_QUERY_MASK,
    PHYSICS_QUERY_IGNORE,
    PHYSICS_QUERY_SENSORS,
];
const PHYSICS_MAX_STEPS: Parameter = Parameter::with_type("max-steps: int", &Type::Int);
const PHYSICS_BODY: Parameter = Parameter::with_type("body: int", &Type::Int);
const PHYSICS_GROUP: Parameter = Parameter::optional("group?: string", &Type::String);
const PHYSICS_TRIGGER: Parameter = Parameter::with_type("trigger: int", &Type::Int);
const PHYSICS_JOINT: Parameter = Parameter::with_type("joint: int", &Type::Int);
const PHYSICS_FIRST: Parameter = Parameter::with_type("first: int", &Type::Int);
const PHYSICS_SECOND: Parameter = Parameter::with_type("second: int", &Type::Int);
const JOINT_ANCHOR: Parameter = Parameter::with_type("anchor: point3d", &Type::Point3D);
const JOINT_MIN: Parameter = Parameter::with_type("min: float", &Type::Float);
const JOINT_MAX: Parameter = Parameter::with_type("max: float", &Type::Float);
const JOINT_ANCHORED: &[Parameter] = &[PHYSICS_WORLD, PHYSICS_FIRST, PHYSICS_SECOND, JOINT_ANCHOR];
const JOINT_AXIAL: &[Parameter] = &[
    PHYSICS_WORLD,
    PHYSICS_FIRST,
    PHYSICS_SECOND,
    JOINT_ANCHOR,
    Parameter::with_type("axis: vector3d", &Type::Vector3D),
    JOINT_MIN,
    JOINT_MAX,
];
const PHYSICS_CENTER: Parameter = Parameter::with_type("center: point3d", &Type::Point3D);
const PHYSICS_MASS: Parameter = Parameter::with_type("mass: float", &Type::Float);
const PHYSICS_DENSITY: Parameter = Parameter::with_type("density: float", &Type::Float);
const PHYSICS_LOCAL_CENTER: Parameter =
    Parameter::with_type("local-center: point3d", &Type::Point3D);
const PHYSICS_SIZE: Parameter = Parameter::with_type("size: vector3d", &Type::Vector3D);
const PHYSICS_ROTATION: Parameter = Parameter::with_type("rotation: vector3d", &Type::Vector3D);
const PHYSICS_SHAPES: Parameter = Parameter::new("shapes: [record]");
const PHYSICS_FORCE: Parameter = Parameter::with_type("force: vector3d", &Type::Vector3D);
const PHYSICS_TORQUE: Parameter = Parameter::with_type("torque: vector3d", &Type::Vector3D);
const PHYSICS_IMPULSE: Parameter = Parameter::with_type("impulse: vector3d", &Type::Vector3D);
const PHYSICS_POINT: Parameter = Parameter::with_type("point: point3d", &Type::Point3D);
const PHYSICS_VELOCITY: Parameter = Parameter::with_type("velocity: vector3d", &Type::Vector3D);
const PHYSICS_FRICTION: Parameter = Parameter::with_type("friction: float", &Type::Float);
const PHYSICS_RESTITUTION: Parameter = Parameter::with_type("restitution: float", &Type::Float);

const fn physics(
    kind: PhysicsFunction,
    parameters: &'static [Parameter],
    documentation: &'static str,
) -> Function {
    let result = match kind {
        PhysicsFunction::New => "physicsworld3d",
        PhysicsFunction::AddBox
        | PhysicsFunction::AddSphere
        | PhysicsFunction::AddKinematicBox
        | PhysicsFunction::AddBoxTrigger
        | PhysicsFunction::AddBody
        | PhysicsFunction::AddKinematicBody
        | PhysicsFunction::AddTrigger
        | PhysicsFunction::BodyById
        | PhysicsFunction::JointById
        | PhysicsFunction::AddFixedJoint
        | PhysicsFunction::AddSphericalJoint
        | PhysicsFunction::AddRevoluteJoint
        | PhysicsFunction::AddPrismaticJoint
        | PhysicsFunction::AddDistanceJoint
        | PhysicsFunction::AddCharacter
        | PhysicsFunction::CharacterCollisions
        | PhysicsFunction::CharacterSupport
        | PhysicsFunction::CharacterJumpCount
        | PhysicsFunction::CharacterAirJumpsLeft
        | PhysicsFunction::CharacterAirJumpCount
        | PhysicsFunction::TriggerCount
        | PhysicsFunction::StepCount
        | PhysicsFunction::StepBatchId
        | PhysicsFunction::Advance
        | PhysicsFunction::AdvanceRealtime
        | PhysicsFunction::CcdSubsteps => "int",
        PhysicsFunction::JointPosition
        | PhysicsFunction::JointLinearImpulse
        | PhysicsFunction::JointAngularImpulse
        | PhysicsFunction::StaticFriction
        | PhysicsFunction::DynamicFriction
        | PhysicsFunction::Restitution
        | PhysicsFunction::Mass
        | PhysicsFunction::DefaultDensity
        | PhysicsFunction::TimeScale
        | PhysicsFunction::SimulationTime
        | PhysicsFunction::Timestep
        | PhysicsFunction::DroppedTime
        | PhysicsFunction::InterpolationAlpha
        | PhysicsFunction::SightExposure
        | PhysicsFunction::ApplyBuoyancy
        | PhysicsFunction::SoftCcd
        | PhysicsFunction::LengthUnit => "float",
        PhysicsFunction::Contacts | PhysicsFunction::CharacterHits => "[physicscontact3d]",
        PhysicsFunction::RayCast | PhysicsFunction::ShapeCast => "physicshit3d",
        PhysicsFunction::RayCastAll | PhysicsFunction::ShapeCastAll => "[physicshit3d]",
        PhysicsFunction::TriggerBodies
        | PhysicsFunction::TriggerEntered
        | PhysicsFunction::TriggerExited
        | PhysicsFunction::TriggerEvents
        | PhysicsFunction::ShapeOverlap
        | PhysicsFunction::ContactBodies
        | PhysicsFunction::ContactEntered
        | PhysicsFunction::ContactEvents
        | PhysicsFunction::BrokenJoints
        | PhysicsFunction::ContactExited => "[int]",
        PhysicsFunction::Position
        | PhysicsFunction::JointAnchor
        | PhysicsFunction::CenterOfMass
        | PhysicsFunction::LocalCenterOfMass
        | PhysicsFunction::InterpolatedPosition => "point3d",
        PhysicsFunction::Orientation => "quaternion3d",
        PhysicsFunction::Rotation
        | PhysicsFunction::Velocity
        | PhysicsFunction::AngularVelocity
        | PhysicsFunction::PrincipalInertia
        | PhysicsFunction::InertiaColumn
        | PhysicsFunction::InterpolatedRotation
        | PhysicsFunction::Gravity
        | PhysicsFunction::CharacterCarriedMotion
        | PhysicsFunction::CharacterGravity => "vector3d",
        _ => "bool",
    };
    Function {
        namespace: "Physics3D",
        member: kind.name(),
        kind: FunctionKind::Physics(kind),
        parameters,
        result: Some(result),
        documentation,
    }
}

pub(super) const TABLE: &[Function] = &[
    physics(
        PhysicsFunction::New,
        &[
            Parameter::with_type("gravity: vector3d", &Type::Vector3D),
            Parameter::with_type("timestep: float", &Type::Float),
        ],
        "Create an independent physics world with a fixed timestep in seconds.",
    ),
    physics(
        PhysicsFunction::AddBox,
        &[
            PHYSICS_WORLD,
            PHYSICS_CENTER,
            PHYSICS_SIZE,
            PHYSICS_MASS,
            PHYSICS_FRICTION,
            PHYSICS_RESTITUTION,
        ],
        "Insert a box with full extents. A zero mass creates a fixed body, and 0 is an invalid handle.",
    ),
    physics(
        PhysicsFunction::AddSphere,
        &[
            PHYSICS_WORLD,
            PHYSICS_CENTER,
            Parameter::with_type("radius: float", &Type::Float),
            PHYSICS_MASS,
            PHYSICS_FRICTION,
            PHYSICS_RESTITUTION,
        ],
        "Insert a sphere. A zero mass creates a fixed body, and 0 is an invalid handle.",
    ),
    physics(
        PhysicsFunction::AddKinematicBox,
        &[
            PHYSICS_WORLD,
            PHYSICS_CENTER,
            PHYSICS_SIZE,
            PHYSICS_ROTATION,
            PHYSICS_FRICTION,
            PHYSICS_RESTITUTION,
        ],
        "Insert a script-driven box. Rotation contains yaw, pitch and roll in degrees.",
    ),
    physics(
        PhysicsFunction::SetKinematic,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("enabled: bool", &Type::Bool),
        ],
        "Take over a dynamic body or release a kinematic body with its committed linear and angular velocities.",
    ),
    physics(
        PhysicsFunction::IsKinematic,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Check whether the body's pose is driven kinematically.",
    ),
    physics(
        PhysicsFunction::SetKinematicTargetWithPivot,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("position: point3d", &Type::Point3D),
            PHYSICS_ROTATION,
            Parameter::with_type("pivot: vector3d", &Type::Vector3D),
        ],
        "Queue a kinematic pose that rotates about a body-local pivot.",
    ),
    physics(
        PhysicsFunction::SetKinematicTarget,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            PHYSICS_CENTER,
            PHYSICS_ROTATION,
        ],
        "Queue the world pose for the next step. The last target wins if set more than once.",
    ),
    physics(
        PhysicsFunction::AddBoxTrigger,
        &[
            PHYSICS_WORLD,
            PHYSICS_CENTER,
            PHYSICS_SIZE,
            PHYSICS_ROTATION,
        ],
        "Insert a fixed box sensor with full extents. It reports overlap without applying contact forces.",
    ),
    physics(
        PhysicsFunction::AddBody,
        &[
            PHYSICS_WORLD,
            PHYSICS_CENTER,
            PHYSICS_ROTATION,
            PHYSICS_SHAPES,
            PHYSICS_MASS,
            PHYSICS_FRICTION,
            PHYSICS_RESTITUTION,
        ],
        "Create a rigid body from local shape records. A mass of zero makes it fixed. A plane must be the only shape and use zero mass.",
    ),
    physics(
        PhysicsFunction::AddKinematicBody,
        &[
            PHYSICS_WORLD,
            PHYSICS_CENTER,
            PHYSICS_ROTATION,
            PHYSICS_SHAPES,
            PHYSICS_FRICTION,
            PHYSICS_RESTITUTION,
        ],
        "Create a kinematic body from local convex shapes. Move it with set-kinematic-target.",
    ),
    physics(
        PhysicsFunction::AddTrigger,
        &[
            PHYSICS_WORLD,
            PHYSICS_CENTER,
            PHYSICS_ROTATION,
            PHYSICS_SHAPES,
        ],
        "Create a nonblocking trigger from local convex shapes. Reports are shared by all of its parts.",
    ),
    physics(
        PhysicsFunction::SyncBodies,
        &[
            PHYSICS_WORLD,
            Parameter::new("bodies: [record]"),
            PHYSICS_GROUP,
        ],
        "Synchronize fixed, dynamic, kinematic and trigger bodies by ID. An optional group limits the update to its declarations.",
    ),
    physics(
        PhysicsFunction::SyncOwnedBodies,
        &[
            PHYSICS_WORLD,
            Parameter::new("bodies: [record]"),
            Parameter::with_type("group: string", &Type::String),
        ],
        "Reconcile a named body group owned by the calling component instance. An empty list releases its group. Disposal releases it automatically.",
    ),
    physics(
        PhysicsFunction::BodyById,
        &[
            PHYSICS_WORLD,
            Parameter::with_type("id: string", &Type::String),
            PHYSICS_GROUP,
        ],
        "Return a declared body handle by ID, optionally scoped to a named group. Zero denotes a missing body.",
    ),
    physics(
        PhysicsFunction::SyncScene,
        &[
            PHYSICS_WORLD,
            Parameter::new("bodies: [record]"),
            Parameter::new("joints: [record]"),
            PHYSICS_GROUP,
        ],
        "Atomically synchronize named bodies and joints. Joint anchors and rotations are local to each endpoint. Unchanged constraints keep their handles and motors.",
    ),
    physics(
        PhysicsFunction::SyncOwnedScene,
        &[
            PHYSICS_WORLD,
            Parameter::new("bodies: [record]"),
            Parameter::new("joints: [record]"),
            Parameter::with_type("group: string", &Type::String),
        ],
        "Atomically synchronize a named body and joint group owned by the calling component. Unchanged constraints keep their motors. Disposal or two empty lists release the group.",
    ),
    physics(
        PhysicsFunction::CaptureGroupMotion,
        &[
            PHYSICS_WORLD,
            Parameter::with_type("group: string", &Type::String),
        ],
        "Capture named dynamic body poses, velocities and joint settings. An empty list means the group has no snapshot.",
    ),
    physics(
        PhysicsFunction::RestoreGroupMotion,
        &[
            PHYSICS_WORLD,
            Parameter::with_type("group: string", &Type::String),
            Parameter::with_type("tokens: [string]", &Type::StringList),
        ],
        "Atomically restore a snapshot to a compatible authored group. Rejected data leaves the current group intact.",
    ),
    physics(
        PhysicsFunction::JointById,
        &[
            PHYSICS_WORLD,
            Parameter::with_type("id: string", &Type::String),
            PHYSICS_GROUP,
        ],
        "Return the handle of a declared joint by ID, or zero if it is absent.",
    ),
    physics(
        PhysicsFunction::SetCollisionFilter,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("group: int", &Type::Int),
            Parameter::with_type("ignore-groups: int", &Type::Int),
        ],
        "Set the body's group index (0–31) and the bitmask of groups it ignores on subsequent steps.",
    ),
    physics(
        PhysicsFunction::SetKinematicContactReports,
        &[
            PHYSICS_WORLD,
            Parameter::with_type("static-kinematic: bool", &Type::Bool),
            Parameter::with_type("kinematic-kinematic: bool", &Type::Bool),
        ],
        "Select geometric contact reporting for static–kinematic and kinematic–kinematic pairs.",
    ),
    physics(
        PhysicsFunction::ReportStaticKinematicCollisions,
        &[PHYSICS_WORLD],
        "Read whether the world reports static–kinematic contacts.",
    ),
    physics(
        PhysicsFunction::ReportKinematicKinematicCollisions,
        &[PHYSICS_WORLD],
        "Read whether the world reports kinematic–kinematic contacts.",
    ),
    physics(
        PhysicsFunction::SetContactReports,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("send: bool", &Type::Bool),
            Parameter::with_type("receive: bool", &Type::Bool),
        ],
        "Enable sending or receiving solved contact points for this solid body on subsequent steps.",
    ),
    physics(
        PhysicsFunction::Contacts,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the contact points and normal impulses received during the latest completed step.",
    ),
    physics(
        PhysicsFunction::SetContactEvents,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("enabled: bool", &Type::Bool),
        ],
        "Track solid-body contact transitions at fixed step boundaries, independently of impulse reporting.",
    ),
    physics(
        PhysicsFunction::ContactBodies,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the solid bodies touching this body after the last completed substep.",
    ),
    physics(
        PhysicsFunction::ContactEntered,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the solid bodies that began touching this body during the latest completed step batch.",
    ),
    physics(
        PhysicsFunction::ContactExited,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the solid bodies that separated from this body during the latest completed step batch.",
    ),
    physics(
        PhysicsFunction::ContactEvents,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read contact transitions in the latest step batch. Positive handles entered and negative handles exited.",
    ),
    physics(
        PhysicsFunction::AddFixedJoint,
        JOINT_ANCHORED,
        "Join two bodies at a world-space anchor and keep their initial relative pose.",
    ),
    physics(
        PhysicsFunction::AddSphericalJoint,
        JOINT_ANCHORED,
        "Keep the bodies joined at the world-space anchor and allow free rotation.",
    ),
    physics(
        PhysicsFunction::AddRevoluteJoint,
        JOINT_AXIAL,
        "Create a hinge around the world-space axis. Limits are relative degrees from −180 to 180.",
    ),
    physics(
        PhysicsFunction::AddPrismaticJoint,
        JOINT_AXIAL,
        "Allow translation along the world-space axis within the relative min and max travel.",
    ),
    physics(
        PhysicsFunction::AddDistanceJoint,
        &[
            PHYSICS_WORLD,
            PHYSICS_FIRST,
            PHYSICS_SECOND,
            Parameter::with_type("first-anchor: point3d", &Type::Point3D),
            Parameter::with_type("second-anchor: point3d", &Type::Point3D),
            JOINT_MIN,
            JOINT_MAX,
        ],
        "Keep the distance between two world-space anchors in the specified nonnegative range.",
    ),
    physics(
        PhysicsFunction::SetJointLimits,
        &[PHYSICS_WORLD, PHYSICS_JOINT, JOINT_MIN, JOINT_MAX],
        "Update the bounds of a revolute, prismatic, or distance joint on the next step.",
    ),
    physics(
        PhysicsFunction::SetJointMotor,
        &[
            PHYSICS_WORLD,
            PHYSICS_JOINT,
            Parameter::with_type("velocity: float", &Type::Float),
            Parameter::with_type("max-force: float", &Type::Float),
        ],
        "Drive a hinge in degrees per second or a slider in world units per second. Zero maximum force disables the drive.",
    ),
    physics(
        PhysicsFunction::SetJointPositionMotor,
        &[
            PHYSICS_WORLD,
            PHYSICS_JOINT,
            Parameter::with_type("target: float", &Type::Float),
            Parameter::with_type("stiffness: float", &Type::Float),
            Parameter::with_type("damping: float", &Type::Float),
            Parameter::with_type("max-force: float", &Type::Float),
        ],
        "Hold a hinge angle in degrees or a slider position in world units with a damped motor. The target is clamped to the joint limits. Zero maximum force disables the drive.",
    ),
    physics(
        PhysicsFunction::SetJointBreakImpulse,
        &[
            PHYSICS_WORLD,
            PHYSICS_JOINT,
            Parameter::with_type("linear-limit: float", &Type::Float),
            Parameter::with_type("angular-limit: float", &Type::Float),
        ],
        "Detach a joint when the impulse written back at the end of a fixed step exceeds either limit. Zero disables that limit.",
    ),
    physics(
        PhysicsFunction::JointLinearImpulse,
        &[PHYSICS_WORLD, PHYSICS_JOINT],
        "Read the last linear solver impulse written back, including the load at a break in the latest batch.",
    ),
    physics(
        PhysicsFunction::JointAngularImpulse,
        &[PHYSICS_WORLD, PHYSICS_JOINT],
        "Read the last angular solver impulse written back, including the load at a break in the latest batch.",
    ),
    physics(
        PhysicsFunction::JointBroken,
        &[PHYSICS_WORLD, PHYSICS_JOINT],
        "Check whether a joint was detached by an impulse limit in the latest simulation batch.",
    ),
    physics(
        PhysicsFunction::BrokenJoints,
        &[PHYSICS_WORLD],
        "Return impulse-break handles from the latest simulation batch in step order.",
    ),
    physics(
        PhysicsFunction::JointPosition,
        &[PHYSICS_WORLD, PHYSICS_JOINT],
        "Read the relative hinge angle in degrees, slider travel, or distance between anchors.",
    ),
    physics(
        PhysicsFunction::JointActive,
        &[PHYSICS_WORLD, PHYSICS_JOINT],
        "Check whether a joint still connects two bodies in the world.",
    ),
    physics(
        PhysicsFunction::JointAnchor,
        &[
            PHYSICS_WORLD,
            PHYSICS_JOINT,
            Parameter::with_type("endpoint: int", &Type::Int),
        ],
        "Read a world-space joint anchor. Endpoint 0 selects the first body, 1 selects the second.",
    ),
    physics(
        PhysicsFunction::RemoveJoint,
        &[PHYSICS_WORLD, PHYSICS_JOINT],
        "Remove a joint while keeping the connected bodies.",
    ),
    physics(
        PhysicsFunction::TriggerCount,
        &[PHYSICS_WORLD, PHYSICS_TRIGGER],
        "Count the solid bodies currently overlapping a trigger.",
    ),
    physics(
        PhysicsFunction::TriggerBodies,
        &[PHYSICS_WORLD, PHYSICS_TRIGGER],
        "Read the sorted, unique handles in the trigger's current reported overlap set.",
    ),
    physics(
        PhysicsFunction::TriggerOverlaps,
        &[PHYSICS_WORLD, PHYSICS_TRIGGER, PHYSICS_BODY],
        "Test whether a particular solid body currently overlaps the trigger.",
    ),
    physics(
        PhysicsFunction::TriggerEntered,
        &[PHYSICS_WORLD, PHYSICS_TRIGGER],
        "Return the handles of bodies that entered a trigger during the latest completed step.",
    ),
    physics(
        PhysicsFunction::TriggerExited,
        &[PHYSICS_WORLD, PHYSICS_TRIGGER],
        "Return the handles of bodies that exited a trigger during the latest completed step.",
    ),
    physics(
        PhysicsFunction::TriggerEvents,
        &[PHYSICS_WORLD, PHYSICS_TRIGGER],
        "Return the latest trigger events in order, with a positive body handle for entry and a negative handle for exit.",
    ),
    physics(
        PhysicsFunction::Advance,
        &[
            PHYSICS_WORLD,
            Parameter::with_type("elapsed: float", &Type::Float),
            PHYSICS_MAX_STEPS,
        ],
        "Consume elapsed seconds in fixed steps and return the number of steps executed.",
    ),
    physics(
        PhysicsFunction::AdvanceRealtime,
        &[PHYSICS_WORLD, PHYSICS_MAX_STEPS],
        "Advance the world by monotonic time elapsed since the previous call.",
    ),
    physics(
        PhysicsFunction::SetRunning,
        &[
            PHYSICS_WORLD,
            Parameter::with_type("running: bool", &Type::Bool),
        ],
        "Pause or resume elapsed-time advancement of the world.",
    ),
    physics(
        PhysicsFunction::SetTimeScale,
        &[
            PHYSICS_WORLD,
            Parameter::with_type("scale: float", &Type::Float),
        ],
        "Multiply elapsed time by the given nonnegative scale before scheduling fixed steps.",
    ),
    physics(
        PhysicsFunction::IsRunning,
        &[PHYSICS_WORLD],
        "Read whether elapsed time is advancing the world.",
    ),
    physics(
        PhysicsFunction::TimeScale,
        &[PHYSICS_WORLD],
        "Read the clock's elapsed-time multiplier.",
    ),
    physics(
        PhysicsFunction::SimulationTime,
        &[PHYSICS_WORLD],
        "Read the committed simulation time in seconds.",
    ),
    physics(
        PhysicsFunction::Timestep,
        &[PHYSICS_WORLD],
        "Read the world's fixed physics step in seconds.",
    ),
    physics(
        PhysicsFunction::StepCount,
        &[PHYSICS_WORLD],
        "Read the number of fixed steps committed since the world was created or cleared.",
    ),
    physics(
        PhysicsFunction::StepBatchId,
        &[PHYSICS_WORLD],
        "Read the latest physics batch ID. Each call that runs one or more steps advances it once. Clearing the world keeps the sequence.",
    ),
    physics(
        PhysicsFunction::DroppedTime,
        &[PHYSICS_WORLD],
        "Read the accumulated simulation time discarded by the fixed-step cap.",
    ),
    physics(
        PhysicsFunction::InterpolationAlpha,
        &[PHYSICS_WORLD],
        "Read the fraction used to interpolate between the two most recent fixed-step poses.",
    ),
    physics(
        PhysicsFunction::SetPoseInterpolation,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("enabled: bool", &Type::Bool),
        ],
        "Enable or disable retaining the previous step's pose for this body.",
    ),
    physics(
        PhysicsFunction::InterpolatedPosition,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the render position of a body using its enabled pose interpolation.",
    ),
    physics(
        PhysicsFunction::InterpolatedRotation,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the interpolated yaw, pitch and roll in degrees.",
    ),
    physics(
        PhysicsFunction::Step,
        &[PHYSICS_WORLD],
        "Advance the world by its fixed timestep.",
    ),
    physics(
        PhysicsFunction::Position,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read a body's world position and observe later simulation steps.",
    ),
    physics(
        PhysicsFunction::Rotation,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read yaw, pitch and roll in degrees in SceneView3D field order.",
    ),
    physics(
        PhysicsFunction::Orientation,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the body's world orientation as a quaternion. Missing bodies yield identity.",
    ),
    physics(
        PhysicsFunction::IsDynamic,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Check whether the handle refers to a dynamic rigid body in this world.",
    ),
    physics(
        PhysicsFunction::Velocity,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the body's linear velocity in world units per second.",
    ),
    physics(
        PhysicsFunction::ApplyImpulse,
        &[PHYSICS_WORLD, PHYSICS_BODY, PHYSICS_IMPULSE],
        "Apply an impulse at the center of mass of a dynamic body.",
    ),
    physics(
        PhysicsFunction::ApplyForce,
        &[PHYSICS_WORLD, PHYSICS_BODY, PHYSICS_FORCE],
        "Apply a force at a dynamic body's center of mass for the next step.",
    ),
    physics(
        PhysicsFunction::ApplyForceAt,
        &[PHYSICS_WORLD, PHYSICS_BODY, PHYSICS_FORCE, PHYSICS_POINT],
        "Apply a force at a world-space point for the next step, including torque about the center of mass.",
    ),
    physics(
        PhysicsFunction::ApplyBuoyancy,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("center: point3d", &Type::Point3D),
            Parameter::with_type("size: vector3d", &Type::Vector3D),
            Parameter::with_type("density: float", &Type::Float),
            Parameter::with_type("drag: float", &Type::Float),
            Parameter::with_type("flow: vector3d", &Type::Vector3D),
            Parameter::new("samples: [record]"),
        ],
        "Queue buoyancy, current drag, and torque for the next physics step. Returns the submerged fraction, or -1 for invalid input.",
    ),
    physics(
        PhysicsFunction::ApplyTorque,
        &[PHYSICS_WORLD, PHYSICS_BODY, PHYSICS_TORQUE],
        "Apply a world-space torque for the next step.",
    ),
    physics(
        PhysicsFunction::SetForceFields,
        &[PHYSICS_WORLD, Parameter::new("fields: [record]")],
        "Replace the local acceleration and drag fields evaluated at each physics substep. An invalid field list leaves the current configuration intact.",
    ),
    physics(
        PhysicsFunction::SetContinuousLoad,
        &[PHYSICS_WORLD, PHYSICS_BODY, PHYSICS_FORCE, PHYSICS_TORQUE],
        "Replace the persistent world-space force and torque used in subsequent steps.",
    ),
    physics(
        PhysicsFunction::ClearForces,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Clear both queued and continuous forces and torques.",
    ),
    physics(
        PhysicsFunction::ApplyImpulseAt,
        &[PHYSICS_WORLD, PHYSICS_BODY, PHYSICS_IMPULSE, PHYSICS_POINT],
        "Apply an immediate impulse at a world-space point.",
    ),
    physics(
        PhysicsFunction::ApplyTorqueImpulse,
        &[PHYSICS_WORLD, PHYSICS_BODY, PHYSICS_IMPULSE],
        "Apply an immediate angular impulse about the world XYZ axes.",
    ),
    physics(
        PhysicsFunction::SetLinearVelocity,
        &[PHYSICS_WORLD, PHYSICS_BODY, PHYSICS_VELOCITY],
        "Replace the linear velocity in world units per second.",
    ),
    physics(
        PhysicsFunction::SetAngularVelocity,
        &[PHYSICS_WORLD, PHYSICS_BODY, PHYSICS_VELOCITY],
        "Replace the angular velocity about the world XYZ axes in radians per second.",
    ),
    physics(
        PhysicsFunction::AngularVelocity,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the world XYZ angular velocity in radians per second.",
    ),
    physics(
        PhysicsFunction::WarpBody,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("center: point3d", &Type::Point3D),
            Parameter::with_type("rotation-delta: quaternion3d", &Type::Quaternion3D),
            Parameter::optional("arrival?: point3d", &Type::Point3D),
        ],
        "Move a free dynamic body to a clear destination. With arrival, sweep the exit segment. Rotate the body's facing and velocities and keep its world-space forces.",
    ),
    physics(
        PhysicsFunction::ResetBody,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            PHYSICS_CENTER,
            PHYSICS_ROTATION,
        ],
        "Move a dynamic body directly to a pose and clear its velocities, forces and torques.",
    ),
    physics(
        PhysicsFunction::DriveBodies,
        &[PHYSICS_WORLD, Parameter::new("targets: [record]")],
        "Validate all body, kinematic, position and orientation fields before switching control. Kinematic targets apply on the next step. Released bodies inherit the last committed velocity.",
    ),
    physics(
        PhysicsFunction::RestoreMotion,
        &[PHYSICS_WORLD, Parameter::new("bodies: [record]")],
        "Restore position, orientation and both velocities for all listed dynamic bodies. Invalid or duplicate handles reject the whole batch.",
    ),
    physics(
        PhysicsFunction::SetGravityScale,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("scale: float", &Type::Float),
        ],
        "Set a body's gravity multiplier. Zero disables gravity and negative values reverse it.",
    ),
    physics(
        PhysicsFunction::SetMass,
        &[PHYSICS_WORLD, PHYSICS_BODY, PHYSICS_MASS],
        "Assign a total mass and derive inertia from the shapes assuming uniform density.",
    ),
    physics(
        PhysicsFunction::SetDensity,
        &[PHYSICS_WORLD, PHYSICS_BODY, PHYSICS_DENSITY],
        "Derive mass and inertia at the given density, in mass per cubic world unit.",
    ),
    physics(
        PhysicsFunction::UseDefaultDensity,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Use the world density and follow future changes to that density.",
    ),
    physics(
        PhysicsFunction::SetDefaultDensity,
        &[PHYSICS_WORLD, PHYSICS_DENSITY],
        "Change the world density and recompute it for bodies that follow the default.",
    ),
    physics(
        PhysicsFunction::SetMassProperties,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            PHYSICS_MASS,
            PHYSICS_LOCAL_CENTER,
            Parameter::with_type("principal-inertia: vector3d", &Type::Vector3D),
            Parameter::with_type("principal-rotation: vector3d", &Type::Vector3D),
        ],
        "Set local center of mass, principal moments, and principal-axis yaw, pitch and roll in degrees.",
    ),
    physics(
        PhysicsFunction::SetInertiaMatrix,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            PHYSICS_MASS,
            PHYSICS_LOCAL_CENTER,
            Parameter::with_type("column-x: vector3d", &Type::Vector3D),
            Parameter::with_type("column-y: vector3d", &Type::Vector3D),
            Parameter::with_type("column-z: vector3d", &Type::Vector3D),
        ],
        "Set the positive definite body-local inertia matrix about the center of mass.",
    ),
    physics(
        PhysicsFunction::Mass,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the current total mass of a dynamic body.",
    ),
    physics(
        PhysicsFunction::DefaultDensity,
        &[PHYSICS_WORLD],
        "Read the current default density of the world.",
    ),
    physics(
        PhysicsFunction::CenterOfMass,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the current center of mass in world coordinates.",
    ),
    physics(
        PhysicsFunction::LocalCenterOfMass,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the local center of mass of a dynamic body.",
    ),
    physics(
        PhysicsFunction::PrincipalInertia,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the moments of inertia about the body's principal axes.",
    ),
    physics(
        PhysicsFunction::InertiaColumn,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("column: int", &Type::Int),
        ],
        "Read a zero-based column of the body-local inertia matrix.",
    ),
    physics(
        PhysicsFunction::SetMaterial,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("static-friction: float", &Type::Float),
            Parameter::with_type("dynamic-friction: float", &Type::Float),
            PHYSICS_RESTITUTION,
        ],
        "Set the static friction, dynamic friction, and restitution of a solid body's colliders.",
    ),
    physics(
        PhysicsFunction::StaticFriction,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the friction coefficient when the contact is sticking.",
    ),
    physics(
        PhysicsFunction::DynamicFriction,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the friction coefficient when the contact slides.",
    ),
    physics(
        PhysicsFunction::Restitution,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the body's coefficient of restitution.",
    ),
    physics(
        PhysicsFunction::SetDamping,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("linear: float", &Type::Float),
            Parameter::with_type("angular: float", &Type::Float),
        ],
        "Set nonnegative linear and angular damping for this body.",
    ),
    physics(
        PhysicsFunction::SetCcdSubsteps,
        &[
            PHYSICS_WORLD,
            Parameter::with_type("maximum: int", &Type::Int),
        ],
        "Set the world CCD substep budget from zero to 64. Zero disables CCD sweeps.",
    ),
    physics(
        PhysicsFunction::CcdSubsteps,
        &[PHYSICS_WORLD],
        "Read the world's CCD substep budget.",
    ),
    physics(
        PhysicsFunction::SetBodyCcd,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("enabled: bool", &Type::Bool),
        ],
        "Select whether this solid body uses full CCD, including sweeps against dynamic targets.",
    ),
    physics(
        PhysicsFunction::BodyCcd,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the body's configured full CCD mode.",
    ),
    physics(
        PhysicsFunction::SetSoftCcd,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("distance: float", &Type::Float),
        ],
        "Set the speculative-contact prediction distance in world units.",
    ),
    physics(
        PhysicsFunction::SoftCcd,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the speculative-contact prediction distance.",
    ),
    physics(
        PhysicsFunction::SetLengthUnit,
        &[
            PHYSICS_WORLD,
            Parameter::with_type("length: float", &Type::Float),
        ],
        "Set the scene length scale used by the solver's positional and velocity tolerances.",
    ),
    physics(
        PhysicsFunction::LengthUnit,
        &[PHYSICS_WORLD],
        "Read the solver's scene length scale.",
    ),
    physics(
        PhysicsFunction::SetGravity,
        &[
            PHYSICS_WORLD,
            Parameter::with_type("gravity: vector3d", &Type::Vector3D),
        ],
        "Set world gravity and update characters that follow it.",
    ),
    physics(
        PhysicsFunction::Gravity,
        &[PHYSICS_WORLD],
        "Read world gravity in world units per second squared.",
    ),
    physics(
        PhysicsFunction::UseCharacterWorldGravity,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Make a character follow world gravity and its future updates.",
    ),
    physics(
        PhysicsFunction::CharacterGravity,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the effective gravity of a character.",
    ),
    physics(
        PhysicsFunction::SetAxisLocks,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("linear-mask: int", &Type::Int),
            Parameter::with_type("angular-mask: int", &Type::Int),
        ],
        "Lock world translation and rotation axes. Each mask uses X=1, Y=2, Z=4.",
    ),
    physics(
        PhysicsFunction::IsSleeping,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Test whether a dynamic body is sleeping.",
    ),
    physics(
        PhysicsFunction::AddCharacter,
        &[
            PHYSICS_WORLD,
            PHYSICS_CENTER,
            Parameter::with_type("radius: float", &Type::Float),
            Parameter::with_type("segment-height: float", &Type::Float),
        ],
        "Create a capsule character with the world's gravity. Segment height excludes the two hemispheres.",
    ),
    physics(
        PhysicsFunction::SetCharacterMovement,
        &[PHYSICS_WORLD, PHYSICS_BODY, PHYSICS_VELOCITY],
        "Set the persistent desired velocity of the character in world units per second.",
    ),
    physics(
        PhysicsFunction::SetCharacterGravity,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("gravity: vector3d", &Type::Vector3D),
        ],
        "Replace the character's acceleration due to gravity. Zero also clears accumulated falling speed.",
    ),
    physics(
        PhysicsFunction::SetCharacterMidAirControl,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("enabled: bool", &Type::Bool),
        ],
        "Choose whether to accept new movement input while airborne. This is enabled by default.",
    ),
    physics(
        PhysicsFunction::SetCharacterInheritPlatformVelocity,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("enabled: bool", &Type::Bool),
        ],
        "Keep the horizontal and upward velocity of a moving kinematic platform when leaving it. Disabled by default. Landing clears the inherited velocity.",
    ),
    physics(
        PhysicsFunction::SetCharacterClimbing,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("enabled: bool", &Type::Bool),
        ],
        "Control a character with collision-constrained climbing velocity. Leaving restores the configured gravity and ground movement.",
    ),
    physics(
        PhysicsFunction::CharacterClimbing,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Returns whether the character is in climbing mode.",
    ),
    physics(
        PhysicsFunction::SetCharacterShape,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("radius: float", &Type::Float),
            Parameter::with_type("segment-height: float", &Type::Float),
        ],
        "Resize a capsule character in place, keeping its feet at the same height. Returns false if the new shape is obstructed.",
    ),
    physics(
        PhysicsFunction::SetCharacterOptions,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("step-height: float", &Type::Float),
            Parameter::with_type("snap-distance: float", &Type::Float),
            Parameter::with_type("max-slope: float", &Type::Float),
            Parameter::with_type("push-mass: float", &Type::Float),
        ],
        "Set stair height, ground snap distance, maximum climb angle in degrees and effective pushing mass.",
    ),
    physics(
        PhysicsFunction::SetCharacterWallOptions,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("slide-speed: float", &Type::Float),
            Parameter::with_type("jump-speed: float", &Type::Float),
            Parameter::with_type("lock-seconds: float", &Type::Float),
        ],
        "Configure airborne wall descent speed, horizontal wall jump speed, and the movement input lock in simulated seconds. Zero speed disables the corresponding action.",
    ),
    physics(
        PhysicsFunction::JumpCharacter,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("speed: float", &Type::Float),
        ],
        "Start a jump along world Y from support, or jump away from a wall when wall jump is enabled.",
    ),
    physics(
        PhysicsFunction::RequestCharacterJump,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("speed: float", &Type::Float),
            Parameter::with_type("buffer-seconds: float", &Type::Float),
            Parameter::with_type("coyote-seconds: float", &Type::Float),
        ],
        "Jump immediately from support, within the grace window, or from a valid wall when enabled. A buffered request can wait for ground or an eligible wall.",
    ),
    physics(
        PhysicsFunction::ReleaseCharacterJump,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("factor: float", &Type::Float),
        ],
        "Keep a fraction of the newest jump's upward speed on release. A queued jump launches with reduced speed. Accepts a factor from zero up to, but excluding, one.",
    ),
    physics(
        PhysicsFunction::SetCharacterAirJumps,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("count: int", &Type::Int),
            Parameter::with_type("speed: float", &Type::Float),
        ],
        "Set the number of additional jumps between landings. Zero speed uses the requested jump speed.",
    ),
    physics(
        PhysicsFunction::CharacterAirJumpsLeft,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the number of extra jumps remaining before the next landing.",
    ),
    physics(
        PhysicsFunction::CharacterAirJumpCount,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Count extra jumps launched since creation or teleportation.",
    ),
    physics(
        PhysicsFunction::TeleportCharacter,
        &[PHYSICS_WORLD, PHYSICS_BODY, PHYSICS_CENTER],
        "Move the character directly to a center and clear falling speed and contact state.",
    ),
    physics(
        PhysicsFunction::IsCharacter,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Test whether a live body is a character controller in this world.",
    ),
    physics(
        PhysicsFunction::CharacterGrounded,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Test whether the character found walkable support.",
    ),
    physics(
        PhysicsFunction::CharacterHitWall,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Test whether the character's last movement hit a side obstacle.",
    ),
    physics(
        PhysicsFunction::CharacterHitCeiling,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Test whether the character's last movement hit a surface overhead.",
    ),
    physics(
        PhysicsFunction::CharacterCollisions,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the last move's collision flags. Side=1, above=2 and ground=4.",
    ),
    physics(
        PhysicsFunction::CharacterSupport,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the body handle supporting the character, or zero when unsupported.",
    ),
    physics(
        PhysicsFunction::CharacterCarriedMotion,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the collision-resolved displacement applied by moving supports in the latest completed physics step batch.",
    ),
    physics(
        PhysicsFunction::CharacterJumpCount,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Count actual jump launches since creation or teleportation, including jumps released from the buffer.",
    ),
    physics(
        PhysicsFunction::CharacterWallNormal,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the horizontal outward normal of the last verified airborne wall contact. Returns zero without a wall contact.",
    ),
    physics(
        PhysicsFunction::CharacterWallSliding,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Returns whether the character is pressing into a wall and using the configured descent limit.",
    ),
    physics(
        PhysicsFunction::CharacterWallJumpCount,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Count jumps launched from walls since character creation or teleportation.",
    ),
    physics(
        PhysicsFunction::SetCharacterHitReports,
        &[
            PHYSICS_WORLD,
            PHYSICS_BODY,
            Parameter::with_type("enabled: bool", &Type::Bool),
        ],
        "Enable shape-hit snapshots for a character. Reporting is disabled initially.",
    ),
    physics(
        PhysicsFunction::RayCast,
        PHYSICS_RAY,
        "Find the nearest collider surface in world space. Body zero means no hit.",
    ),
    physics(
        PhysicsFunction::RayCastAll,
        PHYSICS_RAY,
        "Find one collider surface per body in world space, sorted by distance and body handle.",
    ),
    physics(
        PhysicsFunction::SightExposure,
        &[
            PHYSICS_WORLD,
            Parameter::with_type("origin: point3d", &Type::Point3D),
            Parameter::with_type("forward: vector3d", &Type::Vector3D),
            Parameter::with_type("field-of-view: float", &Type::Float),
            Parameter::with_type("max-distance: float", &Type::Float),
            Parameter::new("samples: [record]"),
            Parameter::with_type("group-mask: int", &Type::Int),
            Parameter::with_type("ignore-body: int", &Type::Int),
            Parameter::with_type("target-body: int", &Type::Int),
        ],
        "Return the visible fraction of up to 64 weighted sample positions. Each record has a point3d position and a float weight. Positive weights outside the cone count toward the total. A hit on the target body counts as visible.",
    ),
    physics(
        PhysicsFunction::ShapeCast,
        PHYSICS_SHAPE_SWEEP,
        "Sweep a convex or compound shape at constant rotation and return its nearest contact.",
    ),
    physics(
        PhysicsFunction::ShapeCastAll,
        PHYSICS_SHAPE_SWEEP,
        "Sweep a convex or compound shape and return one contact per body, ordered by travel distance.",
    ),
    physics(
        PhysicsFunction::ShapeOverlap,
        PHYSICS_SHAPE_OVERLAP,
        "Return the sorted handles of bodies that intersect a convex or compound shape.",
    ),
    physics(
        PhysicsFunction::CharacterHits,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Read the last move's world-space shape hits and net push impulses in sweep order.",
    ),
    physics(
        PhysicsFunction::Remove,
        &[PHYSICS_WORLD, PHYSICS_BODY],
        "Remove a body and retire its handle.",
    ),
    physics(
        PhysicsFunction::Clear,
        &[PHYSICS_WORLD],
        "Remove every body and keep the world's gravity and timestep.",
    ),
];
