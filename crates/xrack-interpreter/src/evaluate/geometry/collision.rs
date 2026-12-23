use super::*;
use xrack_runtime::scene3d;
use xrack_syntax::builtins::GeometryFunction::*;

pub(super) fn closest(
    kind: GeometryFunction,
    inputs: &[Value],
    program: &Program,
) -> Result<Value> {
    Ok(match (kind, inputs) {
        (
            ClosestPoint3D,
            [
                model,
                Value::Point3D(origin),
                Value::Float(radius),
                layers @ ..,
            ],
        ) => scene3d::closest_point(
            query_model(program, model, true)?.as_ref(),
            *origin,
            *radius,
            optional_layers(layers)?,
        )
        .into(),
        (
            ClosestPointOn3D,
            [
                model,
                Value::String(object_id),
                Value::Point3D(origin),
                Value::Float(radius),
                layers @ ..,
            ],
        ) => scene3d::closest_point_on(
            query_model(program, model, true)?.as_ref(),
            object_id,
            *origin,
            *radius,
            optional_layers(layers)?,
        )
        .into(),
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn sphere(kind: GeometryFunction, inputs: &[Value], program: &Program) -> Result<Value> {
    Ok(match (kind, inputs) {
        (
            SphereCast3D,
            [
                model,
                Value::Point3D(origin),
                Value::Vector3D(direction),
                Value::Float(distance),
                Value::Float(radius),
                layers @ ..,
            ],
        ) => scene3d::sphere_cast(
            query_model(program, model, true)?.as_ref(),
            *origin,
            *direction,
            *distance,
            *radius,
            optional_layers(layers)?,
        )
        .into(),
        (
            SphereOverlap3D,
            [
                model,
                Value::Point3D(center),
                Value::Float(radius),
                layers @ ..,
            ],
        ) => scene3d::sphere_overlap(
            query_model(program, model, true)?.as_ref(),
            *center,
            *radius,
            optional_layers(layers)?,
        )
        .into(),
        (
            SphereSlide3D,
            [
                model,
                Value::Point3D(origin),
                Value::Vector3D(displacement),
                Value::Float(radius),
                layers @ ..,
            ],
        ) => scene3d::sphere_slide(
            query_model(program, model, true)?.as_ref(),
            *origin,
            *displacement,
            *radius,
            optional_layers(layers)?,
        )
        .into(),
        (
            SphereWalk3D,
            [
                model,
                Value::Point3D(origin),
                Value::Vector3D(displacement),
                Value::Float(radius),
                Value::Float(step),
                Value::Float(snap),
                Value::Float(slope),
                layers @ ..,
            ],
        ) => scene3d::sphere_walk(
            query_model(program, model, true)?.as_ref(),
            *origin,
            *displacement,
            scene3d::WalkOptions {
                radius: *radius,
                step_height: *step,
                snap_distance: *snap,
                max_slope: *slope,
            },
            optional_layers(layers)?,
        )
        .into(),
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn capsule(
    kind: GeometryFunction,
    inputs: &[Value],
    program: &Program,
) -> Result<Value> {
    Ok(match (kind, inputs) {
        (
            CapsuleCast3D,
            [
                model,
                Value::Point3D(origin),
                Value::Vector3D(direction),
                Value::Float(distance),
                Value::Float(radius),
                Value::Float(height),
                layers @ ..,
            ],
        ) => scene3d::capsule_cast(
            query_model(program, model, true)?.as_ref(),
            *origin,
            *direction,
            *distance,
            *radius,
            *height,
            optional_layers(layers)?,
        )
        .into(),
        (
            CapsuleSupports3D,
            [
                model,
                Value::Point3D(origin),
                Value::Float(depth),
                Value::Float(radius),
                Value::Float(height),
                Value::Float(slope),
                Value::Int(limit),
                layers @ ..,
            ],
        ) => scene3d::capsule_supports(
            query_model(program, model, true)?.as_ref(),
            *origin,
            scene3d::CapsuleSupportOptions {
                depth: *depth,
                radius: *radius,
                segment_height: *height,
                max_slope: *slope,
                limit: *limit,
            },
            optional_layers(layers)?,
        )
        .into(),
        (
            CapsuleOverlap3D,
            [
                model,
                Value::Point3D(center),
                Value::Float(radius),
                Value::Float(height),
                layers @ ..,
            ],
        ) => scene3d::capsule_overlap(
            query_model(program, model, true)?.as_ref(),
            *center,
            *radius,
            *height,
            optional_layers(layers)?,
        )
        .into(),
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn triggers(
    kind: GeometryFunction,
    inputs: &[Value],
    program: &Program,
) -> Result<Value> {
    Ok(match (kind, inputs) {
        (
            CapsuleTriggerOverlap3D,
            [
                model,
                Value::Point3D(center),
                Value::Float(radius),
                Value::Float(height),
                layers @ ..,
            ],
        ) => scene3d::capsule_trigger_overlap(
            query_model(program, model, true)?.as_ref(),
            *center,
            *radius,
            *height,
            optional_layers(layers)?,
        )
        .into(),
        (
            CapsuleTriggerCrossings3D,
            [
                model,
                Value::Point3D(from),
                Value::Point3D(to),
                Value::Float(radius),
                Value::Float(height),
                layers @ ..,
            ],
        ) => scene3d::capsule_trigger_crossings(
            query_model(program, model, true)?.as_ref(),
            *from,
            *to,
            *radius,
            *height,
            optional_layers(layers)?,
        )
        .into(),
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn movement(
    kind: GeometryFunction,
    inputs: &[Value],
    program: &Program,
) -> Result<Value> {
    Ok(match (kind, inputs) {
        (
            CapsuleSlide3D,
            [
                model,
                Value::Point3D(origin),
                Value::Vector3D(displacement),
                Value::Float(radius),
                Value::Float(height),
                layers @ ..,
            ],
        ) => scene3d::capsule_slide(
            query_model(program, model, true)?.as_ref(),
            *origin,
            *displacement,
            *radius,
            *height,
            optional_layers(layers)?,
        )
        .into(),
        (
            kind @ (CapsuleWalk3D | CapsuleWalkResult3D | CapsuleWalkWithContacts3D),
            [
                model,
                Value::Point3D(origin),
                Value::Vector3D(displacement),
                Value::Float(radius),
                Value::Float(height),
                Value::Float(step),
                Value::Float(snap),
                Value::Float(slope),
                layers @ ..,
            ],
        ) => {
            let objects = query_model(program, model, true)?;
            let layers = optional_layers(layers)?;
            let options = scene3d::WalkOptions {
                radius: *radius,
                step_height: *step,
                snap_distance: *snap,
                max_slope: *slope,
            };
            if kind == CapsuleWalk3D {
                scene3d::capsule_walk(&objects, *origin, *displacement, *height, options, layers)
                    .into()
            } else {
                let walk = if kind == CapsuleWalkWithContacts3D {
                    scene3d::capsule_walk_with_contacts
                } else {
                    scene3d::capsule_walk_result
                };
                walk(&objects, *origin, *displacement, *height, options, layers).into()
            }
        }
        _ => return Err(invalid_operands()),
    })
}
