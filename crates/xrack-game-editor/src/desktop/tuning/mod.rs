//! A paged view of the same reflected values as the JSON balance sheet.
//! The backing snapshot belongs to the open window. It is never authoritative.
mod character;
pub(super) mod collision;
mod inputs;
mod platform;
mod story;
use super::{Editor, Entry, PluginEvent, Studio, balance, invalid};
use crate::studio_ui::{DataCell, DataTable};
use std::{
    cell::RefCell,
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet},
    io,
    path::PathBuf,
    rc::Rc,
};
use xrack_ecs::{FieldKind, Property};
use xrack_runtime::SceneScope;

const COLS: usize = 5;
const ROWS: usize = 8;
struct Actor {
    id: u32,
    title: String,
    search: String,
    values: BTreeMap<String, (String, Property)>,
}
#[derive(Default)]
struct Table {
    character: Option<character::Sheet>,
    collision: Option<collision::Sheet>,
    inputs: Option<inputs::Inputs>,
    story: Option<story::Story>,
    scene: PathBuf,
    revision: u64,
    types: Vec<String>,
    name: String,
    fields: Vec<String>,
    actors: Vec<Actor>,
    query: String,
    view: Vec<usize>,
    sort: Option<String>,
    descending: bool,
    page: usize,
    col: usize,
    selected: Option<(u32, String)>,
}
fn entry(slot: usize, key: i64, label: String, chosen: bool) -> Entry {
    Entry {
        slot: slot as i64,
        key,
        label,
        chosen,
    }
}
fn compare(a: &str, b: &str) -> Ordering {
    if let (Ok(x), Ok(y)) = (a.parse::<i128>(), b.parse::<i128>()) {
        x.cmp(&y)
    } else if let (Ok(x), Ok(y)) = (a.parse::<f64>(), b.parse::<f64>()) {
        x.total_cmp(&y)
    } else {
        a.cmp(b)
    }
}
impl Table {
    fn load(editor: &Editor, preferred: &str) -> io::Result<Self> {
        let map = editor.doc.current();
        let reg = editor.inspector.registry();
        let mut kinds = BTreeSet::new();
        for p in &map.objects {
            let Some(data) = map.scene.components(p.id) else {
                continue;
            };
            for (name, values) in data {
                if kinds.contains(name) || reg.version(name).is_none() {
                    continue;
                }
                let row = reg
                    .inspect_fields(name, Some(values), None)
                    .map_err(io::Error::other)?;
                if row.iter().any(|(k, m, _)| balance::editable(name, k, m)) {
                    kinds.insert(name.clone());
                }
            }
        }
        let name = [preferred, "Attributes", "Skill"]
            .into_iter()
            .find(|n| kinds.contains(*n))
            .map(String::from)
            .or_else(|| kinds.first().cloned())
            .unwrap_or_default();
        let mut result = Table {
            scene: editor.file.path().into(),
            revision: editor.doc.cursor(),
            types: kinds.into_iter().collect(),
            name,
            ..Default::default()
        };
        let mut seen = BTreeSet::new();
        let mut count = 0;
        for p in &map.objects {
            let Some(values) = map.scene.components(p.id).and_then(|d| d.get(&result.name)) else {
                continue;
            };
            let row = reg
                .inspect_fields(&result.name, Some(values), None)
                .map_err(io::Error::other)?;
            let label = map.label(p.id).unwrap_or(&p.kind);
            let mut actor = Actor {
                id: p.id,
                title: format!("#{}  {label}", p.id),
                search: format!("{} {} {label}", p.id, p.kind).to_lowercase(),
                values: Default::default(),
            };
            for (path, meta, value) in row
                .iter()
                .filter(|(key, m, _)| balance::editable(&result.name, key, m))
            {
                count += 1;
                if count > balance::MAX_ROWS {
                    return Err(invalid("The component sheet exceeds 65536 rows"));
                }
                if seen.insert(path.to_string()) {
                    result.fields.push(path.into());
                }
                actor.values.insert(path.into(), (value.into(), *meta));
            }
            if !actor.values.is_empty() {
                result.actors.push(actor);
            }
        }
        result.filter();
        Ok(result)
    }
    fn filter(&mut self) {
        self.view = (0..self.actors.len())
            .filter(|&i| self.actors[i].search.contains(&self.query))
            .collect();
        self.view.sort_by(|&a, &b| {
            let a = &self.actors[a];
            let b = &self.actors[b];
            let order = if let Some(field) = &self.sort {
                match (a.values.get(field), b.values.get(field)) {
                    (Some((a, _)), Some((b, _))) => compare(a, b),
                    (None, Some(_)) => return Ordering::Greater,
                    (Some(_), None) => return Ordering::Less,
                    _ => Ordering::Equal,
                }
            } else {
                a.id.cmp(&b.id)
            };
            (if self.descending {
                order.reverse()
            } else {
                order
            })
            .then(a.id.cmp(&b.id))
        });
        self.page = self.page.min(self.view.len().saturating_sub(1) / ROWS);
        self.col = self.col.min(self.fields.len().saturating_sub(1) / COLS);
        let before = self.selected.take();
        let actor = before
            .as_ref()
            .and_then(|(id, _)| self.visible().find(|v| v.id == *id))
            .or_else(|| self.visible().next());
        self.selected = actor.and_then(|actor| {
            let mut choices = self.columns().filter(|c| actor.values.contains_key(*c));
            choices
                .clone()
                .find(|c| before.as_ref().is_some_and(|(_, s)| *c == s))
                .or_else(|| choices.next())
                .map(|path| (actor.id, path.clone()))
        });
    }
    fn visible(&self) -> impl Iterator<Item = &Actor> {
        self.view
            .iter()
            .skip(self.page * ROWS)
            .take(ROWS)
            .map(|&i| &self.actors[i])
    }
    fn columns(&self) -> impl Iterator<Item = &String> + Clone {
        self.fields.iter().skip(self.col * COLS).take(COLS)
    }
    fn publish(&self, editor: &Editor, ui: &mut Studio) -> DataTable {
        let mut cells = Vec::new();
        let mut rows = Vec::new();
        let mut table = DataTable {
            types: self
                .types
                .iter()
                .enumerate()
                .map(|(i, n)| entry(i, i as i64, n.clone(), n == &self.name))
                .collect::<Vec<_>>()
                .into(),
            component_name: self.name.clone(),
            total: self.actors.len() as i64,
            matches: self.view.len() as i64,
            page: self.page as i64,
            pages: self.view.len().div_ceil(ROWS) as i64,
            offset: (self.col * COLS) as i64,
            fields: self.fields.len() as i64,
            columns: self
                .columns()
                .enumerate()
                .map(|(i, n)| {
                    let chosen = self.sort.as_ref() == Some(n);
                    let label = if chosen {
                        format!("{} {n}", if self.descending { "↓" } else { "↑" })
                    } else {
                        n.clone()
                    };
                    entry(i, i as i64, label, chosen)
                })
                .collect::<Vec<_>>()
                .into(),
            ..Default::default()
        };
        for (r, actor) in self.visible().enumerate() {
            let chosen = self
                .selected
                .as_ref()
                .is_some_and(|(id, _)| *id == actor.id);
            rows.push(entry(r, actor.id.into(), actor.title.clone(), chosen));
            for (col, path) in self.columns().enumerate() {
                let Some((text, p)) = actor.values.get(path) else {
                    continue;
                };
                let active = chosen && self.selected.as_ref().is_some_and(|(_, k)| k == path);
                if active {
                    table.actor = actor.id.into();
                    table.value = text.clone();
                    table.kind = p.ty.into();
                    table.field = path.clone();
                    table.low = p.min.unwrap_or("−∞").into();
                    table.high = p.max.unwrap_or("∞").into();
                    table.batch = self
                        .view
                        .iter()
                        .filter(|&&i| self.actors[i].values.contains_key(path))
                        .count() as i64;
                    table.can_cast = editor
                        .doc
                        .current()
                        .scene
                        .components(actor.id)
                        .is_some_and(|d| d.contains_key("Skill"));
                }
                cells.push(DataCell {
                    slot: (r * COLS + col) as i64,
                    actor: actor.id.into(),
                    path: path.clone(),
                    text: text.clone(),
                    selected: active,
                    toggle: p.kind == FieldKind::Toggle,
                });
            }
        }
        table.cells = cells.into();
        table.actors = rows.into();
        ui.set_tuning_input(table.value.clone());
        table
    }
    fn reload(&mut self, editor: &Editor) -> io::Result<()> {
        let mut fresh = Self::load(editor, &self.name)?;
        fresh.query = self.query.clone();
        fresh.sort = self.sort.clone();
        fresh.descending = self.descending;
        fresh.page = self.page;
        fresh.col = self.col;
        fresh.selected = self.selected.clone();
        fresh.filter();
        *self = fresh;
        Ok(())
    }
    fn action(
        &mut self,
        editor: &mut Editor,
        ui: &mut Studio,
        verb: &str,
        key: i64,
        value: &str,
    ) -> io::Result<()> {
        if verb == "close" {
            ui.set_motor_open(false);
            ui.set_motor_form(Default::default());
            ui.set_collision_open(false);
            ui.set_collision_form(Default::default());
            ui.set_input_open(false);
            ui.set_input_capture(0);
            ui.set_story_open(false);
            ui.set_tuning_open(false);
            ui.set_tuning(Default::default());
            *self = Default::default();
            return Ok(());
        }
        if editor.session.is_some()
            || editor.peer.is_some()
            || ui.get_player()
            || editor.pending_import.is_some()
            || editor.file.cell_session().is_some()
        {
            return Err(invalid("Open a complete local scene to edit gameplay data"));
        }
        if ui.get_panel() == 10 && ui.get_xr_source() != ui.get_xr_buffer() {
            return Err(invalid("Apply or revert the XRack draft first"));
        }
        if verb == "open" {
            *self = Self::load(editor, value)?;
            ui.set_motor_open(false);
            ui.set_collision_open(false);
            ui.set_input_open(false);
            ui.set_input_capture(0);
            ui.set_tuning_search(String::new());
            ui.set_story_open(false);
            ui.set_tuning_open(true);
        } else if !ui.get_tuning_open() || self.scene != editor.file.path() {
            return Err(invalid("Reopen the data table for this scene"));
        } else if self.revision != editor.doc.cursor() {
            self.reload(editor)?;
            ui.set_motor_open(false);
            ui.set_collision_open(false);
            ui.set_input_open(false);
            ui.set_input_capture(0);
            ui.set_story_open(false);
            let refreshed = self.publish(editor, ui);
            ui.set_tuning(refreshed);
            return Err(invalid("The scene changed. Review the refreshed values"));
        }
        if let Some(sheet) = &mut self.character {
            let cmd = verb
                .strip_prefix("motor-")
                .ok_or_else(|| invalid("Return to game data first"))?;
            if cmd == "back" {
                ui.set_motor_open(false);
                ui.set_motor_form(Default::default());
                self.reload(editor)?;
                let table = self.publish(editor, ui);
                ui.set_tuning(table);
                return Ok(());
            }
            sheet.action(editor, ui, cmd, key)?;
            self.revision = editor.doc.cursor();
            return Ok(());
        }
        if verb == "character"
            && self.inputs.is_none()
            && self.story.is_none()
            && self.collision.is_none()
        {
            let actor = if key > 0 {
                u32::try_from(key).ok()
            } else {
                editor.selected
            }
            .ok_or_else(|| invalid("Select a character actor"))?;
            self.character = Some(character::Sheet::open(editor, actor, ui)?);
            return Ok(());
        }
        if let Some(sheet) = &mut self.collision {
            let cmd = verb
                .strip_prefix("collision-")
                .ok_or_else(|| invalid("Return to game data first"))?;
            if cmd == "back" {
                ui.set_collision_open(false);
                ui.set_collision_form(Default::default());
                self.reload(editor)?;
                let table = self.publish(editor, ui);
                ui.set_tuning(table);
                return Ok(());
            }
            sheet.action(editor, ui, cmd, key, value)?;
            self.revision = editor.doc.cursor();
            return Ok(());
        }
        if verb == "collision" && self.inputs.is_none() && self.story.is_none() {
            let actor = if key > 0 {
                u32::try_from(key).ok()
            } else {
                editor.selected
            }
            .ok_or_else(|| invalid("Select an actor to edit collisions"))?;
            self.collision = Some(collision::Sheet::open(editor, actor, ui)?);
            return Ok(());
        }
        if let Some(input) = &mut self.inputs {
            let cmd = verb
                .strip_prefix("input-")
                .ok_or_else(|| invalid("Return to the data table first"))?;
            if cmd == "back" {
                ui.set_input_open(false);
                ui.set_input_capture(0);
                self.reload(editor)?;
                let view = self.publish(editor, ui);
                ui.set_tuning(view);
                return Ok(());
            }
            input.action(editor, ui, cmd, key, value)?;
            self.revision = editor.doc.cursor();
            return Ok(());
        }
        if verb == "inputs" && self.story.is_none() {
            let actor = if key > 0 {
                u32::try_from(key).ok()
            } else {
                editor.selected
            }
            .ok_or_else(|| invalid("Select an actor to edit input bindings"))?;
            self.inputs = Some(inputs::Inputs::open(editor.doc.current(), actor, ui)?);
            return Ok(());
        }
        if verb == "story" {
            let actor = if key > 0 {
                u32::try_from(key).ok()
            } else {
                editor.selected
            }
            .ok_or_else(|| invalid("Select a dialogue actor"))?;
            let state = story::Story::open(editor.doc.current(), actor)?;
            state.publish(editor.doc.current(), ui)?;
            self.story = Some(state);
            return Ok(());
        }
        if let Some(cmd) = verb.strip_prefix("story-") {
            if cmd == "back" {
                ui.set_story_open(false);
                self.reload(editor)?;
                let view = self.publish(editor, ui);
                ui.set_tuning(view);
                return Ok(());
            }
            let state = self
                .story
                .as_mut()
                .ok_or_else(|| invalid("Open a dialogue first"))?;
            if matches!(cmd, "undo" | "redo") {
                let actor = ui.get_story().actor as u32;
                history(editor, ui, cmd)?;
                *state = story::Story::open(editor.doc.current(), actor)?;
                state.publish(editor.doc.current(), ui)?;
            } else {
                state.action(editor, ui, cmd, key)?;
            }
            self.revision = editor.doc.cursor();
            return Ok(());
        }
        if self.story.is_some() {
            return Err(invalid("Return to the data table first"));
        }
        let bad = || invalid("Select a visible actor and field");
        match verb {
            "open" | "dismiss" => {}
            "filter" => {
                self.query = value.trim().trim_start_matches('#').to_lowercase();
                self.page = 0;
                self.filter();
            }
            "type" => {
                let name = self.types.get(key as usize).ok_or_else(bad)?;
                *self = Self::load(editor, name)?;
                ui.set_tuning_search(String::new());
            }
            "page" | "columns" => {
                let at = if verb == "page" {
                    &mut self.page
                } else {
                    &mut self.col
                };
                *at = at.saturating_add_signed(key.signum() as isize);
                self.filter();
            }
            "sort" => {
                let field = if key < 0 {
                    None
                } else {
                    Some(self.columns().nth(key as usize).ok_or_else(bad)?.clone())
                };
                self.descending = field == self.sort && !self.descending;
                self.sort = field;
                self.page = 0;
                self.filter();
            }
            "pick" | "row" => {
                let index = usize::try_from(key).map_err(|_| bad())?;
                let (id, path) = {
                    let (actor, field) = if verb == "pick" && index < ROWS * COLS {
                        let actor = self.visible().nth(index / COLS).ok_or_else(bad)?;
                        let field = self.columns().nth(index % COLS).ok_or_else(bad)?;
                        (actor, field)
                    } else if verb == "row" {
                        let actor = self
                            .visible()
                            .find(|a| a.id as usize == index)
                            .ok_or_else(bad)?;
                        let field = self
                            .columns()
                            .find(|k| actor.values.contains_key(*k))
                            .ok_or_else(bad)?;
                        (actor, field)
                    } else {
                        return Err(bad());
                    };
                    if !actor.values.contains_key(field) {
                        return Err(bad());
                    }
                    (actor.id, field.clone())
                };
                self.selected = Some((id, path));
            }
            "locate" => {
                let id = self
                    .visible()
                    .find(|r| i64::from(r.id) == key)
                    .ok_or_else(bad)?
                    .id;
                editor.handle("select", [id.into(), 0.], [0.; 2])?;
                editor.inspector.select_component(&self.name)?;
                editor.properties = true;
                editor.draw(ui, false);
                return self.action(editor, ui, "close", 0, "");
            }
            "set" | "fill" => {
                let (id, path) = self.selected.as_ref().ok_or_else(bad)?;
                let value = value.trim();
                if value.is_empty() || value.len() > 128 {
                    return Err(invalid("Enter a number or boolean"));
                }
                let edits = self
                    .view
                    .iter()
                    .map(|&i| &self.actors[i])
                    .filter(|a| a.id == *id || verb == "fill")
                    .filter(|a| a.values.contains_key(path))
                    .map(|a| (a.id, path.as_str(), Some(value)));
                if editor.apply_values(&self.name, edits)? {
                    editor.plugin_event(PluginEvent::SceneChanged);
                    editor.draw(ui, false);
                    self.reload(editor)?;
                }
            }
            "undo" | "redo" => {
                history(editor, ui, verb)?;
                self.reload(editor)?;
            }
            "cast" => {
                let mut data = self.publish(editor, ui);
                if !data.can_cast {
                    return Err(invalid("Attach a Skill to this actor"));
                }
                cast(editor, &mut data)?;
                ui.set_tuning(data);
                return Ok(());
            }
            _ => return Err(invalid("Unknown data table action")),
        }
        let data = self.publish(editor, ui);
        ui.set_tuning(data);
        Ok(())
    }
}

pub(super) fn history(editor: &mut Editor, ui: &mut Studio, verb: &str) -> io::Result<()> {
    editor.handle(verb, [0.; 2], [0.; 2])?;
    editor.set_terrain(ui)?;
    editor.plugin_event(if verb == "undo" {
        PluginEvent::Undo
    } else {
        PluginEvent::Redo
    });
    editor.draw(ui, false);
    Ok(())
}

fn cast(editor: &Editor, data: &mut DataTable) -> io::Result<()> {
    use xrack_game::combat::{self, CombatEvent, Vitals};
    let map = editor.doc.current();
    let mut game = editor.inspector.profile().start(map, Default::default())?;
    let actor = data.actor as u32;
    let entity = game
        .entity(actor)
        .ok_or_else(|| invalid("Missing caster"))?;
    let skill = combat::equipped_skill(&game.runtime.app.world, entity)
        .map_err(|_| invalid("Invalid skill"))?;
    let target = skill.target.id().unwrap_or(actor);
    let victim = game
        .entity(target)
        .ok_or_else(|| invalid("Missing target"))?;
    game.cast_actor(Some(actor))?;
    for tick in 1..=150 {
        game.step().map_err(io::Error::other)?;
        let world = &game.runtime.app.world;
        for event in world.current_events::<CombatEvent>() {
            match *event {
                CombatEvent::Cast {
                    source,
                    amount,
                    absorbed,
                    kind,
                    ..
                } if source == entity => {
                    data.casts += 1;
                    if kind == combat::SkillKind::Damage {
                        data.damage += i64::from(amount);
                    }
                    data.absorbed += i64::from(absorbed);
                }
                CombatEvent::Rejected { source, reason } if source == entity => {
                    return Err(invalid(&format!("Skill rejected: {reason:?}")));
                }
                _ => {}
            }
        }
        if data.casts > 0 {
            data.reading = true;
            data.duration = tick;
            data.target = target.into();
            data.cost = skill.cost.into();
            data.remaining = world.get::<Vitals>(entity).map_or(0, |v| v.cooldown.into());
            data.health = world.get::<Vitals>(victim).map_or(0, |v| v.health.into());
            return Ok(());
        }
    }
    Err(invalid("No skill effects were delivered within 150 ticks"))
}

pub(super) fn bind(editor: &Rc<RefCell<Editor>>, ui: &mut Studio, scope: &mut SceneScope) {
    let state = editor.clone();
    let table = Rc::new(RefCell::new(Table::default()));
    let test = table.clone();
    scope.keep(ui.input_pad().connect_component(
        ui.as_weak(),
        move |ui, (device, connected, left, right, buttons)| {
            if ui.get_input_open()
                && let Some(input) = test.borrow_mut().inputs.as_mut()
            {
                input.observe(
                    ui,
                    Some(xrack_runtime::GamepadEvent {
                        device: *device,
                        connected: *connected,
                        left_stick: *left,
                        right_stick: *right,
                        buttons: *buttons,
                        ..Default::default()
                    }),
                );
            }
        },
    ));
    let test = table.clone();
    scope.keep(
        ui.release_inputs()
            .connect_component(ui.as_weak(), move |ui, _| {
                if ui.get_input_open()
                    && let Some(input) = test.borrow_mut().inputs.as_mut()
                {
                    input.observe(ui, None);
                }
            }),
    );
    scope.keep(
        ui.tune()
            .connect_component(ui.as_weak(), move |ui, (verb, key, value)| {
                let mut editor = state.borrow_mut();
                let result = table
                    .borrow_mut()
                    .action(&mut editor, ui, verb, *key, value);
                ui.set_failed(result.is_err());
                ui.set_notice(result.err().map(|e| e.to_string()).unwrap_or_default());
            }),
    );
}
