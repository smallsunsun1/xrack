//! The AOT and interpreter HUD adapters receive the same projection of the simulation.
use super::{HudAction, Session};
use std::io;
use xrack_game::{
    activity::Facts,
    campaign::Destination,
    combat::{Attributes, Vitals},
    inventory::Inventory,
};
use xrack_runtime::{Length, Value};

impl HudAction {
    pub fn parse(name: &str, args: &[Value]) -> Option<Self> {
        use Value::{Bool as B, Int as I, String as S};
        Some(match (name, args) {
            ("navigate", [S(level), B(push)]) => Self::Navigate(if *push {
                Destination::Push(level.clone())
            } else {
                Destination::Replace(level.clone())
            }),
            ("back", []) => Self::Navigate(Destination::Back),
            ("pause", [B(on)]) => Self::Pause(*on),
            ("save", []) => Self::Save,
            ("load", []) => Self::Load,
            ("cast", []) => Self::Cast,
            ("pace", [I(rate), I(hold), B(film), B(dialogue)]) => Self::Pace(
                xrack_game::play::Pacing::new(
                    (*rate).try_into().ok()?,
                    (*hold).try_into().ok()?,
                    *film,
                    *dialogue,
                )
                .ok()?,
            ),
            ("cast-slot", [I(slot), I(target)])
                if (0..xrack_game::abilities::MAX_SLOTS as i64).contains(slot) =>
            {
                let target = u32::try_from(*target).ok()?;
                Self::CastSlot(*slot as u32, (target != 0).then_some(target))
            }
            ("buy", [I(id)]) => Self::Buy(*id),
            ("equip", [I(id), B(on)]) => Self::Equip(*id, *on),
            ("choose", [B(yes)]) => Self::Choose(*yes),
            ("input", [S(name), B(down)]) => Self::Input(name.clone(), *down),
            ("setting", [S(name), I(value)]) => Self::Setting(name.clone(), *value),
            ("bind-key", [S(player), S(name), S(key)]) => {
                Self::Bind(player.clone(), name.clone(), key.clone())
            }
            _ => return None,
        })
    }
}
pub struct HudFrame<'a> {
    pub level: &'a str,
    pub size: [f64; 2],
    pub paused: bool,
    pub loading: bool,
    pub notice: &'a str,
}

impl HudFrame<'_> {
    pub fn visit<'a>(
        &self,
        s: &Session,
        fields: impl IntoIterator<Item = &'a str>,
        mut set: impl FnMut(&str, Value) -> io::Result<()>,
    ) -> io::Result<()> {
        let frame = self;
        let world = &s.runtime.app.world;
        let hero = s.local_actor().or_else(|| s.hero());
        let skills = std::cell::LazyCell::new(|| s.player_skills());
        let motion = hero.and_then(|id| xrack_game::locomotion::Motion::sample(world, id));
        let stats = hero.and_then(|id| world.get::<Vitals>(id));
        let bag = hero.and_then(|id| world.get::<Inventory>(id));
        let quest = hero.and_then(|id| world.get::<xrack_game::objectives::QuestLog>(id));
        let offers = s.campaign().map_or(&[][..], |c| c.config.shop.as_slice());
        let facts = world.resource::<Facts>();
        let progress = s.campaign().map(|c| &c.progress);
        let choice = s.current_dialogue().unwrap_or_default();
        for key in fields {
            let v = match key {
                "view-width" => Value::Length(Length(frame.size[0])),
                "view-height" => Value::Length(Length(frame.size[1])),
                "level" => Value::String(frame.level.into()),
                "paused" => Value::Bool(frame.paused),
                "loading" => Value::Bool(frame.loading),
                "notice" => Value::String(frame.notice.into()),
                "tick" => Value::Int(s.runtime.app.time().tick as i64),
                "can-back" => Value::Bool(progress.is_some_and(|v| v.route.previous().is_some())),
                "players" => Value::Int(s.control_actors().len() as i64),
                "quest-count" => Value::Int(quest.map_or(0, |q| q.stages.len() as i64)),
                "quest-stage" => Value::Int(quest.map_or(0, |q| q.stage.into())),
                "quest-progress" => Value::Int(quest.map_or(0, |q| q.progress.into())),
                "quest-target" => Value::Int(
                    quest
                        .and_then(|q| q.stages.get(q.stage as usize))
                        .map_or(0, |stage| stage.target.into()),
                ),
                "quest-complete" => {
                    Value::Bool(quest.is_some_and(|q| {
                        !q.stages.is_empty() && q.stage as usize == q.stages.len()
                    }))
                }
                "offer-keys" => Value::StringList(
                    offers
                        .iter()
                        .map(|p| p.key.clone().unwrap_or_default())
                        .collect(),
                ),
                "offer-ids" => Value::IntList(offers.iter().map(|p| p.item.into()).collect()),
                "offer-prices" => Value::IntList(offers.iter().map(|p| p.price).collect()),
                "offer-currencies" => {
                    Value::StringList(offers.iter().map(|p| p.currency.clone()).collect())
                }
                "locomotion" => Value::String(motion.map_or("none", |m| m.phase().name()).into()),
                "grounded" => Value::Bool(motion.is_some_and(|m| m.grounded)),
                "move-speed" => Value::Float(motion.map_or(0., |m| m.speed)),
                "vertical-speed" => Value::Float(motion.map_or(0., |m| m.vertical)),
                "health" => Value::Int(stats.map_or(0, |v| v.health.into())),
                "mana" => Value::Int(stats.map_or(0, |v| v.mana.into())),
                "max-health" => Value::Int(
                    hero.and_then(|e| world.get::<Attributes>(e))
                        .map_or(0, |a| a.health.into()),
                ),
                "skill-keys" => Value::StringList(skills.iter().map(|s| s.key.clone()).collect()),
                "skill-cooldowns" => {
                    Value::IntList(skills.iter().map(|s| s.cooldown.into()).collect())
                }
                "skill-targets" => Value::IntList(
                    (0..skills.len())
                        .map(|slot| s.player_target(slot as u32).unwrap_or_default().into())
                        .collect(),
                ),
                "has-skill" => {
                    Value::Bool(hero.is_some_and(|e| world.has::<xrack_game::combat::Skill>(e)))
                }
                "dialogue" => Value::String(choice.2.into()),
                "accept-text" => Value::String(choice.3.into()),
                "decline-text" => Value::String(choice.4.into()),
                "gold" => Value::Int(facts.map_or(0, |f| f.value("gold"))),
                "item-ids" | "item-counts" | "equipped" => Value::IntList(
                    bag.into_iter()
                        .flat_map(|b| &b.stacks)
                        .map(|t| match key {
                            "item-ids" => i64::from(t.item.id),
                            "item-counts" => i64::from(t.count),
                            _ => i64::from(t.equipped),
                        })
                        .collect(),
                ),
                "fact-keys" => Value::StringList(
                    facts
                        .into_iter()
                        .flat_map(|f| &f.entries)
                        .map(|f| f.key.clone())
                        .collect(),
                ),
                "fact-values" => Value::IntList(
                    facts
                        .into_iter()
                        .flat_map(|f| &f.entries)
                        .map(|f| f.value)
                        .collect(),
                ),
                "setting-keys" => Value::StringList(
                    progress
                        .into_iter()
                        .flat_map(|p| p.settings().keys().cloned())
                        .collect(),
                ),
                "setting-values" => Value::IntList(
                    progress
                        .into_iter()
                        .flat_map(|p| p.settings().values().copied())
                        .collect(),
                ),
                _ => continue,
            };
            set(key, v)?;
        }
        Ok(())
    }
}
