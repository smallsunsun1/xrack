use super::*;
use xrack_runtime::scene3d;
use xrack_syntax::builtins::GeometryFunction::*;

fn query_row(value: &Value) -> Result<i64> {
    match value {
        Value::Int(row) => Ok(*row),
        _ => Err(evaluation("invalid scene row index")),
    }
}

pub(super) fn hit(kind: GeometryFunction, inputs: &[Value], program: &Program) -> Result<Value> {
    Ok(match (kind, inputs) {
        (
            Hit3D,
            [
                model,
                Value::Float(yaw),
                Value::Float(pitch),
                Value::Float(distance),
                Value::Point2D(viewport),
                Value::Point2D(pointer),
                layers @ ..,
            ],
        ) => scene3d::hit_model(
            query_model(program, model, true)?.as_ref(),
            *yaw,
            *pitch,
            *distance,
            *viewport,
            *pointer,
            optional_layers(layers)?,
        )
        .into(),
        (
            HitCamera3D,
            [
                model,
                Value::String(camera),
                Value::Point2D(viewport),
                Value::Point2D(pointer),
                layers @ ..,
            ],
        ) => scene3d::hit_camera(
            query_model(program, model, true)?.as_ref(),
            camera,
            *viewport,
            *pointer,
            optional_layers(layers)?,
        )
        .into(),
        (
            RayHit3D,
            [
                model,
                Value::Point3D(origin),
                Value::Vector3D(direction),
                Value::Float(distance),
                layers @ ..,
            ],
        ) => scene3d::ray_hit_model(
            query_model(program, model, true)?.as_ref(),
            *origin,
            *direction,
            *distance,
            optional_layers(layers)?,
        )
        .into(),
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn all_hits(
    kind: GeometryFunction,
    inputs: &[Value],
    program: &Program,
) -> Result<Value> {
    Ok(match (kind, inputs) {
        (
            HitAll3D,
            [
                model,
                Value::Float(yaw),
                Value::Float(pitch),
                Value::Float(distance),
                Value::Point2D(viewport),
                Value::Point2D(pointer),
                layers @ ..,
            ],
        ) => scene3d::hit_all_objects(
            query_model(program, model, true)?.as_ref(),
            *yaw,
            *pitch,
            *distance,
            *viewport,
            *pointer,
            optional_layers(layers)?,
        )
        .into(),
        (
            HitAllCamera3D,
            [
                model,
                Value::String(camera),
                Value::Point2D(viewport),
                Value::Point2D(pointer),
                layers @ ..,
            ],
        ) => scene3d::hit_all_camera(
            query_model(program, model, true)?.as_ref(),
            camera,
            *viewport,
            *pointer,
            optional_layers(layers)?,
        )
        .into(),
        (
            RayHitAll3D,
            [
                model,
                Value::Point3D(origin),
                Value::Vector3D(direction),
                Value::Float(distance),
                layers @ ..,
            ],
        ) => scene3d::ray_hit_all(
            query_model(program, model, true)?.as_ref(),
            *origin,
            *direction,
            *distance,
            optional_layers(layers)?,
        )
        .into(),
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn instance(
    kind: GeometryFunction,
    inputs: &[Value],
    program: &Program,
) -> Result<Value> {
    Ok(match (kind, inputs) {
        (
            HitInstance3D,
            [
                model,
                Value::Float(yaw),
                Value::Float(pitch),
                Value::Float(distance),
                Value::Point2D(viewport),
                Value::Point2D(pointer),
                Value::Int(row),
                Value::Int(node),
                Value::Int(instance),
                layers @ ..,
            ],
        ) => scene3d::hit_instance(
            query_model(program, model, true)?.as_ref(),
            [*yaw, *pitch, *distance],
            *viewport,
            *pointer,
            [*row, *node, *instance],
            optional_layers(layers)?,
        )
        .into(),
        (
            HitInstanceCamera3D,
            [
                model,
                Value::String(camera),
                Value::Point2D(viewport),
                Value::Point2D(pointer),
                Value::Int(row),
                Value::Int(node),
                Value::Int(instance),
                layers @ ..,
            ],
        ) => scene3d::hit_instance_camera(
            query_model(program, model, true)?.as_ref(),
            camera,
            *viewport,
            *pointer,
            [*row, *node, *instance],
            optional_layers(layers)?,
        )
        .into(),
        (
            RayHitInstance3D,
            [
                model,
                Value::Point3D(origin),
                Value::Vector3D(direction),
                Value::Float(distance),
                Value::Int(row),
                Value::Int(node),
                Value::Int(instance),
                layers @ ..,
            ],
        ) => scene3d::ray_hit_instance(
            query_model(program, model, true)?.as_ref(),
            *origin,
            *direction,
            *distance,
            [*row, *node, *instance],
            optional_layers(layers)?,
        )
        .into(),
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn subset(kind: GeometryFunction, inputs: &[Value], program: &Program) -> Result<Value> {
    Ok(match (kind, inputs) {
        (
            HitRow3D | HitSubset3D,
            [
                model,
                Value::Float(yaw),
                Value::Float(pitch),
                Value::Float(distance),
                Value::Point2D(viewport),
                Value::Point2D(pointer),
                rows,
                layers @ ..,
            ],
        ) => {
            let scene = query_model(program, model, true)?;
            let orbit = [*yaw, *pitch, *distance];
            let layers = optional_layers(layers)?;
            if kind == HitRow3D {
                scene3d::hit_row(&scene, orbit, *viewport, *pointer, query_row(rows)?, layers)
                    .into()
            } else {
                scene3d::hit_subset(
                    &scene,
                    orbit,
                    *viewport,
                    *pointer,
                    &query_rows(rows)?,
                    layers,
                )
                .into()
            }
        }
        (
            HitRowCamera3D | HitSubsetCamera3D,
            [
                model,
                Value::String(camera),
                Value::Point2D(viewport),
                Value::Point2D(pointer),
                rows,
                layers @ ..,
            ],
        ) => {
            let scene = query_model(program, model, true)?;
            let layers = optional_layers(layers)?;
            if kind == HitRowCamera3D {
                scene3d::hit_row_camera(
                    &scene,
                    camera,
                    *viewport,
                    *pointer,
                    query_row(rows)?,
                    layers,
                )
                .into()
            } else {
                scene3d::hit_subset_camera(
                    &scene,
                    camera,
                    *viewport,
                    *pointer,
                    &query_rows(rows)?,
                    layers,
                )
                .into()
            }
        }
        (
            RayHitRow3D | RayHitSubset3D,
            [
                model,
                Value::Point3D(origin),
                Value::Vector3D(direction),
                Value::Float(distance),
                rows,
                layers @ ..,
            ],
        ) => {
            let scene = query_model(program, model, true)?;
            let layers = optional_layers(layers)?;
            if kind == RayHitRow3D {
                scene3d::ray_hit_row(
                    &scene,
                    *origin,
                    *direction,
                    *distance,
                    query_row(rows)?,
                    layers,
                )
                .into()
            } else {
                scene3d::ray_hit_subset(
                    &scene,
                    *origin,
                    *direction,
                    *distance,
                    &query_rows(rows)?,
                    layers,
                )
                .into()
            }
        }
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn pick(kind: GeometryFunction, inputs: &[Value], program: &Program) -> Result<Value> {
    Ok(match (kind, inputs) {
        (
            PickInRect3D,
            [
                model,
                Value::Float(yaw),
                Value::Float(pitch),
                Value::Float(distance),
                Value::Point2D(viewport),
                Value::Point2D(start),
                Value::Point2D(end),
                layers @ ..,
            ],
        ) => scene3d::pick_in_rect(
            query_model(program, model, true)?.as_ref(),
            *yaw,
            *pitch,
            *distance,
            *viewport,
            [*start, *end],
            optional_layers(layers)?,
        )
        .into(),
        (
            PickInRectCamera3D,
            [
                model,
                Value::String(camera),
                Value::Point2D(viewport),
                Value::Point2D(start),
                Value::Point2D(end),
                layers @ ..,
            ],
        ) => scene3d::pick_in_rect_camera(
            query_model(program, model, true)?.as_ref(),
            camera,
            *viewport,
            [*start, *end],
            optional_layers(layers)?,
        )
        .into(),
        (
            PickCamera3D,
            [
                model,
                Value::String(camera),
                Value::Point2D(viewport),
                Value::Point2D(pointer),
                layers @ ..,
            ],
        ) => scene3d::pick_camera(
            query_model(program, model, true)?.as_ref(),
            camera,
            *viewport,
            *pointer,
            optional_layers(layers)?,
        )
        .into(),
        (
            Pick3D,
            [
                model,
                Value::Float(yaw),
                Value::Float(pitch),
                Value::Float(distance),
                Value::Point2D(viewport),
                Value::Point2D(pointer),
                layers @ ..,
            ],
        ) => scene3d::pick_model(
            query_model(program, model, true)?.as_ref(),
            *yaw,
            *pitch,
            *distance,
            *viewport,
            *pointer,
            optional_layers(layers)?,
        )
        .into(),
        _ => return Err(invalid_operands()),
    })
}
