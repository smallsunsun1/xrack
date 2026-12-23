use super::*;
use xrack_runtime::{Point2D, Quaternion3D, Transform2D, Transform3D, Vector2D};
use xrack_syntax::builtins::GeometryFunction::*;

fn look_up(tail: &[Value]) -> Result<xrack_runtime::Vector3D> {
    match tail {
        [] => Ok(xrack_runtime::Vector3D::new(0.0, 1.0, 0.0)),
        [Value::Vector3D(up)] => Ok(*up),
        _ => Err(evaluation("invalid up vector for target orientation")),
    }
}

pub(super) fn quaternion(kind: GeometryFunction, inputs: &[Value]) -> Result<Value> {
    Ok(match (kind, inputs) {
        (QuaternionIdentity, []) => Quaternion3D::IDENTITY.into(),
        (
            QuaternionNew,
            [
                Value::Float(x),
                Value::Float(y),
                Value::Float(z),
                Value::Float(w),
            ],
        ) => Quaternion3D::new(*x, *y, *z, *w).into(),
        (QuaternionAxisAngle, [Value::Vector3D(axis), Value::Float(degrees)]) => {
            Quaternion3D::from_axis_angle(*axis, *degrees).into()
        }
        (QuaternionEuler, [Value::Vector3D(angles)]) => Quaternion3D::from_euler(*angles).into(),
        (QuaternionLookRotation, [Value::Vector3D(forward), up @ ..]) => {
            Quaternion3D::look_rotation(*forward, look_up(up)?).into()
        }
        (QuaternionLookAt, [Value::Point3D(from), Value::Point3D(target), up @ ..]) => {
            Quaternion3D::look_at(*from, *target, look_up(up)?).into()
        }
        (QuaternionCompose, [Value::Quaternion3D(first), Value::Quaternion3D(next)]) => {
            first.then(*next).into()
        }
        (QuaternionInverse, [Value::Quaternion3D(rotation)]) => rotation.inverse().into(),
        (
            QuaternionSlerp,
            [
                Value::Quaternion3D(from),
                Value::Quaternion3D(to),
                Value::Float(progress),
            ],
        ) => from.slerp(*to, *progress).into(),
        (QuaternionRotate, [Value::Quaternion3D(rotation), Value::Vector3D(vector)]) => {
            rotation.rotate(*vector).into()
        }
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn vector(kind: GeometryFunction, inputs: &[Value]) -> Result<Value> {
    Ok(match (kind, inputs) {
        (VectorDot3D, [Value::Vector3D(left), Value::Vector3D(right)]) => left.dot(*right).into(),
        (VectorAngle3D, [Value::Vector3D(left), Value::Vector3D(right)]) => {
            left.angle_between(*right).into()
        }
        (VectorCross3D, [Value::Vector3D(left), Value::Vector3D(right)]) => {
            left.cross(*right).into()
        }
        (VectorNormalized3D, [Value::Vector3D(vector)]) => vector.normalized().into(),
        (
            PlaneHit3D,
            [
                Value::ViewRay3D(ray),
                Value::Point3D(point),
                Value::Vector3D(normal),
            ],
        ) => ray.plane_hit(*point, *normal).into(),
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn track(kind: GeometryFunction, inputs: &[Value], program: &Program) -> Result<Value> {
    Ok(match (kind, inputs) {
        (QuaternionTrack, [Value::RecordList(keys)]) => {
            program.scene_projections.record_rotation_track(keys).into()
        }
        (QuaternionTrackKeys, keys) => {
            let (pairs, remainder) = keys.as_chunks::<2>();
            if pairs.is_empty() || !remainder.is_empty() {
                return Err(evaluation("invalid rotation track key pairs"));
            }
            let keys = pairs
                .iter()
                .map(|pair| match pair {
                    [Value::Float(time), Value::Quaternion3D(orientation)] => {
                        Ok((*time, *orientation))
                    }
                    _ => Err(evaluation("invalid rotation track key")),
                })
                .collect::<Result<_>>()?;
            xrack_runtime::RotationTrack3D::new(keys).into()
        }
        (QuaternionSample, [Value::RotationTrack3D(track), Value::Float(time)]) => {
            track.sample(*time).into()
        }
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn affine(kind: GeometryFunction, inputs: &[Value]) -> Result<Value> {
    Ok(match (kind, inputs) {
        (Point, [Value::Length(x), Value::Length(y)]) => Point2D::new(*x, *y).into(),
        (Vector, [Value::Length(x), Value::Length(y)]) => Vector2D::new(*x, *y).into(),
        (Identity, []) => Transform2D::IDENTITY.into(),
        (Translation, [Value::Length(x), Value::Length(y)]) => {
            Transform2D::translation(*x, *y).into()
        }
        (Rotation, [Value::Float(degrees)]) => Transform2D::rotation(*degrees).into(),
        (Scale, [Value::Float(x), Value::Float(y)]) => Transform2D::scale(*x, *y).into(),
        (Compose, [Value::Transform2D(a), Value::Transform2D(b)]) => a.then(*b).into(),
        (Around, [Value::Transform2D(transform), Value::Point2D(point)]) => {
            transform.around(*point).into()
        }
        (MapPoint, [Value::Transform2D(transform), Value::Point2D(point)]) => {
            transform.map_point(*point).into()
        }
        (Inverse2D, [Value::Transform2D(transform)]) => {
            transform.inverse().unwrap_or_default().into()
        }
        (IsInvertible2D, [Value::Transform2D(transform)]) => transform.inverse().is_some().into(),
        (IsNonsingular2D, [Value::Transform2D(transform)]) => transform.is_nonsingular().into(),
        (MapVector, [Value::Transform2D(transform), Value::Vector2D(vector)]) => {
            transform.map_vector(*vector).into()
        }
        (UnmapDirection2D, [Value::Transform2D(transform), Value::Vector2D(vector)]) => {
            transform.unmap_direction(*vector).into()
        }
        (Point3D, [Value::Float(x), Value::Float(y), Value::Float(z)]) => {
            xrack_runtime::Point3D::new(*x, *y, *z).into()
        }
        (Vector3D, [Value::Float(x), Value::Float(y), Value::Float(z)]) => {
            xrack_runtime::Vector3D::new(*x, *y, *z).into()
        }
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn spatial(kind: GeometryFunction, inputs: &[Value]) -> Result<Value> {
    Ok(match (kind, inputs) {
        (IdentityTransform3D, []) => Transform3D::IDENTITY.into(),
        (
            BasisTransform3D,
            [
                Value::Point3D(origin),
                Value::Vector3D(x),
                Value::Vector3D(y),
                Value::Vector3D(z),
            ],
        ) => Transform3D::from_basis(*origin, *x, *y, *z).into(),
        (
            TrsTransform3D,
            [
                Value::Point3D(position),
                Value::Quaternion3D(orientation),
                Value::Vector3D(scale),
            ],
        ) => Transform3D::from_trs(*position, *orientation, *scale).into(),
        (ComposeTransform3D, [Value::Transform3D(a), Value::Transform3D(b)]) => a.then(**b).into(),
        (InverseTransform3D, [Value::Transform3D(transform), Value::Transform3D(fallback)]) => {
            transform
                .inverse()
                .map(Value::from)
                .unwrap_or_else(|| Value::Transform3D(fallback.clone()))
        }
        (InvertibleTransform3D, [Value::Transform3D(transform)]) => {
            transform.is_invertible().into()
        }
        (DeterminantTransform3D, [Value::Transform3D(transform)]) => transform.determinant().into(),
        (MapPointTransform3D, [Value::Transform3D(transform), Value::Point3D(point)]) => {
            transform.map_point(*point).into()
        }
        (MapVectorTransform3D, [Value::Transform3D(transform), Value::Vector3D(vector)]) => {
            transform.map_vector(*vector).into()
        }
        (
            MapNormalTransform3D,
            [
                Value::Transform3D(transform),
                Value::Vector3D(normal),
                Value::Vector3D(fallback),
            ],
        ) => transform.map_normal(*normal).unwrap_or(*fallback).into(),
        _ => return Err(invalid_operands()),
    })
}
