//! Authored data layers and per-scene visibility. Collaboration reserves
//! object cells at the document server, independently of local visibility.
use super::{Editor, Studio, invalid};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};
use xrack_game::{authoring::DataLayer, map::WorldMap};

#[derive(Default)]
struct Filter {
    active: String,
    hidden: BTreeSet<String>,
    solo: Option<String>,
    source: usize,
}
#[derive(Default)]
pub(super) struct LayerTools {
    review: Option<Review>,
    filters: BTreeMap<usize, Filter>,
    pub hidden: BTreeSet<u32>,
}
struct Review {
    source: usize,
    revisions: Vec<u64>,
    updates: Vec<(usize, WorldMap)>,
    summary: String,
}
impl Editor {
    fn revisions(&self) -> Vec<u64> {
        (0..self.levels.catalog.names().len())
            .map(|i| {
                if i == self.levels.index {
                    self.doc.cursor()
                } else {
                    self.levels.parked[&i].doc.cursor()
                }
            })
            .collect()
    }
    fn layer_plan(&self, index: usize) -> io::Result<Review> {
        let names = self.levels.catalog.names();
        let name = names
            .get(index)
            .ok_or_else(|| invalid("Source level not found"))?;
        let maps = WorldMap::resolve_sublevels(
            name,
            |k| self.level_map(names.iter().position(|n| n == k)?),
            self.inspector.registry(),
        )?;
        let mut updates = Vec::new();
        let mut path = Vec::new();
        for (key, map) in maps {
            let id = names
                .iter()
                .position(|n| n == &key)
                .ok_or_else(|| invalid("Level removed"))?;
            if index != self.levels.index && id == self.levels.index {
                return Err(invalid("This group would create a sublevel cycle"));
            }
            let previous = self
                .level_map(id)
                .ok_or_else(|| invalid("Source level not found"))?;
            if previous != &map {
                self.check_layer_candidate(&map)?;
                updates.push((id, map));
                path.push(format!("{key} *"));
            } else {
                path.push(key);
            }
        }
        Ok(Review {
            source: self.levels.index,
            revisions: self.revisions(),
            summary: format!("{} updates   ·   {}", updates.len(), path.join("  →  ")),
            updates,
        })
    }
    fn check_layer_candidate(&self, map: &WorldMap) -> io::Result<()> {
        map.to_scene()?;
        self.inspector.validate(map)?;
        super::workbench::motion::validate(map, &self.assets)?;
        self.validate_plugins(map)
    }
    fn commit_layers(&mut self, review: Review) -> io::Result<()> {
        if review.source != self.levels.index || self.revisions() != review.revisions {
            return Err(invalid("Scene changed since preview, Analyze again"));
        }
        for (_, map) in &review.updates {
            self.check_layer_candidate(map)?;
        }
        for (i, map) in review.updates {
            let history = if i == self.levels.index {
                &mut self.doc
            } else {
                &mut self
                    .levels
                    .parked
                    .get_mut(&i)
                    .ok_or_else(|| invalid("Scene closed"))?
                    .doc
            };
            history.transaction("Sync sublevel", |draft| {
                *draft = map;
                Ok::<_, io::Error>(())
            })?;
        }
        self.reconcile_selection();
        Ok(())
    }
    pub(super) fn draw_layers(&mut self, ui: &mut Studio) {
        if !ui.get_layers_open()
            || self
                .layer_tools
                .review
                .as_ref()
                .is_some_and(|v| v.source != self.levels.index)
        {
            self.layer_tools.review = None;
        }
        if self.session.is_some() || ui.get_player() {
            ui.set_layers_open(false);
            return;
        }
        let map = self.doc.current();
        let layers = &map.scene.layers;
        let filter = self
            .layer_tools
            .filters
            .entry(self.levels.index)
            .or_default();
        filter.hidden.retain(|k| layers.contains_key(k));
        if filter
            .solo
            .as_ref()
            .is_some_and(|k| !layers.contains_key(k))
        {
            filter.solo = None;
        }
        if !layers.contains_key(&filter.active) {
            filter.active = layers.keys().next().cloned().unwrap_or_default();
        }
        let blocked = &mut self.layer_tools.hidden;
        blocked.clone_from(&self.work.hidden);
        if let Some(g) = filter.solo.as_ref().and_then(|name| layers.get(name)) {
            blocked.extend(
                map.objects
                    .iter()
                    .filter(|p| !g.members.contains(&p.id))
                    .map(|p| p.id),
            );
        }
        for key in &filter.hidden {
            if let Some(g) = layers.get(key) {
                blocked.extend(&g.members);
            }
        }
        if !ui.get_layers_open() {
            return;
        }
        let mut count = 0;
        ui.set_layer_rows(
            layers
                .iter()
                .enumerate()
                .map(|(n, (k, v))| {
                    let hidden = filter.hidden.contains(k);
                    if !hidden {
                        count += 1;
                    }
                    crate::studio_ui::Entry {
                        slot: n as i64,
                        key: n as i64,
                        chosen: k == &filter.active,
                        label: format!(
                            "{}  {}    ·   {}",
                            if hidden {
                                "○"
                            } else if !v.source.is_empty() {
                                "◆"
                            } else {
                                "●"
                            },
                            k,
                            v.members.len()
                        ),
                    }
                })
                .collect(),
        );
        ui.set_layer_summary(format!(
            "{}   ·   {} / {} layers on    ·    {} objects visible",
            self.levels.catalog.names()[self.levels.index],
            count,
            layers.len(),
            map.objects
                .iter()
                .filter(|o| !blocked.contains(&o.id))
                .count()
        ));
        ui.set_layer_focus(filter.active.clone());
        ui.set_layer_solo(filter.solo.is_some());
        ui.set_layer_muted(filter.hidden.contains(&filter.active));
        let active = layers.get(&filter.active);
        ui.set_layer_moved(active.map_or(0, |l| l.moved(map) as i64));
        ui.set_layer_review(
            self.layer_tools
                .review
                .as_ref()
                .map_or_else(String::new, |v| v.summary.clone()),
        );
        ui.set_layer_source(active.map_or_else(String::new, |l| l.source.clone()));
        ui.set_layer_members(
            map.objects
                .iter()
                .filter(|p| active.is_some_and(|l| l.members.contains(&p.id)))
                .enumerate()
                .map(|(i, p)| crate::studio_ui::Entry {
                    key: p.id.into(),
                    slot: i as i64,
                    chosen: self.selected == Some(p.id),
                    label: {
                        let coordinates = if map.transform3d(p.id).ok().flatten().is_some() {
                            let [x, y, z] = super::play::position(map, p);
                            format!("{x:.3}, {y:.3}, {z:.3}")
                        } else {
                            format!("{}, {}", p.at[0], p.at[1])
                        };
                        format!(
                            "#{}  {}    {coordinates}",
                            p.id,
                            map.label(p.id).unwrap_or(&p.kind)
                        )
                    },
                })
                .collect(),
        );
        let names = self.levels.catalog.names();
        ui.set_layer_scenes(
            names
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != self.levels.index)
                .enumerate()
                .map(|(i, (index, name))| crate::studio_ui::Entry {
                    slot: i as i64,
                    key: index as i64,
                    chosen: filter.source == index,
                    label: name.clone(),
                })
                .collect(),
        );
        self.draw_reservations(ui);
    }
    pub(super) fn draw_reservations(&self, ui: &mut Studio) {
        if !ui.get_layers_open() {
            return;
        }
        let pos = self
            .selected
            .and_then(|id| self.doc.current().objects.iter().find(|p| p.id == id))
            .map(|p| p.at.map(|x| x / 128));
        use xrack_game::collaboration::CellLeaseStatus;
        let status = self
            .peer
            .as_ref()
            .map(|p| p.cell_lease_status())
            .unwrap_or_default();
        ui.set_cell_result(match status {
            CellLeaseStatus::Idle => 0,
            CellLeaseStatus::Pending => 1,
            CellLeaseStatus::Held => 2,
            CellLeaseStatus::Occupied => 3,
            CellLeaseStatus::Outside => 4,
            CellLeaseStatus::ReadOnly => 5,
            CellLeaseStatus::Expired => 6,
        });
        let count = self.peer.as_ref().map_or(0, |peer| {
            peer.reserved_cells().filter(|(_, _, own)| *own).count()
        });
        let caption = pos.map_or_else(String::new, |at| {
            let mut text = format!("X {}    Z {}", at[0], at[1]);
            if let Some((_, id, _)) = self
                .peer
                .as_ref()
                .and_then(|p| p.reserved_cells().find(|(cell, _, _)| *cell == at))
            {
                text.push_str(&format!("  ·  P{}", id.0));
            }
            text
        });
        ui.set_cell_held(count as i64);
        ui.set_cell_owner(caption);
    }
    pub(super) fn layer_action(
        &mut self,
        ui: &mut Studio,
        verb: &str,
        key: i64,
    ) -> io::Result<&'static str> {
        if self.session.is_some() || ui.get_player() {
            return Err(invalid("Stop play first"));
        }
        if verb == "layer-open" {
            ui.set_layers_open(true);
            return Ok("Layers and sublevels");
        }
        if !ui.get_layers_open() {
            return Err(invalid("Open Data Layers"));
        }
        if matches!(verb, "layer-preview" | "layer-update" | "layer-restore") {
            if self.peer.is_some() {
                return Err(invalid("Manage sublevels in a local project"));
            }
            match verb {
                "layer-preview" => {
                    self.layer_tools.review = None;
                    self.layer_tools.review = Some(self.layer_plan(self.levels.index)?);
                    return Ok(
                        "Star marks modified levels, Confirm to refresh in dependency order",
                    );
                }
                "layer-update" => {
                    let review = self
                        .layer_tools
                        .review
                        .take()
                        .ok_or_else(|| invalid("Analyze dependencies first"))?;
                    self.commit_layers(review)?;
                    return Ok("Dependencies refreshed. Undo in each level");
                }
                _ => {
                    let active = self
                        .layer_tools
                        .filters
                        .get(&self.levels.index)
                        .and_then(|f| self.doc.current().scene.layers.get(&f.active))
                        .cloned()
                        .ok_or_else(|| invalid("Select a sublevel"))?;
                    self.doc.transaction("Reset sublevel offsets", |map| {
                        active.reset_positions(map)?;
                        map.validate()
                    })?;
                    return Ok("Sublevel positions reset");
                }
            }
        }
        let level = self.levels.index;
        let map = self.doc.current();
        let selected = self.selected.map_or_else(Vec::new, |id| self.targets(id));
        let filter = self.layer_tools.filters.entry(level).or_default();
        let active = filter.active.clone();
        let name = ui.get_layer_name().trim().to_owned();
        let layers = &map.scene.layers;
        let current = || {
            layers
                .get(&active)
                .ok_or_else(|| invalid("Select a data layer"))
        };
        match verb {
            "layer-reserve" | "layer-release" => {
                let mut cells = Vec::new();
                if verb == "layer-reserve" {
                    let ids: std::collections::BTreeSet<_> = selected.iter().copied().collect();
                    cells.extend(
                        map.objects
                            .iter()
                            .filter(|p| ids.contains(&p.id))
                            .map(|p| p.at.map(|v| v / 128)),
                    );
                    if cells.is_empty() || cells.len() != ids.len() {
                        return Err(invalid("Select existing objects first"));
                    }
                }
                self.peer
                    .as_mut()
                    .ok_or_else(|| invalid("Connect to collaboration"))?
                    .reserve_cells(cells)?;
                return Ok("Cell reservation change requested");
            }
            "layer-pick" => {
                filter.active = layers
                    .keys()
                    .nth(key as usize)
                    .cloned()
                    .ok_or_else(|| invalid("Layer changed"))?;
                return Ok("Layer switched");
            }
            "layer-choose"
                if self.levels.catalog.names().get(key as usize).is_some()
                    && key as usize != level =>
            {
                filter.source = key as usize;
                return Ok("Sublevel source selected");
            }
            "layer-eye" => {
                current()?;
                if !filter.hidden.remove(&active) {
                    filter.hidden.insert(active);
                }
                return Ok("Local visibility changed");
            }
            "layer-solo" => {
                current()?;
                filter.hidden.remove(&active);
                filter.solo = if filter.solo.as_ref() == Some(&active) {
                    None
                } else {
                    Some(active)
                };
                return Ok("Layer isolation toggled");
            }
            "layer-all" => {
                filter.solo = None;
                filter.hidden.clear();
                return Ok("All layers visible");
            }
            "layer-focus" => {
                let actor = u32::try_from(key).map_err(|_| invalid("Object changed"))?;
                let p = map
                    .objects
                    .iter()
                    .find(|p| p.id == actor && current().is_ok_and(|l| l.members.contains(&actor)))
                    .ok_or_else(|| invalid("Object outside layer"))?;
                self.selected = Some(actor);
                self.multiple = false;
                self.selected_set.clear();
                self.camera.focus(super::play::position(map, p));
                return Ok("Object located");
            }
            "layer-compose" | "layer-refresh" => {
                if self.peer.is_some() {
                    return Err(invalid("Compose sublevels in local mode"));
                }
                let refresh = verb == "layer-refresh";
                let (title, idx, offset) = if refresh {
                    let row = current()?;
                    let i = self
                        .levels
                        .catalog
                        .names()
                        .iter()
                        .position(|s| *s == row.source)
                        .ok_or_else(|| invalid("Source level removed"))?;
                    (active, i, row.offset)
                } else {
                    let x = ui
                        .get_layer_dx()
                        .trim()
                        .parse::<i32>()
                        .map_err(|_| invalid("Enter an integer offset"))?;
                    let z = ui
                        .get_layer_dz()
                        .trim()
                        .parse::<i32>()
                        .map_err(|_| invalid("Enter an integer offset"))?;
                    (name, filter.source, [x.into(), z.into()])
                };
                let source = &self
                    .levels
                    .catalog
                    .names()
                    .get(idx)
                    .ok_or_else(|| invalid("Invalid source level"))?
                    .clone();
                if idx == level {
                    return Err(invalid("Choose another level"));
                }
                if !refresh && layers.contains_key(&title) {
                    return Err(invalid("Data layer name taken"));
                }
                let mut plan = self.layer_plan(idx)?;
                let other = plan
                    .updates
                    .iter()
                    .find_map(|(i, map)| (*i == idx).then_some(map))
                    .or_else(|| self.level_map(idx))
                    .ok_or_else(|| invalid("Sublevel not found"))?;
                let mut candidate = self.doc.current().clone();
                candidate.compose_sublevel(
                    &title,
                    source,
                    other,
                    offset,
                    self.inspector.registry(),
                )?;
                plan.updates.push((level, candidate));
                self.commit_layers(plan)?;
                self.layer_tools.filters.entry(level).or_default().active = title;
                return Ok("Sublevel objects and hierarchy synced. Undo as one edit");
            }
            _ => {}
        }
        let mut next_name = active.clone();
        self.doc.transaction("Edit data layer", |m| {
            let layers = &mut m.scene.layers;
            match verb {
                "layer-new" => {
                    if layers.contains_key(&name) {
                        return Err(invalid("Layer already exists"));
                    }
                    layers.insert(name.clone(), DataLayer::new(selected));
                    next_name = name;
                }
                "layer-drop" => {
                    layers
                        .remove(&active)
                        .ok_or_else(|| invalid("Select a layer"))?;
                }
                "layer-add" | "layer-remove" => {
                    let layer = layers
                        .get_mut(&active)
                        .ok_or_else(|| invalid("Select a layer"))?;
                    if !layer.source.is_empty() {
                        return Err(invalid("Detach sublevel first"));
                    }
                    if selected.is_empty() {
                        return Err(invalid("Select an object"));
                    }
                    for id in selected {
                        if verb == "layer-add" {
                            layer.members.insert(id);
                        } else {
                            layer.members.remove(&id);
                        }
                    }
                }
                "layer-detach" => {
                    let layer = layers
                        .get_mut(&active)
                        .ok_or_else(|| invalid("Select a sublevel"))?;
                    *layer = DataLayer::new(layer.members.iter().copied());
                }
                _ => return Err(invalid("Unknown layer action")),
            }
            m.to_scene()?;
            Ok::<_, io::Error>(())
        })?;
        filter.active = next_name;
        Ok("Data layer updated, Removing the layer keeps its objects")
    }
}
