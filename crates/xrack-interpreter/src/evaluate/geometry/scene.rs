use super::*;
use xrack_runtime::scene3d;
use xrack_syntax::builtins::GeometryFunction::*;

pub(super) fn nodes(kind: GeometryFunction, inputs: &[Value], program: &Program) -> Result<Value> {
    Ok(match (kind, inputs) {
        (SceneNode3D, [model, Value::String(object), Value::String(selector)]) => {
            query_model(program, model, true)?
                .scene_node(object, selector)
                .into()
        }
        (SceneNode3D, [model, Value::String(object), Value::Int(index)]) => {
            query_model(program, model, true)?
                .scene_node_at(object, *index)
                .into()
        }
        (GeometryStatus3D, [Value::SceneObjects(model), Value::String(object)]) => {
            model.geometry_status(object).to_owned().into()
        }
        (GeometryError3D, [Value::SceneObjects(model), Value::String(object)]) => {
            model.geometry_error(object).to_owned().into()
        }
        (Bounds3D, [model, layers @ ..]) => query_model(program, model, true)?
            .bounds(optional_layers(layers)?)
            .into(),
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn composition(
    kind: GeometryFunction,
    inputs: &[Value],
    program: &Program,
) -> Result<Value> {
    Ok(match (kind, inputs) {
        (SubtreeBounds3D, [model, Value::String(target), layers @ ..]) => {
            query_model(program, model, true)?
                .subtree_bounds(target, optional_layers(layers)?)
                .into()
        }
        (Combine3D, [Value::SceneObjects(shared), Value::SceneObjects(local)]) => {
            Value::SceneObjects(program.scene_projections.combine_scenes(shared, local))
        }
        (NodeReference3D, [Value::SceneObjects(model), Value::Int(row)]) => {
            model.node_reference(*row).into()
        }
        (ResolveSurfaceAnchor3D, [Value::SceneObjects(model), Value::SurfaceAnchor3D(anchor)]) => {
            xrack_runtime::scene3d::resolve_surface_anchor(model, anchor.clone()).into()
        }
        (ResolveNode3D, [Value::SceneObjects(model), Value::String(reference)]) => {
            model.resolve_node(reference).into()
        }
        (Fragment3D, [Value::RecordList(records)]) => {
            Value::SceneObjects(program.prepare_scene_variant(
                records,
                true,
                xrack_runtime::scene3d::ScenePreparation::Fragment,
            ))
        }
        (
            Mount3D,
            [
                Value::SceneObjects(fragment),
                Value::String(key),
                Value::Point3D(position),
                options @ ..,
            ],
        ) => {
            let active = matches!(options.first(), None | Some(Value::Bool(true)));
            let orientation = match options.get(1) {
                Some(Value::Quaternion3D(value)) => *value,
                _ => xrack_runtime::Quaternion3D::IDENTITY,
            };
            let scale = match options.get(2) {
                Some(Value::Vector3D(value)) => *value,
                _ => xrack_runtime::Vector3D::new(1.0, 1.0, 1.0),
            };
            Value::SceneObjects(fragment.mount_fragment(key, *position, orientation, scale, active))
        }
        (
            Attach3D,
            [
                Value::SceneObjects(scene),
                Value::String(parent),
                Value::SceneObjects(child),
                Value::String(key),
                options @ ..,
            ],
        ) => {
            let active = matches!(options.first(), None | Some(Value::Bool(true)));
            Value::SceneObjects(
                program
                    .scene_projections
                    .attach_scene(scene, parent, child, key, active),
            )
        }
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn repeat(kind: GeometryFunction, inputs: &[Value], program: &Program) -> Result<Value> {
    Ok(match (kind, inputs) {
        (
            Repeat3D,
            [
                Value::SceneObjects(fragment),
                keys,
                Value::InstanceTable3D(placements),
            ],
        ) => {
            let keys = match keys {
                Value::StringModel(keys) => std::borrow::Cow::Owned(keys.snapshot()),
                Value::StringList(keys) => std::borrow::Cow::Borrowed(keys.as_slice()),
                _ => return Err(evaluation("expected string keys for the repeated scene")),
            };
            Value::SceneObjects(fragment.repeat_fragment(&keys, placements))
        }
        (RepeatRows3D, [Value::SceneObjects(fragment), Value::RecordList(rows)]) => {
            Value::SceneObjects(program.scene_projections.repeat_record_rows(fragment, rows))
        }
        (GridIndices3D, [Value::Int(columns), Value::Int(count)]) => {
            Value::IntModel(xrack_runtime::scene3d::grid_indices(*columns, *count))
        }
        (Prepare3D, [Value::RecordList(records)]) => {
            Value::SceneObjects(program.prepare_scene_variant(
                records,
                true,
                xrack_runtime::scene3d::ScenePreparation::Mountable,
            ))
        }
        (Prepare3D, [Value::RecordList(records), Value::PhysicsWorld3D(world)]) => {
            Value::SceneObjects(
                program
                    .prepare_scene_variant(
                        records,
                        true,
                        xrack_runtime::scene3d::ScenePreparation::Mountable,
                    )
                    .resolve_physics(world),
            )
        }
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn instance_table(
    kind: GeometryFunction,
    inputs: &[Value],
    program: &Program,
) -> Result<Value> {
    Ok(match (kind, inputs) {
        (PrepareInstanceTable3D, [Value::RecordList(rows)]) => {
            program.scene_projections.record_instance_table(rows).into()
        }
        (
            SliceInstanceTable3D,
            [
                Value::InstanceTable3D(table),
                Value::Int(start),
                Value::Int(count),
            ],
        ) => table.slice(*start, *count).into(),
        (TableInstance3D, [Value::InstanceTable3D(table), Value::Int(index)]) => {
            table.instance(*index).into()
        }
        (RandomInstanceTable3D, [Value::Record(settings)]) => {
            xrack_runtime::InstanceTable3D::from_random(scene3d::SceneRandomInstances::from_record(
                settings,
            ))
            .into()
        }
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn projection(
    kind: GeometryFunction,
    inputs: &[Value],
    program: &Program,
) -> Result<Value> {
    Ok(match (kind, inputs) {
        (
            Project3D,
            [
                Value::Float(yaw),
                Value::Float(pitch),
                Value::Float(distance),
                Value::Point2D(viewport),
                Value::Point3D(point),
            ],
        ) => scene3d::project(*yaw, *pitch, *distance, *viewport, *point).into(),
        (
            Unproject3D,
            [
                Value::Float(yaw),
                Value::Float(pitch),
                Value::Float(distance),
                Value::Point2D(viewport),
                Value::Point2D(point),
                Value::Float(depth),
                Value::Point3D(fallback),
            ],
        ) => scene3d::unproject(
            *yaw, *pitch, *distance, *viewport, *point, *depth, *fallback,
        )
        .into(),
        (
            ProjectCamera3D,
            [
                model,
                Value::String(id),
                Value::Point2D(viewport),
                Value::Point3D(point),
            ],
        ) => scene3d::project_camera(
            query_model(program, model, false)?.as_ref(),
            id,
            *viewport,
            *point,
        )
        .into(),
        (
            UnprojectCamera3D,
            [
                model,
                Value::String(id),
                Value::Point2D(viewport),
                Value::Point2D(point),
                Value::Float(depth),
                Value::Point3D(fallback),
            ],
        ) => scene3d::unproject_camera(
            query_model(program, model, false)?.as_ref(),
            id,
            *viewport,
            *point,
            *depth,
            *fallback,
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
            SceneInstance3D,
            [
                model,
                Value::Int(row),
                Value::Int(node),
                Value::Int(instance),
            ],
        ) => query_model(program, model, true)?
            .instance([*row, *node, *instance])
            .into(),
        (
            SceneInstanceCamera3D,
            [
                model,
                Value::String(camera),
                Value::Point2D(viewport),
                Value::Int(row),
                Value::Int(node),
                Value::Int(instance),
            ],
        ) => query_model(program, model, true)?
            .instance_camera(camera, *viewport, [*row, *node, *instance])
            .into(),
        (
            SceneInstanceOrbit3D,
            [
                model,
                Value::Float(yaw),
                Value::Float(pitch),
                Value::Float(distance),
                Value::Point2D(viewport),
                Value::Int(row),
                Value::Int(node),
                Value::Int(instance),
            ],
        ) => query_model(program, model, true)?
            .instance_orbit(
                [*yaw, *pitch, *distance],
                *viewport,
                [*row, *node, *instance],
            )
            .into(),
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn path(kind: GeometryFunction, inputs: &[Value]) -> Result<Value> {
    Ok(match (kind, inputs) {
        (PathLength3D, [Value::SceneObjects(model), Value::String(path)]) => {
            Value::Float(model.path_length(path))
        }
        (
            PathPosition3D,
            [
                Value::SceneObjects(model),
                Value::String(path),
                Value::Float(progress),
                Value::Point3D(fallback),
            ],
        ) => model
            .path_position(path, *progress)
            .unwrap_or(*fallback)
            .into(),
        (
            PathTangent3D,
            [
                Value::SceneObjects(model),
                Value::String(path),
                Value::Float(progress),
                Value::Vector3D(fallback),
            ],
        ) => model
            .path_tangent(path, *progress)
            .unwrap_or(*fallback)
            .into(),
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn coordinates(
    kind: GeometryFunction,
    inputs: &[Value],
    program: &Program,
) -> Result<Value> {
    Ok(match (kind, inputs) {
        (
            MapPosition3D,
            [
                model,
                Value::String(from),
                Value::String(to),
                Value::Point3D(position),
                Value::Point3D(fallback),
            ],
        ) => query_model(program, model, false)?
            .map_position(from, to, *position)
            .unwrap_or(*fallback)
            .into(),
        (
            kind @ (MapDirection3D | MapVector3D),
            [
                model,
                Value::String(from),
                Value::String(to),
                Value::Vector3D(direction),
                Value::Vector3D(fallback),
            ],
        ) => {
            let model = query_model(program, model, false)?;
            let mapped = if kind == MapDirection3D {
                model.map_direction(from, to, *direction)
            } else {
                model.map_vector(from, to, *direction)
            };
            mapped.unwrap_or(*fallback).into()
        }
        (NodePosition3D, [model, Value::String(node), Value::Point3D(fallback)]) => {
            query_model(program, model, false)?
                .node_position(node)
                .unwrap_or(*fallback)
                .into()
        }
        (NodeOrientation3D, [model, Value::String(node), Value::Quaternion3D(fallback)]) => {
            query_model(program, model, false)?
                .node_orientation(node)
                .unwrap_or(*fallback)
                .into()
        }
        (NodeTransform3D, [model, Value::String(node), Value::Transform3D(fallback)]) => {
            query_model(program, model, false)?
                .node_transform(node)
                .map(Value::from)
                .unwrap_or_else(|| Value::Transform3D(fallback.clone()))
        }
        (NodeScale3D, [model, Value::String(node), Value::Vector3D(fallback)]) => {
            query_model(program, model, false)?
                .node_scale(node)
                .unwrap_or(*fallback)
                .into()
        }
        _ => return Err(invalid_operands()),
    })
}
