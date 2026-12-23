use super::*;
use xrack_syntax::builtins::PhysicsFunction::*;

pub(super) fn controller(kind: PhysicsFunction, inputs: &[Value]) -> Result<Value> {
    Ok(match (kind, inputs) {
        (
            AddCharacter,
            [
                Value::PhysicsWorld3D(world),
                Value::Point3D(center),
                Value::Float(radius),
                Value::Float(segment),
            ],
        ) => world.add_character(*center, *radius, *segment).into(),
        (
            SetCharacterMovement,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Vector3D(velocity),
            ],
        ) => world.set_character_movement(*body, *velocity).into(),
        (
            SetCharacterGravity,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Vector3D(gravity),
            ],
        ) => world.set_character_gravity(*body, *gravity).into(),
        (
            SetCharacterMidAirControl,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Bool(enabled),
            ],
        ) => world.set_character_mid_air_control(*body, *enabled).into(),
        (
            SetCharacterInheritPlatformVelocity,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Bool(enabled),
            ],
        ) => world
            .set_character_inherit_platform_velocity(*body, *enabled)
            .into(),
        (
            SetCharacterClimbing,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Bool(enabled),
            ],
        ) => world.set_character_climbing(*body, *enabled).into(),
        (CharacterClimbing, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_climbing(*body).into()
        }
        (
            SetCharacterShape,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Float(radius),
                Value::Float(segment_height),
            ],
        ) => world
            .set_character_shape(*body, *radius, *segment_height)
            .into(),
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn movement(kind: PhysicsFunction, inputs: &[Value]) -> Result<Value> {
    Ok(match (kind, inputs) {
        (
            SetCharacterOptions,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Float(step_height),
                Value::Float(snap_distance),
                Value::Float(max_slope),
                Value::Float(push_mass),
            ],
        ) => world
            .set_character_options(*body, *step_height, *snap_distance, *max_slope, *push_mass)
            .into(),
        (
            SetCharacterWallOptions,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Float(slide),
                Value::Float(jump),
                Value::Float(lock),
            ],
        ) => world
            .set_character_wall_options(*body, *slide, *jump, *lock)
            .into(),
        (
            JumpCharacter,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Float(speed),
            ],
        ) => world.jump_character(*body, *speed).into(),
        (
            RequestCharacterJump,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Float(speed),
                Value::Float(buffer_seconds),
                Value::Float(coyote_seconds),
            ],
        ) => world
            .request_character_jump(*body, *speed, *buffer_seconds, *coyote_seconds)
            .into(),
        (
            ReleaseCharacterJump,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Float(factor),
            ],
        ) => world.release_character_jump(*body, *factor).into(),
        (
            SetCharacterAirJumps,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Int(count),
                Value::Float(speed),
            ],
        ) => world.set_character_air_jumps(*body, *count, *speed).into(),
        (CharacterAirJumpsLeft, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_air_jumps_left(*body).into()
        }
        (CharacterAirJumpCount, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_air_jump_count(*body).into()
        }
        (
            TeleportCharacter,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Point3D(center),
            ],
        ) => world.teleport_character(*body, *center).into(),
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn state(kind: PhysicsFunction, inputs: &[Value]) -> Result<Value> {
    Ok(match (kind, inputs) {
        (IsCharacter, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.is_character(*body).into()
        }
        (CharacterGrounded, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_grounded(*body).into()
        }
        (CharacterHitWall, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_hit_wall(*body).into()
        }
        (CharacterWallNormal, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_wall_normal(*body).into()
        }
        (CharacterWallSliding, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_wall_sliding(*body).into()
        }
        (CharacterWallJumpCount, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_wall_jump_count(*body).into()
        }
        (CharacterHitCeiling, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_hit_ceiling(*body).into()
        }
        (CharacterCollisions, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_collisions(*body).into()
        }
        (CharacterSupport, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_support(*body).into()
        }
        (CharacterCarriedMotion, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_carried_motion(*body).into()
        }
        (CharacterJumpCount, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            world.character_jump_count(*body).into()
        }
        (
            SetCharacterHitReports,
            [
                Value::PhysicsWorld3D(world),
                Value::Int(body),
                Value::Bool(enabled),
            ],
        ) => world.set_character_hit_reports(*body, *enabled).into(),
        (CharacterHits, [Value::PhysicsWorld3D(world), Value::Int(body)]) => {
            Value::PhysicsContact3DList(world.character_hits(*body).into())
        }
        _ => return Err(invalid_operands()),
    })
}
