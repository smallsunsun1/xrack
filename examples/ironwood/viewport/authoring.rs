//! Translate editor gestures into validated, undoable project edits.
use super::{Mode, PALETTE, Workspace, invalid};
use crate::{balance, battle::Pos, heroes, maps, realm};
use std::io;
use studio::{Studio, ViewportEdit};
use xrack_game::map::{History, WorldMap};
use xrack_game_editor as studio;

use crate::BRUSHES;

pub(super) fn replace(
    map: WorldMap,
    selected: Option<u32>,
    label: &'static str,
) -> io::Result<ViewportEdit> {
    balance::validate(&map)?;
    Ok(ViewportEdit::Commit {
        map: Box::new(map),
        select: selected,
        label,
    })
}
pub(super) fn shift(
    map: &WorldMap,
    id: u32,
    position: Pos,
    label: &'static str,
) -> io::Result<ViewportEdit> {
    let point = map
        .objects
        .iter()
        .find(|p| p.id == id)
        .ok_or_else(|| invalid("Source object was removed"))?;
    if point.kind == "keep" {
        return Err(invalid("Keep anchor is fixed"));
    }
    let mut next = History::new(map.clone(), 1);
    let at = maps::pixel(maps::west(position));
    next.translate(
        &[id],
        std::array::from_fn(|axis| i64::from(at[axis]) - i64::from(point.at[axis])),
    )?;
    replace(next.current().clone(), Some(id), label)
}
fn place(map: &WorldMap, index: usize, position: Pos) -> io::Result<ViewportEdit> {
    let kind = PALETTE
        .get(index)
        .ok_or_else(|| invalid("Unknown palette item"))?;
    if maps::unit(kind).is_some_and(|k| k.hero_index().is_some())
        && let Some(hero) = map.objects.iter().find(|p| p.kind == *kind)
    {
        return shift(map, hero.id, position, "Move starting hero");
    }
    if let Some(single) = maps::ARMY.iter().find(|&&(k, _, n)| k == *kind && n == 1) {
        let object = map
            .objects
            .iter()
            .find(|p| p.kind == single.0)
            .ok_or_else(|| invalid("Missing unit"))?;
        return shift(map, object.id, position, "Move game asset");
    }
    let mut next = map.clone();
    let id = next.place(kind, maps::pixel(maps::west(position)))?;
    replace(next, Some(id), "Place game asset")
}

impl Workspace {
    pub(super) fn controls(&mut self, ui: &mut Studio, map: &WorldMap) {
        ui.set_game_brush(BRUSHES[self.brush].into());
        let (id, title, role, index) = heroes::SKILLS[self.skill];
        let value = map.scene.abilities.get(id).copied().unwrap_or_else(|| {
            heroes::spell(role, index, balance::read(map).is_ok_and(|r| r.is_some()))
        });
        ui.set_game_skill(title.into());
        ui.set_game_mana(value.cost.into());
        ui.set_game_cooldown(value.cooldown.into());
        let plan = &map.scene.missions;
        self.mission = self.mission.min(plan.len().saturating_sub(1));
        let goal = plan.get(self.mission);
        ui.set_game_goals(plan.len() as i64);
        ui.set_game_goal(goal.map_or_else(
            || "—".to_string(),
            |task| {
                format!(
                    "{} / {}    {}",
                    self.mission + 1,
                    plan.len(),
                    realm::objective_name(&task.objective)
                )
            },
        ));
        ui.set_game_target(goal.map_or(0, |m| m.target.into()));
        ui.set_game_reward(goal.map_or(0, |m| m.gold.into()));
    }
    pub(super) fn edit_rules(
        &mut self,
        ui: &mut Studio,
        map: &WorldMap,
        selected: Option<u32>,
        action: &str,
        amount: f64,
    ) -> io::Result<ViewportEdit> {
        let mut draft = map.clone();
        let delta = amount.signum() as i32;
        let mut index = self.mission;
        let label = match action {
            "pie-mana" | "pie-cd" | "pie-defaults" => {
                let (name, _, hero, slot) = heroes::SKILLS[self.skill];
                let melee = balance::read(map)?.is_some();
                let defaults = heroes::spell(hero, slot, melee);
                let mut skill = draft.scene.abilities.get(name).copied().unwrap_or(defaults);
                match action {
                    "pie-mana" => {
                        skill.cost = skill.cost.saturating_add_signed(delta * 5).min(if melee {
                            heroes::MELEE_MANA
                        } else {
                            100
                        })
                    }
                    "pie-cd" => {
                        skill.cooldown = skill
                            .cooldown
                            .saturating_add_signed(delta * 20)
                            .clamp(20, 2400)
                    }
                    _ => skill = defaults,
                }
                if skill == defaults {
                    draft.scene.abilities.remove(name);
                } else {
                    draft.scene.abilities.insert(name.into(), skill);
                }
                "Edit ability"
            }
            "pie-add" => {
                let plan = &mut draft.scene.missions;
                if plan.len() >= 6 {
                    return Err(invalid("Up to six stages"));
                }
                index = plan.len();
                let (objective, _, target) = realm::OBJECTIVES[index % realm::OBJECTIVES.len()];
                plan.push(xrack_game::objectives::Mission {
                    objective: objective.into(),
                    target,
                    gold: 40,
                });
                "Edit objective"
            }
            "pie-delete" | "pie-type" | "pie-target" | "pie-pay" => {
                let plan = &mut draft.scene.missions;
                let task = plan
                    .get_mut(index)
                    .ok_or_else(|| invalid("Add a stage first"))?;
                match action {
                    "pie-delete" => {
                        plan.remove(index);
                        index = index.saturating_sub(1);
                    }
                    "pie-type" => {
                        let choices = realm::OBJECTIVES;
                        let prior = choices
                            .iter()
                            .position(|t| t.0 == task.objective)
                            .unwrap_or(0);
                        let (name, _, target) = choices[(prior + 1) % choices.len()];
                        task.objective = name.into();
                        task.target = target;
                    }
                    "pie-target" => {
                        task.target = task.target.saturating_add_signed(delta).clamp(
                            if task.objective == "tier" { 2 } else { 1 },
                            realm::target_limit(&task.objective),
                        )
                    }
                    _ => task.gold = task.gold.saturating_add_signed(delta * 10).min(250),
                }
                "Edit objective"
            }
            _ => return Err(invalid("Unknown game edit")),
        };
        balance::validate(&draft)?;
        self.mission = index;
        self.controls(ui, &draft);
        Ok(ViewportEdit::Commit {
            map: Box::new(draft),
            select: selected,
            label,
        })
    }
    pub(super) fn gesture(
        &mut self,
        ui: &mut Studio,
        map: &WorldMap,
        selected: Option<u32>,
        action: &str,
        args: [f64; 4],
    ) -> io::Result<ViewportEdit> {
        let [x, y, tx, ty] = args;
        let session = self
            .session
            .as_mut()
            .ok_or_else(|| invalid("Repair the map before editing the scene"))?;
        let mut state = session.state.borrow_mut();
        let end = Pos(tx, ty);
        let start = Pos(x, y);
        if !(0.0..1280.).contains(&tx) || !(0.0..720.).contains(&ty) {
            return Err(invalid("Drop inside the viewport"));
        }
        if state.mode != Mode::Edit {
            if state.mode == Mode::Simulate && action == "pie-drag" {
                let east = state.east;
                state.selected = state.with_seat(east, |game| {
                    let body = game.pick(end, &game.bodies());
                    let friendly = body.filter(|b| b.kind.friendly());
                    game.picked = friendly.map(|b| b.id).into_iter().collect();
                    game.focus = friendly.map(|b| b.kind);
                    game.inspected = body.filter(|b| !b.kind.friendly()).map(|b| b.id);
                    game.sync_hero();
                    body.map(|b| b.id)
                });
                drop(state);
                session.publish(ui)?;
            }
            return Ok(ViewportEdit::Display);
        }
        let to = state.game.ground(end);
        if action == "pie-drop" {
            self.armed = None;
            ui.set_game_armed(-1);
            if args[0] < 0. || args[0].fract() != 0. {
                return Err(invalid("Invalid asset key"));
            }
            return place(map, args[0] as usize, to);
        }
        if let Some(index) = self.armed.take() {
            ui.set_game_armed(-1);
            return place(map, index, to);
        }
        let from = state.game.ground(start);
        if ui.get_game_tool() == 1 {
            let draft = crate::paint_terrain(map, from, to, self.brush, 4)?;
            return replace(draft, selected, "Terrain stroke");
        }
        let body = state.game.pick(start, &state.game.bodies());
        let id = body
            .and_then(|b| state.origins.get(&b.id).map(|t| t.0))
            .or_else(|| {
                let p = maps::west(from);
                map.objects
                    .iter()
                    .filter(|o| maps::position(o).dist(p) <= 1.2)
                    .min_by(|a, b| {
                        maps::position(a)
                            .dist(p)
                            .total_cmp(&maps::position(b).dist(p))
                    })
                    .map(|p| p.id)
            });
        let Some(id) = id else {
            return Ok(ViewportEdit::Display);
        };
        if start.dist(end) < 5. {
            return Ok(ViewportEdit::Select(id));
        }
        let anchor = map
            .objects
            .iter()
            .find(|p| p.id == id)
            .map(maps::position)
            .ok_or_else(|| invalid("Missing source"))?;
        let sign = if from.0 > 0. { -1. } else { 1. };
        shift(
            map,
            id,
            Pos(
                anchor.0 + sign * (to.0 - from.0),
                anchor.1 + sign * (to.1 - from.1),
            ),
            "Move game object",
        )
    }
}
