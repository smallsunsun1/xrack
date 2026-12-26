//! Comparisons run only during an action trial. Never depend on ECS allocation
//! order or device IDs. Strict adds the checkpoint without replacing events.
use super::{Placement, World, replay::ReplayMode};
use crate::{components::ComponentPlan, save::SceneSave};
use std::{collections::BTreeMap, io};

pub fn fingerprint(
    world: &World,
    tick: u64,
    plan: &ComponentPlan,
    time: &super::SceneTime,
    mode: ReplayMode,
    checkpoint: impl FnOnce() -> io::Result<SceneSave>,
) -> io::Result<u64> {
    let mut check = tick;
    if mode == ReplayMode::Input {
        return Ok(check);
    }

    if !time.empty() {
        mix(&mut check, time.film_tick(tick));
        for (&id, &(elapsed, phase)) in &time.clocks {
            for value in [u64::from(id), elapsed, u64::from(phase)] {
                mix(&mut check, value);
            }
        }
    }
    let mut actors: Vec<_> = world.query::<Placement>().map(|(e, p)| (p.id, e)).collect();
    actors.sort_unstable_by_key(|&(id, _)| id);
    for (id, actor) in actors {
        mix(&mut check, id.into());
        if let Some(pose) = world.get::<super::LocalTransform>(actor) {
            for v in pose.0.coefficients() {
                mix(&mut check, v.to_bits());
            }
        }
        plan.observe(world, actor, &mut |n| mix(&mut check, n));
    }
    sample_interactions(&mut check, world);
    let id = |e| world.get::<Placement>(e).map_or(0, |p| u64::from(p.id));
    for event in world.current_events::<super::SlotActivated>() {
        for v in [1, id(event.actor), id(event.target), u64::from(event.slot)] {
            mix(&mut check, v);
        }
    }
    for event in world.current_events::<crate::combat::CombatEvent>() {
        use crate::combat::CombatEvent::*;
        match *event {
            Defeated { source, target } => {
                for v in [2, id(source), id(target)] {
                    mix(&mut check, v);
                }
            }
            Launched {
                source,
                target,
                slot,
            } => {
                for v in [3, id(source), id(target), slot.into()] {
                    mix(&mut check, v);
                }
            }
            Cast {
                source,
                target,
                kind,
                amount,
                absorbed,
            } => {
                for v in [
                    4,
                    id(source),
                    id(target),
                    kind as u64,
                    amount.into(),
                    absorbed.into(),
                ] {
                    mix(&mut check, v);
                }
            }
            Rejected { source, .. } => {
                for v in [5, id(source)] {
                    mix(&mut check, v);
                }
            }
        }
    }
    if mode == ReplayMode::Strict {
        for byte in checkpoint()?.encode()? {
            mix(&mut check, byte.into());
        }
    }
    Ok(check)
}

fn mix(check: &mut u64, value: u64) {
    *check = (*check ^ value).wrapping_mul(0x100000001b3);
}

/// An unowned gate or sensor may change state without moving any player.
/// Fold gameplay observations in stable scene order, never ECS slot order.
fn sample_interactions(check: &mut u64, world: &super::World) {
    use crate::physics::{
        Area2D, Area3D, AreaEvent2D, AreaEvent3D, AreaPhase, Collider2D, CollisionLayers,
        RayCast2D, RayCast3D,
    };
    let mut add = |n: u64| mix(check, n);
    for message in world.current_events::<crate::groups::GroupMessage>() {
        for actor in [message.sender, message.recipient] {
            add(world.get::<Placement>(actor).map_or(0, |p| p.id as u64));
        }
        add(message.group.len() as u64);
        for byte in message.group.bytes() {
            add(byte.into());
        }
        add(message.value as u64);
    }
    if let Some(facts) = world.resource::<super::Facts>() {
        for pair in &facts.entries {
            add(pair.key.len() as u64);
            for byte in pair.key.bytes() {
                add(byte.into());
            }
            add(pair.value as u64);
        }
    }
    let ray_settings =
        |tag: u64, enabled: bool, filter: &crate::physics::RayFilter, add: &mut dyn FnMut(u64)| {
            add(tag | u64::from(enabled) | (u64::from(filter.exclude_parent) << 1));
            add(filter.exceptions.len() as u64);
            for reference in &filter.exceptions {
                add(reference.id().unwrap_or_default().into());
            }
        };
    let mut observations = BTreeMap::new();
    for actor in world
        .query::<Area2D>()
        .map(|(e, _)| e)
        .chain(world.query::<RayCast2D>().map(|(e, _)| e))
        .chain(world.query::<Area3D>().map(|(e, _)| e))
        .chain(world.query::<RayCast3D>().map(|(e, _)| e))
        .chain(world.query::<Collider2D>().map(|(e, _)| e))
        .chain(world.query::<CollisionLayers>().map(|(e, _)| e))
    {
        if let Some(p) = world.get::<Placement>(actor) {
            observations.insert(p.id, actor);
        }
    }
    for (id, e) in observations {
        add(id.into());
        let f = CollisionLayers::of(world, e);
        add(u64::from(f.layer) << 32 | u64::from(f.mask));
        if let Some(solid) = world.get::<Collider2D>(e) {
            add(0x100 | u64::from(solid.enabled));
        }
        if let Some(area) = world.get::<Area2D>(e) {
            add(0x200 | u64::from(area.monitoring) | (u64::from(area.monitorable) << 1));
            add(area.members().len() as u64);
            for target in area.members() {
                add(u64::from(target.id) << 1 | u64::from(target.area));
            }
        }
        if let Some(ray) = world.get::<RayCast2D>(e) {
            ray_settings(0x300, ray.enabled, &ray.filter, &mut add);
            if let Some(report) = ray.result {
                add(u64::from(report.hit.target.id) << 1 | u64::from(report.hit.target.area));
                for v in report.point.into_iter().chain(report.hit.contact.normal) {
                    add(v.to_bits());
                }
            }
        }
        if let Some(area) = world.get::<Area3D>(e) {
            add(0x600 | u64::from(area.monitoring) | u64::from(area.monitorable) << 1);
            add(area.members().len() as u64);
            for target in area.members() {
                add(u64::from(target.id) << 1 | u64::from(target.area));
            }
        }
        if let Some(ray) = world.get::<RayCast3D>(e) {
            ray_settings(0x700, ray.enabled, &ray.filter, &mut add);
            if let Some(hit) = ray.result {
                add(u64::from(hit.target.id) << 1 | u64::from(hit.target.area));
                for v in hit.point.into_iter().chain(hit.normal) {
                    add(v.to_bits());
                }
            }
        }
    }
    for event in world.current_events::<AreaEvent2D>() {
        if let Some(owner) = world.get::<Placement>(event.observer) {
            add(match event.phase {
                AreaPhase::Exited => 0x401,
                AreaPhase::Entered => 0x402,
                AreaPhase::Crossed => 0x403,
            });
            add(owner.id.into());
            add(u64::from(event.target.id) << 1 | u64::from(event.target.area));
        }
    }
    for event in world.current_events::<AreaEvent3D>() {
        if let Some(owner) = world.get::<Placement>(event.observer) {
            add(match event.phase {
                AreaPhase::Exited => 0x801,
                AreaPhase::Entered => 0x802,
                AreaPhase::Crossed => 0x803,
            });
            add(owner.id.into());
            add(u64::from(event.target.id) << 1 | u64::from(event.target.area));
        }
    }
    for marker in world.current_events::<crate::atlas::SpriteMarker>() {
        if let Some(owner) = world.get::<Placement>(marker.actor) {
            add(0x500);
            add(owner.id.into());
            add(marker.frame.into());
            add(marker.count);
            for &b in marker.name.as_bytes() {
                add(b.into());
            }
        }
    }
}
