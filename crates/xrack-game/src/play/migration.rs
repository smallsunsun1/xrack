//! Transfer only compatible live state when upgrading a save or editing a running map.
use super::*;
use crate::{GameModules, abilities, save::SceneSave};
use xrack_ecs::Entity;

pub struct Migration<'a> {
    previous: &'a World,
    prior_layer: &'a ObjectLayer,
    modules: &'a GameModules<PhysicsBridge>,
    runtime_registry: &'a Registry,
    source: &'a WorldMap,
    map: &'a WorldMap,

    same_ground: bool,
}

impl<'a> Migration<'a> {
    pub fn new(
        previous: &'a World,
        prior_layer: &'a ObjectLayer,
        modules: &'a GameModules<PhysicsBridge>,
        runtime_registry: &'a Registry,
        source: &'a WorldMap,
        map: &'a WorldMap,
    ) -> Self {
        Self {
            previous,
            prior_layer,
            modules,
            runtime_registry,
            source,
            map,

            same_ground: source.tiles == map.tiles
                && source.tile_size == map.tile_size
                && source.scene.terrain == map.scene.terrain,
        }
    }

    /// Return true when a compatible actor existed in the previous scene.
    pub fn transfer(
        &self,
        world: &mut World,
        layer: &ObjectLayer,
        e: Entity,
        key: u32,
    ) -> io::Result<bool> {
        let (source, map) = (self.source, self.map);
        let parent = map.scene.parent_id(key);

        let current = map.scene.components(key);
        let original = source.scene.components(key);
        let old_world = self.previous;
        let previous = self.prior_layer.entity(key).filter(|&old| {
            old_world
                .get::<Placement>(old)
                .zip(world.get::<Placement>(e))
                .is_some_and(|(a, b)| a.kind == b.kind)
        });
        if let Some(old) = previous {
            let mut records = self
                .runtime_registry
                .capture_checked(old_world, old)
                .map_err(io::Error::other)?;
            let context = crate::components::MigrationContext {
                registry: self.modules.registry(),
                original,
                current,
                previous: old_world,
                actor: old,
                same_ground: self.same_ground,
            };
            let same = |name: &str| context.unchanged(name);
            records.retain(|name, _| self.modules.components().retain(name, &context));
            self.runtime_registry
                .apply(world, e, &records)
                .map_err(io::Error::other)?;
            if same("Attributes") && (!same("SkillSet") || !same("Skill")) {
                migrate_cooldowns((old_world, old), world, e)?;
            }
            self.remap_effects(world, layer, e, key)?;
            if source.scene.parent_id(key) == parent
                && same("Motion")
                && same(crate::scene::TRANSFORM)
                && parent.is_none_or(|id| source.world_pose(id).ok() == map.world_pose(id).ok())
                && old_world.get::<Placement>(old) == world.get::<Placement>(e)
                && source.scene.terrain == map.scene.terrain
                && pivot(source, key) == pivot(map, key)
            {
                SceneSave::transfer_motion((old_world, self.prior_layer, old), (world, layer, e))?;
                if let Some(value) = old_world.get::<LocalTransform>(old) {
                    world
                        .insert(e, *value)
                        .map_err(|_| invalid("Cannot migrate transform"))?;
                }
                if world.has::<Velocity>(e)
                    && let Some(v) = old_world.get::<Velocity>(old)
                {
                    world
                        .insert(e, *v)
                        .map_err(|_| invalid("Cannot migrate velocity"))?;
                }
            }
        }

        Ok(previous.is_some())
    }

    // Status stacks are grouped by (source, slot), even on a different
    // target. Resolve using the source loadout, independent of map order.
    fn remap_effects(
        &self,
        world: &mut World,
        layer: &ObjectLayer,
        actor: Entity,
        key: u32,
    ) -> io::Result<()> {
        if let Some(mut flights) = world.remove::<Flights>(actor) {
            flights
                .shots
                .retain_mut(|shot| self.remap_slot(world, layer, key, &mut shot.slot));
            if !flights.shots.is_empty() {
                world
                    .insert(actor, flights)
                    .map_err(|_| invalid("Cannot migrate projectiles"))?;
            }
        }
        if let Some(mut effects) = world.remove::<Afflictions>(actor) {
            effects.active.retain_mut(|effect| {
                self.remap_slot(world, layer, effect.source, &mut effect.slot)
            });
            if !effects.active.is_empty() {
                world
                    .insert(actor, effects)
                    .map_err(|_| invalid("Cannot migrate status effects"))?;
            }
        }
        Ok(())
    }
    fn remap_slot(&self, world: &World, layer: &ObjectLayer, id: u32, slot: &mut u32) -> bool {
        let Some(old) = self.prior_layer.entity(id) else {
            return false;
        };
        let Some(actor) = layer.entity(id) else {
            return false;
        };
        let previous = self.previous;
        if previous.get::<Placement>(old).map(|p| &p.kind)
            != world.get::<Placement>(actor).map(|p| &p.kind)
        {
            return false;
        }
        let current = world.get::<SkillSet>(actor);
        let Some(set) = previous.get::<SkillSet>(old) else {
            return *slot == 0 && current.is_none();
        };
        let key = if *slot == 0 {
            Some(&set.primary)
        } else {
            set.additional.get(*slot as usize - 1).map(|s| &s.key)
        };
        let Some(replacement) = key.and_then(|k| current?.slot(k)) else {
            return false;
        };
        *slot = replacement;
        true
    }
}

// Slot zero lives on Vitals, other slots live on SlotTimers. Only keys survive
// edits to the hotbar. A brand new key must never inherit the old slot's lock.
fn migrate_cooldowns(
    (previous, old): (&World, Entity),
    world: &mut World,
    e: Entity,
) -> io::Result<()> {
    let old_set = previous.get::<SkillSet>(old);
    let new_set = world.get::<SkillSet>(e);
    let remaining = |key: &str| {
        old_set
            .and_then(|s| s.slot(key))
            .and_then(|slot| abilities::remaining(previous, old, slot).ok())
            .unwrap_or_default()
    };
    let primary = new_set.map_or(0, |s| remaining(&s.primary));
    let timers = new_set
        .map(|s| {
            s.additional
                .iter()
                .map(|slot| remaining(&slot.key))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if let Some(v) = world.get_mut::<Vitals>(e) {
        v.cooldown = primary;
        v.casting = 0;
    }
    world.remove::<SlotTimers>(e);
    if timers.iter().any(|&n| n != 0) {
        world
            .insert(e, SlotTimers { remaining: timers })
            .map_err(|_| invalid("Cannot migrate skill cooldowns"))?;
    }
    Ok(())
}
