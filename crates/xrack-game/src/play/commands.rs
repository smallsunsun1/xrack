//! Scene commands use stable placement IDs, never host selections or device events.
use super::*;
use crate::{
    GameplayCommand, abilities,
    activity::Facts,
    animation::MotionPlayback,
    campaign::Campaign,
    combat::{self, Rejected, SkillKind},
    gameplay::CastError,
    graph::MotionGraph,
    groups::{Delivery, Groups},
};
use xrack_ecs::Entity;
#[derive(Clone, Debug)]
pub struct SkillStatus {
    pub key: String,
    /// Remaining fixed steps, independent of display FPS.
    pub cooldown: u32,
}

pub fn skills(world: &World, actor: Entity) -> Vec<SkillStatus> {
    if !world.has::<Skill>(actor) {
        return vec![];
    }
    let set = world.get::<SkillSet>(actor);
    let first = set.map_or("primary", |s| s.primary.as_str());
    std::iter::once(first)
        .chain(
            set.into_iter()
                .flat_map(|s| s.additional.iter().map(|v| v.key.as_str())),
        )
        .enumerate()
        .map(|(slot, key)| SkillStatus {
            key: key.into(),
            cooldown: abilities::remaining(world, actor, slot as u32).unwrap_or_default(),
        })
        .collect()
}

pub fn target_for(world: &World, source: Entity, slot: u32) -> Option<u32> {
    let skill = abilities::skill(world, source, slot).ok()?;
    if let Some(id) = skill.target.id() {
        return Some(id);
    }
    if skill.kind != SkillKind::Damage {
        return Some(world.get::<Placement>(source)?.id);
    }
    combat::nearest_opponent(world, source, skill.range)
}
pub fn pending_choice(world: &World) -> Option<(u32, u32, &str, &str, &str)> {
    world
        .join::<Sequence, Placement>()
        .filter_map(|(_, track, p)| {
            let (text, yes, no) = track.choice()?;
            Some((p.id, track.cursor, text, yes, no))
        })
        .min_by_key(|item| item.0)
}
/// Blocking choices take priority over timed lines. Both use persistent
/// placement IDs so host and player make the same selection on a tie.
pub fn current_dialogue(world: &World) -> Option<(u32, u32, &str, &str, &str)> {
    pending_choice(world).or_else(|| {
        world
            .join::<Sequence, Placement>()
            .filter_map(|(_, track, p)| Some((p.id, track.cursor, track.dialogue()?, "", "")))
            .min_by_key(|item| item.0)
    })
}
pub fn ground_actor(
    world: &World,
    layer: &ObjectLayer,
    map: &WorldMap,
    target: [f64; 2],
    actor: Option<u32>,
) -> io::Result<xrack_ecs::Entity> {
    let (w, h, scale) = dimensions(map);
    if !target.iter().all(|v| v.is_finite())
        || target[0].abs() > w / (2. * scale)
        || target[1].abs() > h / (2. * scale)
    {
        return Err(invalid("Target outside map"));
    }
    let e = map
        .objects
        .iter()
        .filter(|o| {
            actor.map_or_else(|| o.kind == "spawn", |key| key == o.id)
                && map.scene.parent_id(o.id).is_none()
        })
        .filter_map(|o| layer.entity(o.id))
        .find(|&id| !world.get::<Motion>(id).is_some_and(|m| m.gravity))
        .ok_or_else(|| invalid("Requires a root with gravity off spawn"))?;
    Ok(e)
}

impl SceneWorld {
    pub fn issue(&mut self, event: &GameplayCommand) -> io::Result<()> {
        self.systems.issue_live(
            &mut self.trial,
            &mut self.app.world,
            &self.scene,
            &self.layer,
            None,
            event,
        )
    }
}
impl SceneSystems {
    /// Validate and record external commands exactly once. AI and script actions
    /// are simulated again and therefore never injected from the tape.
    pub fn issue_live(
        &mut self,
        trial: &mut replay::Trial,
        world: &mut World,
        scene: &WorldMap,
        layer: &ObjectLayer,
        campaign: Option<&Campaign>,
        event: &GameplayCommand,
    ) -> io::Result<()> {
        if trial.is_replaying() {
            return Err(invalid("Take control before issuing live commands"));
        }
        self.issue(world, scene, layer, campaign, event)?;
        if trial.is_recording() {
            trial.order(event.clone());
        }
        Ok(())
    }
    pub fn issue(
        &mut self,
        world: &mut World,
        scene: &WorldMap,
        layer: &ObjectLayer,
        campaign: Option<&Campaign>,
        event: &GameplayCommand,
    ) -> io::Result<()> {
        crate::app::check_committed_world(world)?;
        event.validate()?;
        Commands {
            world,
            scene,
            layer,
            campaign,
            systems: self,
        }
        .apply(event)
    }
}
struct Commands<'a> {
    world: &'a mut World,
    scene: &'a WorldMap,
    layer: &'a ObjectLayer,
    campaign: Option<&'a Campaign>,
    systems: &'a mut SceneSystems,
}
impl Commands<'_> {
    fn apply(&mut self, event: &GameplayCommand) -> io::Result<()> {
        match *event {
            GameplayCommand::Interlude {
                pulses,
                film,
                dialogue,
            } => {
                self.systems
                    .time
                    .advance(self.world, self.scene, pulses, film, dialogue)?;
            }
            GameplayCommand::Passage {
                network,
                link,
                open,
            } => {
                self.layer
                    .entity(network)
                    .and_then(|e| {
                        self.world
                            .get_mut::<crate::navigation::traversal::TraversalMap>(e)
                    })
                    .ok_or_else(|| invalid("Unknown traversal network"))?
                    .set_open(link, open)?;
            }
            GameplayCommand::Destination3D { actor, landing } => {
                use crate::navigation::traversal::{TraversalAgent, TraversalMap};
                let e = self
                    .layer
                    .entity(actor)
                    .ok_or_else(|| invalid("Unknown traversal actor"))?;
                let mut a = self
                    .world
                    .get::<TraversalAgent>(e)
                    .cloned()
                    .ok_or_else(|| invalid("Missing TraversalAgent"))?;
                let map = a
                    .network
                    .id()
                    .and_then(|id| self.layer.entity(id))
                    .and_then(|id| self.world.get::<TraversalMap>(id))
                    .ok_or_else(|| invalid("Unknown traversal network"))?;
                a.goal = landing;
                a.follow = EntityRef::default();
                a.validate(map)?;
                self.world
                    .insert(e, a)
                    .map_err(|_| invalid("Missing agent"))?;
            }
            GameplayCommand::Notify {
                sender,
                ref group,
                value,
                delivery,
            } => self.apply_group(sender, group, value, delivery)?,
            GameplayCommand::Motion {
                actor,
                state,
                direct,
                reset,
            } => self.apply_motion(actor, state, direct, reset)?,
            GameplayCommand::Move { actor, point } => {
                let target = point;
                let entity = ground_actor(self.world, self.layer, self.scene, target, Some(actor))?;
                self.systems
                    .apply_ground(self.scene, self.world, entity, target)?;
            }
            GameplayCommand::SpawnTree { .. } | GameplayCommand::RecycleTree { .. } => {
                roster::queue_order(self.world, self.scene, self.layer, event)?;
            }
            GameplayCommand::Slot {
                actor,
                slot,
                target,
            } => self.apply_slot(actor, slot, target)?,
            GameplayCommand::Buy { actor, item } => self.apply_item(actor, item, None)?,
            GameplayCommand::Equip {
                actor,
                item,
                enabled,
            } => self.apply_item(actor, item, Some(enabled))?,
            GameplayCommand::Choice {
                actor,
                beat,
                accept,
            } => self.apply_choice(actor, beat, accept)?,
        }
        Ok(())
    }
    fn apply_slot(&mut self, actor: u32, slot: u32, target: u32) -> io::Result<()> {
        let source = self
            .layer
            .entity(actor)
            .ok_or_else(|| invalid("Missing caster"))?;
        let to = self
            .layer
            .entity(target)
            .ok_or_else(|| invalid("Missing cast target"))?;
        let world = &mut *self.world;
        if !crate::melee::combo_open(world, source, slot, target) {
            combat::check_slot(world, source, to, slot).map_err(|reason| match reason {
                Rejected::Busy => invalid("Cast already in progress"),
                Rejected::Defeated => invalid("Caster or target is down"),
                Rejected::OutOfRange => invalid("Target outside cast range. Move closer"),
                Rejected::Gate(CastError::CoolingDown) => invalid("Skill on cooldown"),
                Rejected::Gate(CastError::InsufficientMana) => invalid("Low mana"),
                _ => io::Error::other(format!("Cannot cast slot {slot}: {reason:?}")),
            })?;
        }
        if world.has::<CastOrder>(source) {
            return Err(invalid("Commands pending"));
        }
        let aim = EntityRef::new(target);
        if let Some(control) = world.get_mut::<AbilityControl>(source) {
            control
                .request(slot, aim)
                .map_err(|_| invalid("Commands pending"))?;
        } else if slot == 0 {
            world
                .insert(source, CastOrder { target: aim })
                .map_err(|_| invalid("Invalid actor"))?;
        } else {
            return Err(invalid("Missing AbilityControl"));
        }
        Ok(())
    }
    fn apply_group(
        &mut self,
        sender: u32,
        group: &str,
        value: i64,
        delivery: Delivery,
    ) -> io::Result<()> {
        let e = self
            .layer
            .entity(sender)
            .ok_or_else(|| invalid("Missing group sender"))?;
        self.world
            .get_mut::<Groups>(e)
            .ok_or_else(|| invalid("Attach Groups to the sender"))?
            .notify(group, value, delivery)
            .map_err(io::Error::other)
    }
    fn apply_motion(
        &mut self,
        actor: u32,
        state: Option<u32>,
        direct: bool,
        reset: bool,
    ) -> io::Result<()> {
        let e = self
            .layer
            .entity(actor)
            .ok_or_else(|| invalid("Missing animated actor"))?;
        let world = &mut *self.world;
        let graph = world
            .get::<MotionGraph>(e)
            .ok_or_else(|| invalid("Attach a motion graph first"))?;
        let mut control = MotionPlayback::default();
        if let Some(state) = state {
            if graph.graph.node(state).is_none() {
                return Err(invalid("Unknown motion state"));
            }
            if direct {
                control.start(state, reset);
            } else {
                control.travel(state, reset);
            }
        }
        world
            .insert(e, control)
            .map_err(|_| invalid("Missing animated actor"))?;
        Ok(())
    }
    fn apply_item(&mut self, actor: u32, item: u32, equip: Option<bool>) -> io::Result<()> {
        let w = &mut *self.world;
        let id = self
            .layer
            .entity(actor)
            .ok_or_else(|| invalid("Missing inventory owner"))?;
        let mut bag = w
            .get::<Inventory>(id)
            .cloned()
            .ok_or_else(|| invalid("A player inventory is required"))?;
        if let Some(enabled) = equip {
            bag.equip(item, enabled)
                .map_err(|_| invalid("Cannot equip this item"))?;
        } else {
            let offer = self
                .campaign
                .as_ref()
                .and_then(|c| c.config.shop.iter().find(|p| p.item == item))
                .ok_or_else(|| invalid("Unknown shop item"))?;
            let purse = w
                .resource_mut::<Facts>()
                .ok_or_else(|| invalid("Missing wallet"))?;
            offer.purchase(purse, &mut bag)?;
        };
        *w.get_mut::<Inventory>(id)
            .ok_or_else(|| invalid("Missing bag"))? = bag;
        Ok(())
    }
    fn apply_choice(&mut self, id: u32, beat: u32, accept: bool) -> io::Result<()> {
        if pending_choice(self.world).map(|c| (c.0, c.1)) != Some((id, beat)) {
            return Err(invalid("Dialogue changed"));
        }
        let entity = self
            .layer
            .entity(id)
            .ok_or_else(|| invalid("Missing dialogue actor"))?;
        self.world
            .get_mut::<Sequence>(entity)
            .ok_or_else(|| invalid("Dialogue actor removed"))?
            .choose(beat, accept)
            .map_err(invalid)?;
        Ok(())
    }
}
