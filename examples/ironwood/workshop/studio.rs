//! Tool state is local to the editor. A transaction publishes a complete
//! validated map, including shared definitions and all modified instances.
use super::{History, Ironwood, Pos, WorldMap, invalid, location, maps, nearest, snap};
use crate::{StudioRow, terrain};
use std::io;
use xrack_game::terrain::{Brush, Surface};

const PAGE: usize = 6;
type Draft = History<WorldMap>;
type Message = io::Result<&'static str>;

pub(super) struct Studio {
    pub tab: i64,
    page: usize,
    brush: usize,
    skill: usize,
    mission: usize,
    radius: u8,
    group: bool,
    capture: bool,
    asset: i64,
}
impl Default for Studio {
    fn default() -> Self {
        Self {
            tab: 0,
            page: 0,
            brush: 0,
            skill: 0,
            mission: 0,
            radius: 4,
            group: false,
            capture: false,
            asset: -1,
        }
    }
}

fn move_by(map: &mut WorldMap, id: u32, delta: [i64; 2], group: bool) -> io::Result<()> {
    if group {
        map.translate_group(id, delta)?;
    } else {
        let Some(point) = map.get_mut(id) else {
            return Err(invalid("Select a map object"));
        };
        if point.kind == "keep" {
            return Err(invalid("Keep position is fixed"));
        }
        for (coord, d) in point.at.iter_mut().zip(delta) {
            *coord = u32::try_from(i64::from(*coord) + d).map_err(|_| invalid("Outside map"))?;
        }
    }
    maps::validate(map)
}

fn capture(map: &mut WorldMap, a: Pos, b: Pos) -> io::Result<usize> {
    let inside = |p: Pos| {
        (a.0.min(b.0)..=a.0.max(b.0)).contains(&p.0) && (a.1.min(b.1)..=a.1.max(b.1)).contains(&p.1)
    };
    let ids = map
        .objects
        .iter()
        .filter(|point| {
            let p = maps::position(point);
            matches!(point.kind.as_str(), "wood" | "mine" | "chest")
                && (inside(p) || inside(Pos(-p.0, -p.1)))
        })
        .map(|o| o.id)
        .collect::<Vec<_>>();
    if ids.is_empty() {
        return Err(invalid("Drag to select trees, mine or chest"));
    }
    if ids.iter().any(|&id| map.scene.parent(id).is_some()) {
        return Err(invalid(
            "Selection includes linked objects, Unlink in the hierarchy first",
        ));
    }
    map.capture_prefab(
        format!("Resource group {:02}", map.scene.prefabs().len() + 1),
        &ids,
    )
}

type Stamp = (&'static str, &'static [(&'static str, i32, i32)]);
const STARTERS: [Stamp; 3] = [
    (
        "Pines",
        &[("wood", -62, -36), ("wood", 62, -36), ("wood", 0, 72)],
    ),
    (
        "Mine",
        &[("mine", 0, 0), ("wood", -160, -75), ("wood", 160, 75)],
    ),
    (
        "Supply post",
        &[("chest", 0, 0), ("wood", -110, 0), ("wood", 110, 0)],
    ),
];
fn drop_group(map: &mut WorldMap, asset: i64, p: Pos) -> io::Result<u32> {
    let origin = maps::pixel(snap(p));
    let ids = if asset < 0 {
        let &(name, items) = STARTERS
            .get((-1 - asset) as usize)
            .ok_or_else(|| invalid("Invalid resource"))?;
        if let Some(i) = map.scene.prefabs().iter().position(|v| v.name == name) {
            map.instantiate(i, origin)?
        } else {
            let mut ids = vec![];
            for &(kind, dx, dz) in items {
                let at = [
                    origin[0].saturating_add_signed(dx),
                    origin[1].saturating_add_signed(dz),
                ];
                ids.push(map.place(kind, at)?);
            }
            map.capture_prefab(name.to_owned(), &ids)?;
            ids
        }
    } else {
        map.instantiate(asset as usize, origin)?
    };
    maps::validate(map)?;
    ids.first().copied().ok_or_else(|| invalid("Empty prefab"))
}

impl Studio {
    pub fn accepts(&self, code: &str) -> bool {
        matches!(
            code,
            "atlas-tab"
                | "atlas-ability"
                | "atlas-default"
                | "task-add"
                | "task-delete"
                | "task-type"
                | "task-count"
                | "task-pay"
                | "task-up"
                | "atlas-brush"
                | "atlas-smaller"
                | "atlas-larger"
                | "atlas-row"
                | "atlas-drop"
                | "atlas-group"
                | "atlas-nudge"
                | "atlas-prev"
                | "atlas-next"
                | "atlas-capture"
                | "atlas-apply"
                | "atlas-revert"
                | "atlas-detach"
        )
    }

    fn place(&mut self, history: &mut Draft, selected: &mut Option<u32>, p: Pos) -> Message {
        let mut added = None;
        history.edit(|map| {
            added = Some(drop_group(map, self.asset, p)?);
            Ok::<_, io::Error>(())
        })?;
        *selected = added;
        if let Some(g) = added.and_then(|key| history.current().scene.parent(key)) {
            self.asset = g.prefab() as i64;
        }
        self.group = true;
        self.capture = false;
        Ok("Linked instance created. Use the hierarchy to move a group or edit a member.")
    }
    pub fn command(
        &mut self,
        history: &mut Draft,
        selected: &mut Option<u32>,
        code: &str,
        a: Pos,
        p: Pos,
        redraw: &mut bool,
    ) -> Message {
        let key = a.0 as i64;
        match code {
            "atlas-tab" => {
                self.tab = key.clamp(0, 5);
                self.page = 0;
                self.capture = false;
                if self.tab == 2 {
                    self.reveal(history.current(), *selected);
                }
                Ok(match self.tab {
                    1 => "Drag to sculpt. Adjust brush radius for banks. Play to preview in 3D.",
                    2 => "Select a point or name. Drag to move. A star marks instance overrides.",
                    5 => "Complete all goals in order to win. Clear all for a standard skirmish.",
                    4 => "Skill costs and cooldowns apply to both sides. Save to this map.",
                    3 => {
                        "Drag resources to the canvas, or select a resource then click the map. Save a selection as a new group."
                    }
                    _ => "Edit either bank, Other side updated.",
                })
            }
            "atlas-row" if self.tab == 5 => {
                self.mission = key.clamp(0, 5) as usize;
                Ok("Select target type, count and completion reward. Move up to reorder stages.")
            }
            "task-add" | "task-delete" | "task-type" | "task-count" | "task-pay" | "task-up"
                if self.tab == 5 =>
            {
                let mut index = self.mission;
                history.edit(|map| {
                    use crate::realm::{OBJECTIVES, target_limit};
                    let plan = &mut map.scene.missions;
                    if code == "task-add" {
                        if plan.len() >= 6 {
                            return Err(invalid("Up to six stages"));
                        }
                        index = plan.len();
                        let (objective, _, target) = OBJECTIVES[index % OBJECTIVES.len()];
                        plan.push(xrack_game::objectives::Mission {
                            objective: objective.into(),
                            target,
                            gold: 40,
                        });
                    } else {
                        let Some(task) = plan.get_mut(index) else {
                            return Err(invalid("Add a stage first"));
                        };
                        match code {
                            "task-delete" => {
                                plan.remove(index);
                                index = index.saturating_sub(1);
                            }
                            "task-type" => {
                                let i = OBJECTIVES
                                    .iter()
                                    .position(|t| t.0 == task.objective)
                                    .unwrap_or(0);
                                let (name, _, goal) = OBJECTIVES[(i + 1) % OBJECTIVES.len()];
                                task.objective = name.into();
                                task.target = goal;
                            }
                            "task-up" if index > 0 => {
                                plan.swap(index, index - 1);
                                index -= 1;
                            }
                            "task-count" => {
                                task.target = task
                                    .target
                                    .saturating_add_signed((key as i32).clamp(-1, 1))
                                    .clamp(
                                        if task.objective == "tier" { 2 } else { 1 },
                                        target_limit(&task.objective),
                                    )
                            }
                            "task-pay" => {
                                task.gold = task
                                    .gold
                                    .saturating_add_signed((key as i32).clamp(-1, 1) * 10)
                                    .min(250)
                            }
                            _ => {}
                        }
                    }
                    maps::validate(map)
                })?;
                self.mission = index;
                Ok("Mission order and rewards updated. Progress resets per stage for both sides.")
            }
            "atlas-row" if self.tab == 4 => {
                self.skill = key.clamp(0, 8) as usize;
                Ok("Skill changes apply to this map only.")
            }
            "atlas-ability" | "atlas-default" if self.tab == 4 => {
                let (name, _, hero, slot) = crate::heroes::SKILLS[self.skill];
                let default = crate::heroes::spell(hero, slot);
                history.edit(|map| {
                    let mut skill = map.scene.abilities.get(name).copied().unwrap_or(default);
                    if code == "atlas-default" {
                        skill = default
                    } else {
                        skill.cost = skill
                            .cost
                            .saturating_add_signed((a.0 as i32).clamp(-1, 1) * 5)
                            .min(100);
                        skill.cooldown = skill
                            .cooldown
                            .saturating_add_signed((a.1 as i32).clamp(-1, 1) * 20)
                            .clamp(20, 2400);
                    }
                    if skill == default {
                        map.scene.abilities.remove(name);
                    } else {
                        map.scene.abilities.insert(name.into(), skill);
                    }
                    maps::validate(map)
                })?;
                Ok("Ability rules updated. Both sides and AI use the same settings.")
            }
            "atlas-brush" => {
                self.brush = key.clamp(0, 9) as usize;
                Ok([
                    "Raise terrain, Slopes affect movement and sight.",
                    "Lower terrain, Minimum −1 cells.",
                    "Smooth using nearby samples.",
                    "Flatten to the initial elevation.",
                    "River blocks movement. Keep one route between banks.",
                    "Paint a walkable bridge. Cannot build on bridges.",
                    "Roads boost movement speed 18%.",
                    "Restore walkable grass.",
                    "Paint red soil.",
                    "Rock slows movement 22%.",
                ][self.brush])
            }
            "atlas-smaller" | "atlas-larger" => {
                self.radius = self
                    .radius
                    .saturating_add_signed(if code == "atlas-larger" { 1 } else { -1 })
                    .clamp(2, 10);
                Ok("Radius adjusted. Rings show the mirrored brush areas.")
            }
            "atlas-prev" | "atlas-next" => {
                self.page =
                    self.page
                        .saturating_add_signed(if code == "atlas-prev" { -1 } else { 1 });
                Ok("Page changed")
            }
            "atlas-row" if self.tab == 3 => {
                self.asset = key;
                self.capture = false;
                Ok("Resource selected. Click map to place instance.")
            }
            "atlas-row" => {
                *selected = Some(key as u32);
                self.group = a.1 == 1.;
                Ok("use X / Z Adjust position, or drag on the map.")
            }
            "atlas-drop" => {
                if !(0.0..900.).contains(&p.0) || !(0.0..540.).contains(&p.1) {
                    return Err(invalid("Drop resources inside the map"));
                }
                self.asset = key;
                *redraw = true;
                self.place(history, selected, location(p))
            }
            "atlas-capture" => {
                self.capture = true;
                Ok("Drag on the map, Trees, mines or chests as a reusable prefab.")
            }
            "atlas-group" => {
                if selected
                    .and_then(|id| history.current().scene.parent(id))
                    .is_none()
                {
                    return Err(invalid("No linked prefab"));
                }
                self.group = !self.group;
                Ok(if self.group {
                    "Move group, Local member offsets kept"
                } else {
                    "Edit one member, Instance override"
                })
            }
            _ => {
                let id = selected
                    .ok_or_else(|| invalid("Select an instance or member in the hierarchy"))?;
                history.edit(|map| {
                    match code {
                        "atlas-nudge" => {
                            move_by(map, id, [key * 10, (a.1 as i64) * 10], self.group)?
                        }
                        "atlas-apply" => map.apply_prefab(id)?,
                        "atlas-revert" => map.reset_instance(id)?,
                        "atlas-detach" if map.scene.detach(id) => {}
                        _ => return Err(invalid("Object has no prefab")),
                    }
                    maps::validate(map)
                })?;
                if code == "atlas-detach" {
                    self.group = false;
                }
                self.reveal(history.current(), Some(id));
                Ok(match code {
                    "atlas-apply" => {
                        "Shared definition updated, Overrides on other instances kept."
                    }
                    "atlas-revert" => "Shared defaults restored.",
                    "atlas-detach" => "Group unlinked, Map objects kept.",
                    _ => "Adjusted 0.1 cells.",
                })
            }
        }
    }
    pub fn paint(
        &mut self,
        history: &mut Draft,
        selected: &mut Option<u32>,
        from: Pos,
        to: Pos,
        erase: bool,
    ) -> Message {
        match self.tab {
            1 => {
                let radius = f64::from(self.radius) * 0.5;
                history.edit(|map| {
                    let base = terrain::initial()?;
                    let t = map.scene.terrain.get_or_insert_with(|| base.clone());
                    let a = [from.0, from.1];
                    let brush = if erase {
                        Brush::Restore(&base)
                    } else {
                        match self.brush {
                            0 => Brush::Raise(30),
                            1 => Brush::Raise(-30),
                            2 => Brush::Smooth,
                            3 => Brush::Flatten((t.elevation(a) * 100.).round() as i16),
                            i => Brush::Paint(
                                [
                                    Surface::Water,
                                    Surface::Bridge,
                                    Surface::Road,
                                    Surface::Grass,
                                    Surface::Earth,
                                    Surface::Rock,
                                ][i - 4],
                            ),
                        }
                    };
                    t.stroke(a, [to.0, to.1], radius, brush, true)?;
                    if *t == base {
                        map.scene.terrain = None;
                    }
                    maps::validate(map)
                })?;
                Ok("Terrain updated, Both banks reachable.")
            }
            2 => {
                let Some(item) = nearest(history.current(), from) else {
                    *selected = None;
                    return Ok("Selection cleared");
                };
                let id = item.id;
                *selected = Some(id);
                if history.current().scene.parent(id).is_none() {
                    self.group = false;
                }
                if from.dist(to) > 0.2 {
                    let dest = maps::pixel(snap(to));
                    let delta = std::array::from_fn(|i| i64::from(dest[i]) - i64::from(item.at[i]));
                    history.edit(|map| move_by(map, id, delta, self.group))?;
                }
                self.reveal(history.current(), Some(id));
                Ok("Object located. Coordinates use the west bank, Opposite bank mirrored.")
            }
            3 if self.capture => {
                let mut index = 0;
                history.edit(|map| {
                    index = capture(map, from, to)?;
                    maps::validate(map)
                })?;
                self.asset = index as i64;
                self.capture = false;
                self.group = true;
                let scene = &history.current().scene;
                *selected = scene
                    .instances()
                    .last()
                    .and_then(|g| g.members().first().copied());
                self.page = self
                    .rows(history.current(), *selected)
                    .len()
                    .saturating_sub(1)
                    / PAGE;
                Ok("Prefab added to library. Source also linked. Click map to place a copy.")
            }
            3 if !erase => self.place(history, selected, to),
            _ => Ok("Right-click works in layout and terrain tools only."),
        }
    }

    fn reveal(&mut self, map: &WorldMap, selected: Option<u32>) {
        if self.tab == 2
            && let Some(index) = self.rows(map, selected).iter().position(|r| r.chosen)
        {
            self.page = index / PAGE;
        }
    }
    fn rows(&self, map: &WorldMap, selected: Option<u32>) -> Vec<StudioRow> {
        let mut rows = vec![];
        let mut add = |key: i64, caption: String, chosen: bool, group: bool| {
            rows.push(StudioRow {
                slot: 0,
                key,
                caption,
                chosen,
                group,
            });
        };
        if self.tab == 5 {
            for (i, m) in map.scene.missions.iter().enumerate() {
                add(
                    i as i64,
                    format!(
                        "{}    {}   × {}    +{} Gold",
                        i + 1,
                        crate::realm::objective_name(&m.objective),
                        m.target,
                        m.gold
                    ),
                    self.mission == i,
                    false,
                );
            }
        } else if self.tab == 4 {
            for (i, &(name, title, _, _)) in crate::heroes::SKILLS.iter().enumerate() {
                let mark = if map.scene.abilities.contains_key(name) {
                    "  *"
                } else {
                    ""
                };
                add(i as i64, format!("{title}{mark}"), self.skill == i, false);
            }
        } else if self.tab == 3 {
            for (i, (name, parts)) in STARTERS.iter().enumerate() {
                if !map.scene.prefabs().iter().any(|p| p.name == *name) {
                    let key = -(i as i64) - 1;
                    add(
                        key,
                        format!("◆   {name}     ·    {} items", parts.len()),
                        key == self.asset,
                        true,
                    );
                }
            }
            for (i, prefab) in map.scene.prefabs().iter().enumerate() {
                let uses = map
                    .scene
                    .instances()
                    .iter()
                    .filter(|inst| inst.prefab() == i)
                    .count();
                add(
                    i as i64,
                    format!("◆   {}     ·    {uses} group", prefab.name),
                    self.asset == i as i64,
                    true,
                );
            }
        } else if self.tab == 2 {
            for (i, g) in map.scene.instances().iter().enumerate() {
                add(
                    g.members()[0] as i64,
                    format!(
                        "▾   {}    /   {}",
                        map.scene.prefabs()[g.prefab()].name,
                        i + 1
                    ),
                    self.group && selected.is_some_and(|id| g.members().contains(&id)),
                    true,
                );
                for &id in g.members() {
                    if let Some(p) = map.objects.iter().find(|p| p.id == id) {
                        let mark = if map.scene.overridden(p) { " *" } else { "" };
                        add(
                            id as i64,
                            format!("      └   #{}    {}{}", id, maps::label(&p.kind), mark),
                            !self.group && selected == Some(id),
                            false,
                        );
                    }
                }
            }
            for point in map
                .objects
                .iter()
                .filter(|p| map.scene.parent(p.id).is_none())
            {
                add(
                    point.id as i64,
                    format!("#{}     {}", point.id, maps::label(&point.kind)),
                    selected == Some(point.id),
                    false,
                );
            }
        }
        rows
    }

    pub fn publish(
        &mut self,
        map: &WorldMap,
        selected: Option<u32>,
        ui: &mut Ironwood,
    ) -> Vec<u32> {
        let parent = selected.and_then(|id| map.scene.parent(id));
        if parent.is_none() {
            self.group = false;
        }
        if self.asset >= map.scene.prefabs().len() as i64 {
            self.asset = -1;
        }
        if self.asset < 0
            && let Some((label, _)) = STARTERS.get((-1 - self.asset) as usize)
            && let Some(index) = map.scene.prefabs().iter().position(|p| p.name == *label)
        {
            self.asset = index as i64;
        }
        self.mission = self.mission.min(map.scene.missions.len().saturating_sub(1));
        let rows = self.rows(map, selected);
        let pages = rows.len().div_ceil(PAGE).max(1);
        self.page = self.page.min(pages - 1);
        ui.set_studio_list(
            rows.into_iter()
                .skip(self.page * PAGE)
                .take(PAGE)
                .enumerate()
                .map(|(slot, mut r)| {
                    r.slot = slot as i64;
                    r
                })
                .collect(),
        );
        ui.set_studio_page(format!("{} / {}", self.page + 1, pages));
        ui.set_draft_tab(self.tab);
        ui.set_draft_brush(self.brush as i64);
        ui.set_brush_radius(f64::from(self.radius) * 0.5);
        ui.set_capture_prefab(self.capture);
        ui.set_group_move(self.group);
        let point = selected.and_then(|id| map.objects.iter().find(|p| p.id == id));
        ui.set_studio_info(match self.tab {
            5 => {
                if map.scene.missions.is_empty() {
                    "Skirmish · Add a stage to play a campaign".into()
                } else {
                    format!(
                        "No. {} Stage    /    total {} Stage",
                        self.mission + 1,
                        map.scene.missions.len()
                    )
                }
            }
            4 => {
                let (name, _, hero, slot) = crate::heroes::SKILLS[self.skill];
                let ability = map
                    .scene
                    .abilities
                    .get(name)
                    .copied()
                    .unwrap_or_else(|| crate::heroes::spell(hero, slot));
                format!(
                    "Mana  {}      Cooldown  {:.1} s",
                    ability.cost,
                    ability.cooldown as f64 / 20.
                )
            }
            1 => format!("Radius  {:.1} cells", f64::from(self.radius) * 0.5),
            3 if self.capture => "Select trees, mines and chests".into(),
            3 if parent.is_none() => "Drag onto canvas or click to place".into(),
            _ => point
                .map(|o| {
                    let p = maps::position(o);
                    format!(
                        "#{}    X {:.2}    Z {:.2}   {}",
                        o.id,
                        p.0,
                        p.1,
                        if map.scene.overridden(o) { "*" } else { "" }
                    )
                })
                .unwrap_or_else(|| "Select to view coordinates".into()),
        });
        if let Some(group) = parent
            && self.group
        {
            group.members().to_vec()
        } else {
            selected.into_iter().collect()
        }
    }
}
