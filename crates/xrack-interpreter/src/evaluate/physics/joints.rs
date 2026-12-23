use super::*;
use xrack_syntax::builtins::PhysicsFunction::*;

pub(super) fn create(kind: PhysicsFunction, inputs: &[Value]) -> Result<Value> {
    Ok(match (kind, inputs) {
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
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn configure(kind: PhysicsFunction, inputs: &[Value]) -> Result<Value> {
    Ok(match (kind, inputs) {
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
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn read(kind: PhysicsFunction, inputs: &[Value]) -> Result<Value> {
    Ok(match (kind, inputs) {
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
        _ => return Err(invalid_operands()),
    })
}
