//! Portable runtime for authored worlds. This module has no editor, script
//! compiler, device or file picker dependencies. All identifiers in scene
//! records and action tapes are stable placement IDs.
mod actors;
mod bootstrap;
mod simulation;
pub use bootstrap::{ActorSetup, SceneWorld, activate_actor, check_graph};
pub use simulation::SceneSystems;
pub mod bodies;
mod checkpoint;
pub use checkpoint::{restore_scene, validate_upgrade};
mod character;
mod commands;
mod controls;
pub use commands::{
    SkillStatus, current_dialogue, ground_actor, pending_choice, skills, target_for,
};
mod declarations;
mod detection;
mod groups;
mod migration;
mod movement;
mod roster;
pub use migration::Migration;
pub use roster::{
    Roster, TreeHandle, TreeSpawner, prototype, resolve_tree, spawned_trees, world_pose,
};
mod domains;
#[cfg(test)]
mod reliability;
#[cfg(test)]
mod tests;
pub(crate) mod tick;
mod time;
pub use domains::{LocalStep, TimeDomain, TimeMode};
pub use tick::{SceneAccess, SceneHost, step_scene};
#[doc(hidden)]
pub use tick::{finish_scene, prepare_scene};
pub use time::{Pacing, Realtime, SceneTime};
mod differences;
mod observation;
mod platform;
mod playback;
mod registry;
pub mod replay;
mod replay_check;
mod sound;
mod sprite;
pub mod sync;
pub use actors::*;
pub use bodies::validate_bodies;
use movement::Movement;
pub use movement::{Behavior, Cursor, Destination, Drive, walk_step};
pub use registry::modules;
use std::{collections::BTreeMap, io, time::Duration};
fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}
fn dimensions(map: &WorldMap) -> (f64, f64, f64) {
    map.scene_units()
}
use crate::activity::{ActorTimer, Facts, Sequence, TimerElapsed};
use crate::atlas::Flipbook;
use crate::navigation::TopDownController;
use crate::{FixedTime, spawn::Spawned};
use crate::{
    GameApp, Plugin,
    map::{ObjectLayer, Placement, WorldMap},
    physics::{Body, BodyMode, PhysicsBridge, Shape, Velocity},
    transform::{GlobalTransform, LocalTransform},
};
use crate::{
    abilities::{AbilityControl, SkillSet, SlotActivated, SlotTimers},
    animation::{Animator, Player},
    brain::{Brain, CastOrder, Decision},
    combat::{Attributes, Skill, Vitals},
    delivery::{Afflictions, Delivery, Expired, Flights, Impact},
    melee::{
        AttackSet, ComboQueued, Contact as WeaponContact, HurtSphere, Miss, SocketSample, Stagger,
        Staggered, Swing,
    },
    perception::{Engagement, Faction, Perception, TargetChanged},
    pursuit::{Corridor, Pursuit, PursuitMesh},
};
use xrack_ecs::EntityRef;
use xrack_ecs::Optional;
use xrack_ecs::Resource;
use xrack_ecs::{
    AssetRef, Component, EditError, Read, Reflect, Registry, Schedule, System, World, Write,
};
use xrack_runtime::scene3d::Vector3D;

use crate::inventory::{Inventory, LootEvent, LootTable};
use crate::squad::{SquadGoal, SquadNavigation};
use crate::{
    physics::{CharacterMotor, Vehicle},
    transit::{Junction, LaneGraph, TransitPlugin, Traveler},
};
/// Simulation interval shared by local Play, recorded inputs and offline capture.
pub const STEP: Duration = Duration::from_millis(20);
pub const TICKS_PER_SECOND: u32 = 1_000_000_000 / STEP.as_nanos() as u32;
const NAME: &str = "Motion";

#[derive(Resource, Default, Clone, Reflect)]
pub struct SessionStats {
    pub spawned: u64,
    pub retired: u64,
    pub casts: u64,
    pub defeats: u64,
}
pub struct Ready(pub xrack_ecs::Entity, pub u32);
pub struct Second(pub xrack_ecs::Entity, pub i64);
pub struct SceneCue(pub xrack_ecs::Entity, pub i32);
fn scene_cues(
    world: &mut World,
    map: &WorldMap,
    layer: &ObjectLayer,
    tick: u64,
    initial: bool,
) -> io::Result<()> {
    let Some(film) = map.scene.cinematic.as_ref().filter(|f| f.autoplay) else {
        return Ok(());
    };
    // One 20 ms step can cross at most one 30 fps cue boundary. Compare
    // unwrapped frame numbers before reducing them to the repeat interval.
    let number = |step: u64| {
        u128::from(step) * STEP.as_millis() * u128::from(crate::view::cinematic::FPS) / 1000
    };
    let period = u128::from(film.end) + 1;
    for (&id, track) in &film.actors {
        if track.muted || track.cues.is_empty() {
            continue;
        }
        let Some(entity) = layer.entity(id).filter(|e| world.contains(*e)) else {
            continue;
        };
        if !initial && !LocalStep::active(world, entity) {
            continue;
        }
        let current = LocalStep::frame(world, entity, tick);
        let last = number(current);
        let first = if initial {
            last
        } else {
            number(current.saturating_sub(u64::from(LocalStep::count(world, entity)))) + 1
        };
        for at in first..=last {
            if !film.repeat && at >= period {
                break;
            }
            if let Some(&code) = track.cues.get(&((at % period) as u32)) {
                world.send(SceneCue(entity, code));
            }
        }
    }
    Ok(())
}

fn match_poses(world: &mut World, clock: FixedTime) -> Result<(), &'static str> {
    let actors = world
        .query::<crate::motion::MotionMatching>()
        .map(|(e, _)| e)
        .collect::<Vec<_>>();
    for e in actors {
        if !LocalStep::active(world, e) {
            continue;
        }
        let mut clock = clock;
        clock.tick = LocalStep::frame(world, e, clock.tick);
        let yaw = world.get::<Appearance>(e).map_or(0., |v| f64::from(v.yaw));
        crate::motion::update_matching(world, e, clock, yaw)?;
    }
    Ok(())
}
