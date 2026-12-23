use super::*;
use xrack_syntax::builtins::PhysicsFunction::*;

pub(super) fn triggers(kind: PhysicsFunction, inputs: &[Value]) -> Result<Value> {
    Ok(match (kind, inputs) {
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
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn reporting(kind: PhysicsFunction, inputs: &[Value]) -> Result<Value> {
    Ok(match (kind, inputs) {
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
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn ray_cast(kind: PhysicsFunction, inputs: &[Value]) -> Result<Value> {
    Ok(match (kind, inputs) {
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
        _ => return Err(invalid_operands()),
    })
}
