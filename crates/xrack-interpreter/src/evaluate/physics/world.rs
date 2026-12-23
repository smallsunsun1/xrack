use super::*;
use xrack_syntax::builtins::PhysicsFunction::*;

fn declaration_group(tail: &[Value]) -> Result<Option<&str>> {
    match tail {
        [] => Ok(None),
        [Value::String(group)] => Ok(Some(group.as_str())),
        _ => Err(evaluation("invalid physics group argument")),
    }
}

pub(super) fn synchronize(
    kind: PhysicsFunction,
    inputs: &[Value],
    program: &Program,
    lifetime: &ComponentLifetime,
) -> Result<Value> {
    Ok(match (kind, inputs) {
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
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn lookup(kind: PhysicsFunction, inputs: &[Value]) -> Result<Value> {
    Ok(match (kind, inputs) {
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
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn clock(kind: PhysicsFunction, inputs: &[Value]) -> Result<Value> {
    Ok(match (kind, inputs) {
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
        _ => return Err(invalid_operands()),
    })
}
