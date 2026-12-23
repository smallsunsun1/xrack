use super::*;
use xrack_syntax::builtins::PhysicsFunction::*;

pub(super) fn sight(kind: PhysicsFunction, inputs: &[Value]) -> Result<Value> {
    Ok(match (kind, inputs) {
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
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn buoyancy(kind: PhysicsFunction, inputs: &[Value]) -> Result<Value> {
    Ok(match (kind, inputs) {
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
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn fields(kind: PhysicsFunction, inputs: &[Value]) -> Result<Value> {
    Ok(match (kind, inputs) {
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
        _ => return Err(invalid_operands()),
    })
}
