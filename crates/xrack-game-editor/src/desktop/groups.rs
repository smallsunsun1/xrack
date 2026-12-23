//! Scene group membership and deferred notification preview.
use super::{Editor, Entry, Studio, invalid, play};
use std::{collections::BTreeMap, io};
use xrack_ecs::Inspection;
use xrack_game::{
    groups::{Delivery, Groups},
    map::{History, WorldMap},
};

#[derive(Default)]
pub(super) struct GroupBrowser {
    revision: xrack_ecs::Revision,
    keys: BTreeMap<String, i64>,
    next: i64,
    definitions: Option<History<BTreeMap<String, String>>>,
    usage: BTreeMap<String, BTreeMap<usize, usize>>,
}

impl GroupBrowser {
    fn names(&mut self, counts: &BTreeMap<String, usize>, name: &str) -> Vec<Entry> {
        // Counts can change without changing the row's identity.
        self.keys.retain(|n, _| counts.contains_key(n));
        counts
            .iter()
            .map(|(n, count)| Entry {
                key: *count as i64,
                slot: *self.keys.entry(n.clone()).or_insert_with(|| {
                    self.next += 1;
                    self.next
                }),
                label: n.clone(),
                chosen: n == name,
            })
            .collect()
    }
}

fn authored(map: &WorldMap, key: u32) -> io::Result<Groups> {
    if !map
        .scene
        .components(key)
        .is_some_and(|c| c.contains_key("Groups"))
    {
        return Ok(Groups::default());
    }
    let groups = play::read::<Groups>(map, key, "Groups")
        .ok_or_else(|| invalid("Invalid scene group membership"))?;
    groups.validate().map_err(io::Error::other)?;
    Ok(groups)
}

impl Editor {
    fn group_roster(&self) -> BTreeMap<String, Vec<u32>> {
        let session = self.session.as_ref();
        let map = session.map_or_else(|| self.doc.current(), |s| &s.scene);
        let mut result = BTreeMap::<String, Vec<u32>>::new();
        for (id, _) in map.hierarchy() {
            if !self.in_scope(id) {
                continue;
            }
            let local;
            let names = if let Some(s) = session {
                s.entity(id)
                    .and_then(|e| s.runtime.app.world.get::<Groups>(e))
            } else {
                local = play::read::<Groups>(map, id, "Groups");
                local.as_ref()
            };
            if let Some(names) = names {
                for name in names.names() {
                    result.entry(name.to_owned()).or_default().push(id);
                }
            }
        }
        result
    }

    pub(super) fn draw_groups(&mut self, ui: &mut Studio, simulation_only: bool) {
        if !ui.get_scene_groups_open() {
            return;
        }
        if ui.get_hub() || ui.get_player() || self.peer.is_some() || self.pending_import.is_some() {
            ui.set_scene_groups_open(false);
            return;
        }
        if let Some(session) = &self.session {
            let world = &session.runtime.app.world;
            if simulation_only
                && !world.structure_changed(self.groups.revision)
                && !world.component_changed::<Groups>(self.groups.revision)
            {
                return;
            }
            self.groups.revision = world.revision();
        }
        let available =
            self.session.is_none() && self.levels.directory.is_some() && self.bench.solo.is_none();
        ui.set_group_project_available(available);
        if ui.get_group_project() {
            if available {
                self.draw_group_project(ui);
                return;
            }
            ui.set_group_project(false);
        }
        let roster = self.group_roster();
        let name = ui.get_scene_group_name();
        let query = ui.get_scene_group_query().trim().to_lowercase();
        let members = roster.get(&name).map_or(&[][..], Vec::as_slice);
        let selected = members
            .iter()
            .copied()
            .collect::<std::collections::BTreeSet<_>>();
        let mut counts = roster
            .iter()
            .map(|(n, ids)| (n.clone(), ids.len()))
            .collect::<BTreeMap<_, _>>();
        if self.session.is_none() {
            for n in self.levels.catalog.groups().keys() {
                counts.entry(n.clone()).or_default();
            }
        }
        let names = self.groups.names(&counts, &name);
        let map = self
            .session
            .as_ref()
            .map_or_else(|| self.doc.current(), |s| &s.scene);
        let kinds = map
            .objects
            .iter()
            .map(|p| (p.id, p.kind.as_str()))
            .collect::<BTreeMap<_, _>>();
        let only = ui.get_scene_group_only();
        let mut actors = Vec::new();
        for (id, depth) in map.hierarchy() {
            let chosen = selected.contains(&id);
            if !self.in_scope(id) || only && !chosen {
                continue;
            }
            let caption = map.label(id).unwrap_or(kinds[&id]);
            let label = format!("{}#{id}   {caption}", "    ".repeat(depth.min(8)));
            if !query.is_empty() && !label.to_lowercase().contains(&query) {
                continue;
            }
            actors.push(Entry {
                slot: actors.len() as i64,
                key: id.into(),
                label,
                chosen,
            });
        }
        if ui.get_scene_group_rows() != names {
            ui.set_scene_group_rows(names);
        }
        if ui.get_scene_group_actors() != actors {
            ui.set_scene_group_actors(actors);
        }
        ui.set_scene_group_count(members.len() as i64);
        ui.set_scene_group_sender(members.first().copied().unwrap_or(0).into());
        ui.set_scene_group_targets(self.selected.map_or(0, |id| self.targets(id).len() as i64));
    }

    pub(super) fn group_action(
        &mut self,
        ui: &mut Studio,
        verb: &str,
        key: i64,
    ) -> io::Result<&'static str> {
        if self.peer.is_some() || ui.get_player() || self.pending_import.is_some() {
            return Err(invalid(
                "Choose a local scene and finish pending imports first",
            ));
        }
        if verb == "groups-open" {
            let roster = self.group_roster();
            let current = self
                .selected
                .and_then(|id| roster.iter().find(|(_, ids)| ids.contains(&id)));
            ui.set_scene_group_name(
                current
                    .or_else(|| roster.first_key_value())
                    .map(|(n, _)| n.clone())
                    .or_else(|| {
                        self.levels
                            .catalog
                            .groups()
                            .keys()
                            .next()
                            .filter(|_| self.session.is_none())
                            .cloned()
                    })
                    .unwrap_or_default(),
            );
            ui.set_group_project(false);
            ui.set_scene_group_query(String::new());
            ui.set_scene_group_only(false);
            ui.set_scene_group_value("3".into());
            ui.set_scene_groups_open(true);
            return Ok("");
        }
        if !ui.get_scene_groups_open() {
            return Err(invalid("Open scene groups first"));
        }
        match verb {
            "groups-close" => {
                ui.set_scene_groups_open(false);
                return Ok("");
            }
            "groups-refresh" => return Ok(""),
            "groups-name" => {
                self.fill_group_note(ui);
                return Ok("");
            }
            "groups-project"
            | "groups-local"
            | "groups-define"
            | "groups-forget"
            | "groups-project-undo"
            | "groups-project-redo" => {
                return self.project_group_action(ui, verb);
            }
            "groups-pick" => {
                let rows = ui.get_scene_group_rows();
                let row = rows
                    .iter()
                    .find(|row| row.slot == key)
                    .ok_or_else(|| invalid("Select a scene group"))?;
                ui.set_scene_group_name(row.label.clone());
                self.fill_group_note(ui);
                return Ok("");
            }
            _ => {}
        }
        if ui.get_group_project() {
            return Err(invalid("Open a scene to edit its group memberships"));
        }
        let name = ui.get_scene_group_name();
        if !Groups::valid_name(&name) {
            return Err(invalid(
                "Enter a group name without surrounding whitespace or control characters",
            ));
        }
        if verb == "groups-notify" {
            let session = self
                .session
                .as_mut()
                .ok_or_else(|| invalid("Start play to send a group notification"))?;
            let sender = u32::try_from(ui.get_scene_group_sender())
                .ok()
                .filter(|id| *id != 0)
                .ok_or_else(|| invalid("Choose a populated group"))?;
            if !session.group_members(&name).contains(&sender) {
                return Err(invalid("Group changed before notification"));
            }
            let value = ui
                .get_scene_group_value()
                .trim()
                .parse()
                .map_err(|_| invalid("Enter an integer notification value"))?;
            let order = if ui.get_scene_group_reverse() {
                Delivery::Reverse
            } else {
                Delivery::Forward
            };
            session.notify_group(sender, &name, value, order)?;
            return Ok("");
        }
        if verb == "groups-locate" {
            let actor = u32::try_from(key).map_err(|_| invalid("Select a scene object"))?;
            if !ui.get_scene_group_actors().iter().any(|row| row.key == key)
                || !self.in_scope(actor)
            {
                return Err(invalid("Actor list changed"));
            }
            self.selected = Some(actor);
            self.selected_set.clear();
            self.multiple = false;
            ui.set_scene_groups_open(false);
            return Ok("");
        }
        if self.session.is_some() {
            return Err(invalid("Stop play before editing group membership"));
        }
        if verb == "groups-select" {
            let ids = self
                .group_roster()
                .remove(&name)
                .ok_or_else(|| invalid("Choose a populated group"))?;
            self.selected = ids.first().copied();
            self.multiple = ids.len() > 1;
            self.selected_set = if self.multiple {
                ids.into_iter().collect()
            } else {
                Default::default()
            };
            ui.set_scene_groups_open(false);
            return Ok("");
        }
        let (ids, desired) = match verb {
            "groups-add" | "groups-remove" => {
                let id = self
                    .selected
                    .ok_or_else(|| invalid("Select one or more objects"))?;
                (self.targets(id), Some(verb == "groups-add"))
            }
            "groups-toggle" => {
                if !ui.get_scene_group_actors().iter().any(|row| row.key == key) {
                    return Err(invalid("Reselect an actor"));
                }
                (
                    vec![u32::try_from(key).map_err(|_| invalid("Choose an actor"))?],
                    None,
                )
            }
            _ => return Err(invalid("Unknown group action")),
        };
        if ids.iter().any(|&id| !self.in_scope(id)) {
            return Err(invalid("Selection outside the edited hierarchy"));
        }
        self.doc.transaction("Edit scene group membership", |map| {
            for &id in &ids {
                let mut group = authored(map, id)?;
                let add = desired.unwrap_or_else(|| !group.contains(&name));
                let changed = if add {
                    group.join(&name).map_err(io::Error::other)?
                } else {
                    group.leave(&name)
                };
                if changed {
                    let mut data = map.scene.components(id).cloned().unwrap_or_default();
                    data.insert("Groups".into(), Inspection::collect(&group).stored);
                    map.set_components(id, data)?;
                }
            }
            map.validate_references(self.inspector.registry())?;
            self.inspector.validate(map)
        })?;
        Ok("")
    }
}

impl Editor {
    fn fill_group_note(&self, ui: &mut Studio) {
        let name = ui.get_scene_group_name();
        ui.set_group_note(
            self.levels
                .catalog
                .groups()
                .get(&name)
                .cloned()
                .unwrap_or_default(),
        );
    }

    /// Include unsaved parked levels. Snapshot membership only when entering
    /// the directory, never on each text edit or simulation tick.
    fn index_project_groups(&mut self) -> io::Result<()> {
        let mut usage = BTreeMap::<String, BTreeMap<usize, usize>>::new();
        for (index, (_, scene)) in self.documents().enumerate() {
            for actor in &scene.objects {
                if scene
                    .scene
                    .components(actor.id)
                    .is_some_and(|data| data.contains_key("Groups"))
                {
                    let groups = authored(scene, actor.id)?;
                    for name in groups.names() {
                        *usage
                            .entry(name.to_owned())
                            .or_default()
                            .entry(index)
                            .or_default() += 1;
                    }
                }
            }
        }
        self.groups.usage = usage;
        let current = self.levels.catalog.groups();
        if self
            .groups
            .definitions
            .as_ref()
            .is_none_or(|h| h.current() != current)
        {
            self.groups.definitions = Some(History::new(current.clone(), 32));
        }
        Ok(())
    }

    fn draw_group_project(&mut self, ui: &mut Studio) {
        let name = ui.get_scene_group_name();
        let declared = self.levels.catalog.groups();
        let mut counts = self
            .groups
            .usage
            .iter()
            .map(|(n, levels)| (n.clone(), levels.values().sum()))
            .collect::<BTreeMap<_, usize>>();
        for n in declared.keys() {
            counts.entry(n.clone()).or_default();
        }
        let names = self.groups.names(&counts, &name);
        let usage = self.groups.usage.get(&name);
        let rows = self
            .levels
            .catalog
            .names()
            .iter()
            .enumerate()
            .map(|(index, label)| Entry {
                key: usage
                    .and_then(|levels| levels.get(&index))
                    .copied()
                    .unwrap_or(0) as i64,
                slot: index as i64,
                label: label.clone(),
                chosen: index == self.levels.index,
            })
            .collect::<Vec<_>>();
        if ui.get_scene_group_rows() != names {
            ui.set_scene_group_rows(names);
        }
        if ui.get_group_levels() != rows {
            ui.set_group_levels(rows);
        }
        ui.set_scene_group_count(counts.get(&name).copied().unwrap_or(0) as i64);
        ui.set_group_registered(declared.contains_key(&name));
        ui.set_group_used_in(usage.map_or(0, |levels| levels.len() as i64));
        ui.set_group_can_undo(
            self.groups
                .definitions
                .as_ref()
                .is_some_and(History::can_undo),
        );
        ui.set_group_can_redo(
            self.groups
                .definitions
                .as_ref()
                .is_some_and(History::can_redo),
        );
    }

    fn project_group_action(&mut self, ui: &mut Studio, verb: &str) -> io::Result<&'static str> {
        if self.session.is_some() || self.levels.directory.is_none() || self.bench.solo.is_some() {
            return Err(invalid(
                "Stop play and open the full project to edit its group directory",
            ));
        }
        if verb == "groups-project" {
            self.index_project_groups()?;
            ui.set_group_project(true);
            if ui.get_scene_group_name().is_empty()
                && let Some(name) = self.groups.usage.keys().next()
            {
                ui.set_scene_group_name(name.clone());
            }
            self.fill_group_note(ui);
            return Ok("");
        }
        if !ui.get_group_project() {
            return Err(invalid("Open the project group directory first"));
        }
        if verb == "groups-local" {
            ui.set_group_project(false);
            return Ok("");
        }
        let catalog = &mut self.levels.catalog;
        let history = self
            .groups
            .definitions
            .as_mut()
            .filter(|h| h.current() == catalog.groups())
            .ok_or_else(|| invalid("Project groups changed. Reopen the directory."))?;
        match verb {
            "groups-define" | "groups-forget" => {
                let name = ui.get_scene_group_name();
                history.transaction("Edit project groups", |defs| {
                    if verb == "groups-define" {
                        defs.insert(name, ui.get_group_note());
                    } else if defs.remove(&name).is_none() {
                        return Err(invalid("Select a declared group first"));
                    }
                    catalog.set_groups(defs)
                })?;
            }
            "groups-project-undo" | "groups-project-redo" => {
                let redo = verb == "groups-project-redo";
                let (_, next) = history
                    .adjacent_snapshot(redo)
                    .ok_or_else(|| invalid("No project group change available"))?;
                catalog.set_groups(next)?;
                if redo {
                    history.redo();
                } else {
                    history.undo();
                }
            }
            _ => return Err(invalid("Unknown group directory action")),
        }
        self.fill_group_note(ui);
        Ok("")
    }
}
