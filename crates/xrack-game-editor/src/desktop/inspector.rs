//! Build inspector rows from the same checked schema that loads the scene.
use super::invalid;
use crate::studio_ui::{InspectorField, Studio};
use std::io;
use xrack_ecs::{FieldEdit, FieldKind, Inspection, Property, Registry};
use xrack_game::map::WorldMap;

const ROWS: usize = 3;
pub struct Inspector {
    profile: super::GameProfile,
    rows: xrack_runtime::VecModel<InspectorField>,
    names: Vec<String>,
    selected: usize,
    page: usize,
    pages: usize,
    assets: Vec<String>,
    textures: Vec<String>,
    sounds: Vec<String>,
}
fn label(path: &str, p: &Property) -> String {
    if p.kind == FieldKind::Length {
        return p.label.into();
    }
    if let Some((_, after)) = path.rsplit_once('[')
        && let Some((i, _)) = after.split_once(']')
        && let Ok(n) = i.parse::<usize>()
    {
        if p.label == "RGB" && n < 3 {
            return ["Red R", "Green G", "Blue B"][n].into();
        }
        return format!("{}·{}", n + 1, p.label);
    }
    p.label.into()
}
impl Inspector {
    pub fn new(profile: super::GameProfile) -> io::Result<Self> {
        let mut names: Vec<String> = profile.names().map(String::from).collect();
        if names.is_empty() {
            return Err(invalid("Unregistered component"));
        }
        names.sort_by_key(|s| match s.as_str() {
            "Motion" => 0,
            "Appearance" => 1,
            "Collider" => 2,
            "Patrol" => 3,
            "Behavior" => 4,
            super::logic::NAME | "JointLink" => 7,
            "ParticleEffect" | "Retarget" | "ControlRig" | "ClipEdits" | "BlendSpace"
            | "StateBlends" => 6,
            "Visual" => 8,
            "DecisionGraph" | "MotionGraph" | "EffectChain" | "StatSheet" => 6,
            _ => 5,
        });
        Ok(Self {
            profile,
            rows: xrack_runtime::VecModel::from(Vec::new()),
            names,
            selected: 0,
            page: 0,
            pages: 1,
            assets: vec![String::new()],
            textures: vec![String::new()],
            sounds: vec![String::new()],
        })
    }
    pub fn assets(&mut self, keys: impl Iterator<Item = String>) {
        self.assets.truncate(1);
        self.assets.extend(keys);
    }
    pub fn images(&mut self, keys: impl Iterator<Item = String>) {
        self.textures.truncate(1);
        self.textures.extend(keys)
    }
    pub fn sounds(&mut self, bank: &crate::assets::Sounds) -> io::Result<()> {
        self.profile.bind_sounds(bank)?;
        self.sounds.truncate(1);
        self.sounds.extend(bank.keys().cloned());
        Ok(())
    }
    fn choices(&self, name: &str) -> &[String] {
        if matches!(name, "MaterialGraph" | "Flipbook") {
            &self.textures
        } else if name == "SoundSource" {
            &self.sounds
        } else {
            &self.assets
        }
    }
    pub fn validate(&self, map: &WorldMap) -> io::Result<()> {
        super::materials::validate(map)?;
        super::workbench::effects::validate(map)?;
        for p in &map.objects {
            super::workbench::blend::validate_states(map, p.id)?;
        }
        map.validate_assets(&self.profile, |key| {
            self.assets
                .iter()
                .chain(&self.textures)
                .chain(&self.sounds)
                .any(|k| k == key)
        })
    }
    pub fn profile(&self) -> &super::GameProfile {
        &self.profile
    }
    pub(super) fn configure_play(
        &mut self,
        catalog: &xrack_game::scenes::SceneCatalog,
        ui: &crate::interface::ProjectInterface,
    ) {
        self.profile.configure_play(catalog, ui);
    }
    pub fn registry(&self) -> &Registry {
        &self.profile
    }
    pub fn select_component(&mut self, name: &str) -> io::Result<()> {
        let index = self
            .names
            .iter()
            .position(|s| s == name)
            .ok_or_else(|| invalid("Missing component"))?;
        self.choose(index)
    }
    pub fn choose(&mut self, n: usize) -> io::Result<()> {
        if n >= self.names.len() {
            return Err(invalid("Unregistered component"));
        }
        self.selected = n;
        self.page = 0;
        Ok(())
    }
    pub fn catalog(&self, ui: &mut Studio, map: &WorldMap, id: Option<u32>, offset: &mut usize) {
        let matches = self.profile.search(&ui.get_filter_text());
        let mut results: Vec<_> = self
            .names
            .iter()
            .enumerate()
            .filter(|(_, n)| matches.contains(&n.as_str()))
            .collect();
        let query = ui.get_filter_text();
        results.sort_by_key(|(_, name)| !name.eq_ignore_ascii_case(query.trim()));
        ui.set_empty_results(results.is_empty());
        let pages = results.len().div_ceil(7).max(1);
        *offset = (*offset).min(pages - 1);
        ui.set_result_page(format!("{}/{}", *offset + 1, pages));
        ui.set_results(
            results
                .into_iter()
                .skip(*offset * 7)
                .take(7)
                .enumerate()
                .map(|(slot, (index, name))| {
                    let attached = id
                        .and_then(|id| map.scene.components(id))
                        .is_some_and(|data| data.contains_key(name));
                    crate::studio_ui::Entry {
                        key: index as i64,
                        slot: slot as i64,
                        label: format!("{}  {name}", if attached { "◆" } else { "＋" }),
                        chosen: self.name() == name,
                    }
                })
                .collect(),
        );
    }
    pub fn turn(&mut self, direction: i32) {
        self.selected = (self.selected as i64 + i64::from(direction))
            .rem_euclid(self.names.len() as i64) as usize;
        self.page = 0;
    }
    pub fn turn_page(&mut self, direction: i32) {
        self.page =
            (self.page as i64 + i64::from(direction)).rem_euclid(self.pages as i64) as usize;
    }
    pub fn select_page(&mut self, page: usize) {
        self.page = page;
    }
    pub fn page(&self) -> usize {
        self.page
    }
    pub fn attached(&self, map: &WorldMap, id: u32) -> Vec<crate::studio_ui::Entry> {
        let Some(fields) = map.scene.components(id) else {
            return Vec::new();
        };
        self.names
            .iter()
            .enumerate()
            .filter(|(_, n)| fields.contains_key(*n))
            .enumerate()
            .map(|(slot, (key, n))| crate::studio_ui::Entry {
                slot: slot as i64,
                key: key as i64,
                label: n.clone(),
                chosen: n == self.name(),
            })
            .collect()
    }
    pub fn name(&self) -> &str {
        &self.names[self.selected]
    }
    pub fn field(&self, index: usize) -> io::Result<String> {
        self.rows
            .snapshot()
            .into_iter()
            .find(|f| f.index == index as i64)
            .map(|f| f.key)
            .ok_or_else(|| invalid("Invalid field"))
    }
    pub fn mixed_choice(&self, key: &str) -> bool {
        self.rows
            .snapshot()
            .iter()
            .any(|row| row.key == key && row.toggle && row.mixed && !row.locked)
    }

    #[cfg(not(feature = "studio_live"))]
    pub fn bind(&self, ui: &mut Studio) {
        ui.bind_model_fields(self.rows.clone());
    }
    fn inherited(&self, map: &WorldMap, id: u32) -> io::Result<Inspection> {
        let source = map.scene.resolved_defaults(id);
        let defaults = source.as_ref().and_then(|d| d.get(self.name()));
        self.profile
            .inspect_fields(self.name(), defaults, None)
            .map_err(io::Error::other)
    }
    pub fn reset(&self, map: &mut WorldMap, id: u32, path: &str) -> io::Result<()> {
        let inherited = self.inherited(map, id)?;
        let value = inherited
            .stored
            .get(path)
            .ok_or_else(|| invalid("No inherited value"))?;
        self.update(map, id, self.name(), Some(FieldEdit::Set(path, value)))
    }
    pub fn candidates(
        &self,
        ui: &mut Studio,
        map: &WorldMap,
        id: u32,
        index: usize,
    ) -> io::Result<()> {
        let name = self.name();
        let path = self.field(index)?;
        let data = map.scene.components(id).and_then(|c| c.get(name));
        let inspection = self
            .profile
            .inspect_fields(name, data, None)
            .map_err(io::Error::other)?;
        let (_, p, _) = inspection
            .iter()
            .find(|(key, _, _)| *key == path)
            .ok_or_else(|| invalid("Field switched"))?;
        let options: Vec<(String, String)> = match p.kind {
            FieldKind::Asset => self
                .choices(name)
                .iter()
                .map(|k| {
                    (
                        k.clone(),
                        if k.is_empty() {
                            if matches!(name, "MaterialGraph" | "Flipbook") {
                                "No texture".to_owned()
                            } else {
                                "Default mesh".to_owned()
                            }
                        } else {
                            k.clone()
                        },
                    )
                })
                .collect(),
            FieldKind::Choice(choices) => choices
                .iter()
                .map(|v| (v.key.to_owned(), v.label.to_owned()))
                .collect(),
            FieldKind::Entity => std::iter::once(("0".to_owned(), "None selected".to_owned()))
                .chain(
                    map.objects
                        .iter()
                        .filter(|o| o.id != id)
                        .map(|o| (o.id.to_string(), format!("#{} {}", o.id, o.kind))),
                )
                .collect(),
            _ => return Err(invalid("Field has no selector")),
        };
        ui.set_candidates(
            options
                .into_iter()
                .enumerate()
                .map(|(i, (value, label))| crate::studio_ui::PickValue {
                    key: i as i64,
                    parent: -1,
                    object: i64::from(id),
                    name: name.into(),
                    path: path.clone(),
                    value,
                    label,
                })
                .collect(),
        );
        Ok(())
    }
    pub fn show(
        &mut self,
        ui: &mut Studio,
        map: &WorldMap,
        id: Option<u32>,
        targets: &[u32],
        session: Option<&super::play::Session>,
    ) {
        let name = &self.names[self.selected];
        let fields = id
            .and_then(|id| map.scene.components(id))
            .and_then(|d| d.get(name));
        ui.set_component_name(format!(
            "{}  {}/{}",
            name,
            self.selected + 1,
            self.names.len()
        ));
        ui.set_attached(fields.is_some());
        let mut rows = Vec::new();
        self.pages = 1;
        if let Some(id) = id {
            let live = session.filter(|s| s.live);
            let inspection = live.and_then(|s| s.inspect(id, name));
            let present = inspection.is_some();
            let inspection =
                inspection.map_or_else(|| self.profile.inspect_fields(name, fields, None), Ok);
            match inspection {
                Err(e) => ui.set_inspector(e.to_string()),
                Ok(result) => {
                    let defaults = map.scene.resolved_defaults(id);
                    let prefab = map
                        .scene
                        .parent(id)
                        .and_then(|group| map.scene.prefabs().get(group.prefab()))
                        .filter(|_| defaults.as_ref().is_some_and(|c| c.contains_key(name)));
                    let base = self
                        .profile
                        .inspect_fields(
                            name,
                            defaults.as_ref().and_then(|data| data.get(name)),
                            None,
                        )
                        .ok();
                    let graph_scope = if fields.is_some()
                        && matches!(
                            (ui.get_panel(), name.as_str()),
                            (5, "DecisionGraph") | (6, "MotionGraph") | (9, "MaterialGraph")
                        ) {
                        ui.get_graph_scope()
                    } else {
                        String::new()
                    };
                    // Graph positions can change after grouping or import.
                    // Use the same stable IDs shown on the canvas.
                    let graph_label = if graph_scope.is_empty() {
                        None
                    } else {
                        let field = |key: &str| result.stored.get(&format!("{graph_scope}{key}"));
                        field("id")
                            .map(|id| format!("#{id}"))
                            .or_else(|| Some(format!("#{} → #{}", field("from")?, field("to")?)))
                    };
                    let filter = ui.get_field_query().trim().to_lowercase();
                    let changed_only = session.is_none() && ui.get_modified_only();
                    if graph_scope.is_empty() && filter.is_empty() && !changed_only {
                        self.pages = result.values.len().div_ceil(ROWS).max(1);
                    }
                    self.page = self.page.min(self.pages - 1);
                    let first = self.page * ROWS;
                    ui.set_inspector(format!(
                        "#{}   {}{}",
                        id,
                        if live.is_some() {
                            if present { "Runtime" } else { "Detached" }
                        } else if fields.is_some() {
                            "Attached"
                        } else {
                            "Default value · Edit to attach"
                        },
                        if self.pages == 1 {
                            String::new()
                        } else {
                            format!("   {}/{}", self.page + 1, self.pages)
                        }
                    ));
                    for (i, (key, p, value)) in result
                        .iter()
                        .enumerate()
                        .skip(if filter.is_empty() { first } else { 0 })
                    {
                        if !graph_scope.is_empty()
                            && (!key.starts_with(&graph_scope)
                                || key.ends_with(".id")
                                || key.ends_with(".from")
                                || key.ends_with(".to"))
                        {
                            continue;
                        }
                        if !filter.is_empty()
                            && !key.to_lowercase().contains(&filter)
                            && !p.label.to_lowercase().contains(&filter)
                        {
                            continue;
                        }
                        let choice = match p.kind {
                            FieldKind::Entity => value
                                .parse::<u32>()
                                .ok()
                                .and_then(|key| map.objects.iter().find(|p| p.id == key))
                                .map_or_else(
                                    || {
                                        if value == "0" {
                                            "None selected".into()
                                        } else {
                                            format!("Missing #{value}")
                                        }
                                    },
                                    |p| format!("#{} {}", p.id, p.kind),
                                ),
                            FieldKind::Choice(options) => options
                                .iter()
                                .find(|v| v.key == value)
                                .map_or(value, |v| v.label)
                                .to_owned(),
                            FieldKind::Asset if value.is_empty() => {
                                if matches!(name.as_str(), "MaterialGraph" | "Flipbook") {
                                    "No texture".into()
                                } else {
                                    "Default mesh".into()
                                }
                            }
                            FieldKind::Asset if !self.choices(name).iter().any(|k| k == value) => {
                                format!("Missing · {value}")
                            }
                            FieldKind::Asset => value.chars().take(13).collect(),
                            _ => String::new(),
                        };
                        rows.push(InspectorField {
                            slot: rows.len() as i64,
                            index: i as i64,
                            label: graph_label.as_ref().map_or_else(
                                || label(key, p),
                                |prefix| {
                                    format!(
                                        "{prefix} · {}",
                                        label(key.strip_prefix(&graph_scope).unwrap_or(key), p)
                                    )
                                },
                            ),
                            key: key.to_owned(),
                            value: value.to_owned(),
                            number: matches!(p.kind, FieldKind::Number | FieldKind::Length),
                            toggle: matches!(p.kind, FieldKind::Toggle | FieldKind::Optional)
                                || !choice.is_empty(),
                            choice,
                            locked: super::nodes::locked(name, key)
                                || p.read_only
                                || live.is_some_and(|s| !present || !s.editable(id, name, key)),
                            object: id.into(),
                            component_name: name.clone(),
                            inherited: base
                                .as_ref()
                                .and_then(|b| b.stored.get(key))
                                .map(|text| text.chars().take(80).collect())
                                .unwrap_or_default(),
                            prefab: prefab.map(|p| p.name.clone()).unwrap_or_default(),
                            mixed: false,
                            modified: !p.read_only
                                && !super::nodes::locked(name, key)
                                && live.is_none()
                                && base
                                    .as_ref()
                                    .and_then(|b| b.stored.get(key))
                                    .is_some_and(|v| v != value),
                        });
                    }
                }
            }
        } else {
            ui.set_inspector("Select an object first".into());
        }
        // Compare one object at a time. Keep the primary value for relative
        // edits, and use each target's own prefab when detecting overrides.
        if session.is_none()
            && let Some(primary) = id
        {
            for &target in targets.iter().filter(|&&key| key != primary) {
                let values = map.scene.components(target).and_then(|m| m.get(name));
                let other = self.profile.inspect_fields(name, values, None).ok();
                let base = self.inherited(map, target).ok();
                for field in &mut rows {
                    let Some(value) = other.as_ref().and_then(|d| d.stored.get(&field.key)) else {
                        field.mixed = true;
                        field.locked = true;
                        continue;
                    };
                    field.mixed |= value != &field.value;
                    if !field.locked
                        && let Some(default) = base.as_ref().and_then(|d| d.stored.get(&field.key))
                    {
                        field.modified |= value != default;
                    }
                }
            }
            if ui.get_modified_only() {
                rows.retain(|row| row.modified);
                for (slot, row) in rows.iter_mut().enumerate() {
                    row.slot = slot as i64;
                }
            }
        }
        ui.set_has_pages(self.pages > 1);
        ui.set_patrol(name == "Patrol");
        ui.set_field_page(self.page as i64);
        // Preserve sibling row identity and active drafts on individual edits.
        while self.rows.len() > rows.len() {
            self.rows.remove(self.rows.len() - 1);
        }
        for (i, row) in rows.into_iter().enumerate() {
            if self.rows.row(i).as_ref() == Some(&row) {
                continue;
            }
            if i < self.rows.len() {
                self.rows.remove(i);
            }
            self.rows.insert(i, row);
        }
        #[cfg(feature = "studio_live")]
        if ui.get_fields() != self.rows.snapshot() {
            ui.set_fields(self.rows.snapshot());
        }
    }
    pub fn edit_many(
        &self,
        map: &mut WorldMap,
        id: u32,
        name: &str,
        edits: &[FieldEdit<'_>],
    ) -> io::Result<()> {
        let mut data = map.scene.components(id).cloned().unwrap_or_default();
        self.profile
            .attach_data(&mut data, name)
            .map_err(io::Error::other)?;
        let inspection = self
            .profile
            .edit_fields(name, data.get(name), edits)
            .map_err(io::Error::other)?;
        xrack_game::campaign::overrides::edit(&mut data, name, inspection.stored)?;
        map.set_components(id, data)
    }
    pub fn update(
        &self,
        map: &mut WorldMap,
        id: u32,
        name: &str,
        edit: Option<FieldEdit<'_>>,
    ) -> io::Result<()> {
        let mut data = map.scene.components(id).cloned().unwrap_or_default();
        self.profile
            .attach_data(&mut data, name)
            .map_err(io::Error::other)?;
        if name == xrack_game::scene::TRANSFORM && map.transform3d(id)?.is_none() {
            super::spatial::promote(map, &[id])?;
            data = map.scene.components(id).cloned().unwrap_or_default();
        }
        let fields = data.get(name);
        let inspect = |edit| self.profile.inspect_fields(name, fields, edit);
        let details = if edit.is_some() {
            Some(inspect(None).map_err(io::Error::other)?)
        } else {
            None
        };
        let property = |key: &str| details.as_ref()?.iter().find(|(path, _, _)| *path == key);
        let reference;
        let edit = if let Some(FieldEdit::Adjust(key, dir)) = edit
            && let Some((_, p, old)) = property(key)
            && p.kind == FieldKind::Entity
        {
            let keys: Vec<_> = std::iter::once(0)
                .chain(map.objects.iter().map(|o| o.id).filter(|&k| k != id))
                .collect();
            let next = keys
                .iter()
                .position(|key| key.to_string() == old)
                .map_or(0, |i| {
                    (i as i64 + i64::from(dir)).rem_euclid(keys.len() as i64) as usize
                });
            reference = keys[next].to_string();
            Some(FieldEdit::Set(key, &reference))
        } else if let Some(FieldEdit::Adjust(key, dir)) = edit
            && let Some((_, p, old)) = property(key)
            && p.kind == FieldKind::Asset
        {
            let assets = self.choices(name);
            if assets.len() == 1 && old.is_empty() {
                return Err(invalid("First use --asset Import model"));
            }
            let next = assets.iter().position(|k| k == old).map_or(0, |i| {
                (i as i64 + i64::from(dir)).rem_euclid(assets.len() as i64) as usize
            });
            Some(FieldEdit::Set(key, &assets[next]))
        } else {
            edit
        };
        if let Some(FieldEdit::Set(key, value)) = edit
            && let Some((_, p, _)) = property(key)
            && p.kind == FieldKind::Asset
            && !self.choices(name).iter().any(|k| k == value)
        {
            return Err(invalid("Model not imported"));
        }
        let result = inspect(edit).map_err(|e| {
            if let Some(FieldEdit::Set(key, _) | FieldEdit::Adjust(key, _)) = edit
                && let Some((path, p, _)) = property(key)
            {
                return io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!(
                        "{name}.{path} Requires {}, Range {} to {}",
                        p.ty,
                        p.min.unwrap_or("Any"),
                        p.max.unwrap_or("Any")
                    ),
                );
            }
            io::Error::other(e)
        })?;
        xrack_game::campaign::overrides::edit(&mut data, name, result.stored)?;
        map.set_components(id, data)?;
        super::nodes::validate(map, id, name)
    }
    pub fn toggle(&self, map: &mut WorldMap, id: u32) -> io::Result<()> {
        let mut data = map.scene.components(id).cloned().unwrap_or_default();
        if self
            .profile
            .detach_data(&mut data, self.name())
            .map_err(|_| invalid("Required by other components. Remove dependents first"))?
        {
            map.set_components(id, data)
        } else {
            self.update(map, id, self.name(), None)
        }
    }
}
