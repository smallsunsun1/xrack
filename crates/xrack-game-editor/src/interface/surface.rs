use super::{ProjectInterface, invalid};
use crate::play::Session;
use std::{collections::BTreeSet, io, rc::Rc};
use xrack_game::{
    activity::Facts,
    campaign::Destination,
    combat::{Attributes, Vitals},
    inventory::Inventory,
};
use xrack_interpreter::{Instance, ValueType};
use xrack_runtime::{Component, DynamicChildren, Length, LocaleContext, SceneScope, Value};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HudAction {
    Navigate(Destination),
    Pause(bool),
    Save,
    Load,
    Buy(i64),
    Equip(i64, bool),
    Choose(bool),
    Cast,
    Input(String, bool),
    Setting(String, i64),
    Bind(String, String, String),
}
impl HudAction {
    fn parse(name: &str, args: &[Value]) -> Option<Self> {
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
fn signature(name: &str) -> Option<&'static [ValueType]> {
    use ValueType::{Bool as B, Int as I, String as S};
    Some(match name {
        "navigate" | "input" => &[S, B],
        "pause" | "choose" => &[B],
        "cast" | "save" | "load" | "back" => &[],
        "buy" => &[I],
        "equip" => &[I, B],
        "setting" => &[S, I],
        "bind-key" => &[S, S, S],
        _ => return None,
    })
}
fn field(name: &str) -> Option<ValueType> {
    use ValueType::*;
    Some(match name {
        "view-width" | "view-height" => Length,
        "level" | "notice" | "dialogue" | "accept-text" | "decline-text" => String,
        "paused" | "loading" | "can-back" | "has-skill" | "quest-complete" => Bool,
        "quest-stage" | "quest-progress" | "quest-target" | "quest-count" => Int,
        "offer-ids" | "offer-prices" => IntList,
        "offer-currencies" => StringList,
        "tick" | "health" | "max-health" | "mana" | "gold" | "players" => Int,
        "item-ids" | "item-counts" | "equipped" | "fact-values" | "setting-values" => IntList,
        "fact-keys" | "setting-keys" => StringList,
        _ => return None,
    })
}
pub(super) fn validate(ui: &Instance) -> io::Result<()> {
    for (name, ty, write) in ui.properties() {
        if let Some(expected) = field(name)
            && (ty != expected || !write)
        {
            return Err(io::Error::other(format!(
                "GameHud requires a writable {name} of type {expected:?}"
            )));
        }
    }
    for (name, params) in ui.signals() {
        if let Some(expected) = signature(name)
            && params != expected
        {
            return Err(io::Error::other(format!(
                "GameHud signal {name} expects {expected:?}"
            )));
        }
    }
    Ok(())
}

pub struct HudFrame<'a> {
    pub level: &'a str,
    pub size: [f64; 2],
    pub paused: bool,
    pub loading: bool,
    pub notice: &'a str,
}

/// A mount holds its own user state across scene changes, including a
/// suspended loading screen. Dropping the mount disconnects every signal.
pub struct Hud {
    slot: Rc<DynamicChildren>,
    id: i64,
    ui: Instance,
    fields: BTreeSet<String>,
    locale: LocaleContext,
    _scope: SceneScope,
}
impl Drop for Hud {
    fn drop(&mut self) {
        self.slot.remove(self.id);
    }
}
impl ProjectInterface {
    pub fn mount(
        &self,
        slot: Rc<DynamicChildren>,
        dispatch: impl Fn(HudAction) + 'static,
    ) -> io::Result<Hud> {
        let program = self
            .program
            .as_ref()
            .ok_or_else(|| invalid("No project HUD is configured"))?;
        let ui = program.create("GameHud").map_err(io::Error::other)?;
        let locale = LocaleContext::default();
        ui.set_locale_context(locale.clone());
        let mut scope = SceneScope::new();
        let dispatch = Rc::new(dispatch);
        for (name, _) in ui.signals() {
            if signature(name).is_none() {
                continue;
            }
            let event = name.to_owned();
            let sink = dispatch.clone();
            scope.keep(
                ui.connect(name, move |args| {
                    if let Some(action) = HudAction::parse(&event, args) {
                        sink(action)
                    }
                })
                .map_err(io::Error::other)?,
            );
        }
        let fields = ui
            .properties()
            .filter(|(k, _, _)| field(k).is_some())
            .map(|(k, _, _)| k.to_owned())
            .collect();
        let handle = ui.as_weak();
        let child = handle
            .upgrade()
            .ok_or_else(|| invalid("HUD released while mounting"))?;
        let id = slot.mount(child, handle);
        Ok(Hud {
            slot,
            id,
            ui,
            fields,
            locale,
            _scope: scope,
        })
    }
}
impl Hud {
    pub fn mounted_at(&self, slot: &Rc<DynamicChildren>) -> bool {
        Rc::ptr_eq(&self.slot, slot) && slot.contains(self.id)
    }
    pub fn set_language(&self, tag: &str) -> io::Result<()> {
        if !tag.is_empty() {
            self.locale.set_locale(tag).map_err(io::Error::other)?;
        }
        Ok(())
    }
    pub fn publish(&self, s: &Session, frame: HudFrame<'_>) -> io::Result<()> {
        let world = &s.runtime.app.world;
        let hero = s.local_actor().or_else(|| s.hero());
        let stats = hero.and_then(|id| world.get::<Vitals>(id));
        let bag = hero.and_then(|id| world.get::<Inventory>(id));
        let quest = hero.and_then(|id| world.get::<xrack_game::objectives::QuestLog>(id));
        let offers = s.campaign().map_or(&[][..], |c| c.config.shop.as_slice());
        let facts = world.resource::<Facts>();
        let progress = s.campaign().map(|c| &c.progress);
        let choice = s.current_dialogue().unwrap_or_default();
        for key in &self.fields {
            let v = match key.as_str() {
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
                "offer-ids" => Value::IntList(offers.iter().map(|p| p.item.into()).collect()),
                "offer-prices" => Value::IntList(offers.iter().map(|p| p.price).collect()),
                "offer-currencies" => {
                    Value::StringList(offers.iter().map(|p| p.currency.clone()).collect())
                }
                "health" => Value::Int(stats.map_or(0, |v| v.health.into())),
                "mana" => Value::Int(stats.map_or(0, |v| v.mana.into())),
                "max-health" => Value::Int(
                    hero.and_then(|e| world.get::<Attributes>(e))
                        .map_or(0, |a| a.health.into()),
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
                        .map(|t| match key.as_str() {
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
            if self.ui.get(key).map_err(io::Error::other)? != v {
                self.ui.set(key, v).map_err(io::Error::other)?;
            }
        }
        Ok(())
    }
}

/// Shared presentation lifetime for Studio, the standalone window and touch
/// hosts. The callback owns only weak handles to the host and the window.
#[derive(Default)]
pub struct GameSurface {
    stepped: bool,
    hud: Option<Hud>,
    dispatch: Option<Rc<dyn Fn(HudAction)>>,
    pub transition: xrack_game::campaign::Transition,
    pub notice: String,
}
impl GameSurface {
    #[cfg(feature = "desktop")]
    pub(crate) fn new_mount(&self) -> Self {
        Self {
            dispatch: self.dispatch.clone(),
            ..Default::default()
        }
    }
    pub fn bind(&mut self, dispatch: impl Fn(HudAction) + 'static) {
        self.hud = None;
        self.dispatch = Some(Rc::new(dispatch));
    }
    pub fn stop(&mut self) {
        self.stepped = false;
        self.hud = None;
        self.transition.cancel();
        self.notice.clear();
    }
    pub fn transitioning(&self) -> bool {
        self.transition.phase() != xrack_game::campaign::Phase::Running
    }
    /// Fixed clocks publish the exact remainder on their last step. A faster
    /// display may receive subsequent frames without another simulation step.
    pub fn fixed(&mut self, session: &mut Session) {
        if let Some(fraction) = xrack_runtime::current_step_interpolation() {
            session.present(fraction);
            self.stepped = true;
        }
    }
    pub fn display(&mut self, session: &mut Session, seconds: f64) -> bool {
        if std::mem::take(&mut self.stepped)
            || session.runtime.app.paused()
            || session.display_alpha() >= 1.
            || !seconds.is_finite()
            || seconds <= 0.
        {
            return false;
        }
        let step = session.runtime.app.time().delta.as_secs_f64();
        session.present(session.display_alpha() + seconds / step)
    }
    pub fn navigate(
        &mut self,
        session: &mut Session,
        catalog: &xrack_game::scenes::SceneCatalog,
        current: usize,
        path: Destination,
    ) -> io::Result<usize> {
        let level = catalog
            .names()
            .get(current)
            .ok_or_else(|| invalid("Unknown source scene"))?;
        let base = xrack_game::campaign::SceneStack::new(level);
        let (route, ms) = session.campaign().map_or((&base, 0), |state| {
            (&state.progress.route, state.config.fade_ms)
        });
        let index = self.transition.request(
            route,
            catalog,
            path,
            std::time::Duration::from_millis(u64::from(ms)),
        )?;
        if index == current {
            self.transition.cancel();
            return Err(invalid("Already in that scene"));
        }
        session.release_inputs();
        self.notice.clear();
        Ok(index)
    }
    pub fn publish(
        &mut self,
        project: &ProjectInterface,
        slot: Option<Rc<DynamicChildren>>,
        session: &Session,
        level: &str,
        size: [f64; 2],
        language: &str,
    ) -> io::Result<bool> {
        let Some(sink) = &self.dispatch else {
            return Ok(false);
        };
        if !project.has_hud() {
            self.hud = None;
            return Ok(false);
        }
        let slot = slot.ok_or_else(|| invalid("Missing project HUD slot"))?;
        if !self.hud.as_ref().is_some_and(|hud| hud.mounted_at(&slot)) {
            let dispatch = sink.clone();
            self.hud = Some(project.mount(slot, move |event| dispatch(event))?);
        }
        if let Some(hud) = &self.hud {
            hud.set_language(language)?;
            hud.publish(
                session,
                HudFrame {
                    level,
                    size,
                    paused: session.runtime.app.paused(),
                    loading: self.transitioning(),
                    notice: &self.notice,
                },
            )?;
        }
        Ok(true)
    }
}
