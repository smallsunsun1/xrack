//! Place content using the same camera and terrain as the active viewport.
use super::{Editor, Studio, WorldMap, dimensions, invalid, project};
use std::io;

// Leave the existing contiguous model, placement and local prefab slots
// untouched. Every drop and reference also checks its logical image key.
const FIRST_IMAGE: usize = 1 << 20;
const FIRST_SOUND: usize = 1 << 21;

type Counts = std::collections::BTreeMap<String, (usize, usize)>;
#[derive(Default)]
pub(super) struct UsageIndex {
    revisions: Vec<u64>,
    counts: std::rc::Rc<Counts>,
}
impl Editor {
    pub(super) fn image_slot(&self, key: usize) -> Option<&String> {
        if key >= FIRST_SOUND {
            return None;
        }
        self.images.keys().nth(key.checked_sub(FIRST_IMAGE)?)
    }
    pub(super) fn sound_slot(&self, key: usize) -> Option<&String> {
        self.sounds.keys().nth(key.checked_sub(FIRST_SOUND)?)
    }
    pub(super) fn content_slot(&self, name: &str) -> Option<usize> {
        self.palette
            .iter()
            .position(|k| k == name)
            .or_else(|| {
                self.images
                    .keys()
                    .position(|k| k == name)
                    .map(|i| i + FIRST_IMAGE)
            })
            .or_else(|| {
                self.sounds
                    .keys()
                    .position(|k| k == name)
                    .map(|i| i + FIRST_SOUND)
            })
    }
    fn content_name(&self, key: usize) -> Option<&String> {
        self.palette
            .get(key)
            .or_else(|| self.image_slot(key))
            .or_else(|| self.sound_slot(key))
    }
    fn catalog_counts(&self) -> io::Result<std::rc::Rc<Counts>> {
        let revisions = std::iter::once(self.doc.cursor())
            .chain(self.levels.parked.values().map(|p| p.doc.cursor()))
            .collect::<Vec<_>>();
        {
            let index = self.usage_index.borrow();
            if revisions == index.revisions {
                return Ok(index.counts.clone());
            }
        }
        let mut results = std::collections::BTreeMap::new();
        for (_, map) in self.documents() {
            for (name, count) in map.asset_usage(self.inspector.registry(), ("Visual", "model"))? {
                let row = results.entry(name).or_insert((0, 0));
                row.0 += count;
                row.1 += 1;
            }
        }
        let counts = std::rc::Rc::new(results);
        self.usage_index.replace(UsageIndex {
            revisions,
            counts: counts.clone(),
        });
        Ok(counts)
    }
    pub(super) fn draw_content(&self, ui: &mut Studio, map: &WorldMap) {
        let shelf = if ui.get_tabbed() {
            (ui.get_tiled_float() && ui.get_tile_content().shown)
                || ui.get_float_active() == 1
                || ui.get_left_active() == 1
                || ui.get_right_active() == 1
                || ui.get_lower_left() == 1
                || ui.get_lower_right() == 1
        } else {
            ui.get_shelf()
        };
        if self.session.is_some() || (!ui.get_drawer() && !shelf && !ui.get_library_window()) {
            return;
        }
        let filter = ui.get_content_filter();
        let query = ui.get_content_search().trim().to_lowercase();
        let mut cards = Vec::new();
        let usage = if ui.get_batch_mode() && ui.get_drawer() {
            match self.catalog_counts() {
                Ok(counts) => Some(counts),
                Err(e) => {
                    ui.set_batch_unused(false);
                    ui.set_notice(format!("Reference count unavailable · {e}"));
                    None
                }
            }
        } else {
            None
        };
        ui.set_unused_count(usage.as_ref().map_or(0, |rows| {
            self.assets
                .keys()
                .filter(|k| !rows.contains_key(*k))
                .count() as i64
        }));
        for (key, name) in self
            .palette
            .iter()
            .chain(map.scene.prefabs().iter().map(|p| &p.name))
            .enumerate()
        {
            let kind = if key >= self.palette.len() {
                3
            } else if self.assets.contains_key(name) {
                1
            } else {
                2
            };
            let favorite = self.is_starred(kind, name);
            if ui.get_batch_unused()
                && usage
                    .as_ref()
                    .is_some_and(|u| kind != 1 || u.contains_key(name))
            {
                continue;
            }
            if (filter == 4 && !favorite)
                || (filter != 4 && filter != 0 && kind != filter)
                || !name.to_lowercase().contains(&query)
            {
                continue;
            }
            let mesh = self.assets.get(name).cloned().unwrap_or_default();
            let bounds = mesh.bounds();
            let size = bounds.size();
            let k = if bounds.valid() {
                2.4 / size.x.max(size.y).max(size.z).max(0.001)
            } else {
                1.
            };
            let (refs, levels) = usage
                .as_ref()
                .and_then(|rows| rows.get(name))
                .copied()
                .unwrap_or_default();
            cards.push(crate::studio_ui::ContentItem {
                key: key as i64,
                kind,
                favorite,
                marked: kind == 1 && self.marked_assets.contains(name),
                name: name.clone(),
                caption: name.clone(),
                animated: kind == 1
                    && usage.is_none()
                    && !mesh.animation_clip_selectors().snapshot().is_empty(),
                show_usage: usage.is_some(),
                refs: refs as i64,
                levels: levels as i64,
                ox: -bounds.center().x * k,
                oy: -bounds.center().y * k,
                oz: -bounds.center().z * k,
                scale: k,
                mesh,
                ..Default::default()
            });
        }
        if !ui.get_batch_mode() && matches!(filter, 0 | 4 | 5) {
            for (i, (name, texture)) in self.images.iter().enumerate() {
                let favorite = self.is_starred(5, name);
                if (filter == 4 && !favorite) || !name.to_lowercase().contains(&query) {
                    continue;
                }
                let Ok(image) = self.board.sheet(&self.images, name, Default::default()) else {
                    continue;
                };
                cards.push(crate::studio_ui::ContentItem {
                    key: (FIRST_IMAGE + i) as i64,
                    kind: 5,
                    favorite,
                    name: name.clone(),
                    caption: name.strip_suffix(".xrtex").unwrap_or(name).to_owned(),
                    thumbnail: image.pixels,
                    pixel_w: texture.width(),
                    pixel_h: texture.height(),
                    ..Default::default()
                });
            }
        }
        if !ui.get_batch_mode() && matches!(filter, 0 | 4 | 6) {
            for (i, (name, clip)) in self.sounds.iter().enumerate() {
                let favorite = self.is_starred(6, name);
                if (filter == 4 && !favorite) || !name.to_lowercase().contains(&query) {
                    continue;
                }
                cards.push(crate::studio_ui::ContentItem {
                    key: (FIRST_SOUND + i) as i64,
                    kind: 6,
                    favorite,
                    name: name.clone(),
                    caption: name.strip_suffix(".xrsound").unwrap_or(name).to_owned(),
                    duration_ms: i64::from(clip.frames().div_ceil(48)),
                    ..Default::default()
                });
            }
        }
        ui.set_batch_count(self.marked_assets.len() as i64);
        let current = ui.get_content_key();
        let selected = cards
            .iter()
            .find(|item| item.key == current)
            .or_else(|| cards.first());
        ui.set_starred(selected.is_some_and(|item| item.favorite));
        ui.set_content_key(selected.map_or(-1, |item| item.key));
        ui.set_content_title(
            selected.map_or_else(|| "No matches".into(), |item| item.name.clone()),
        );
        ui.set_content_caption(selected.map_or_else(String::new, |item| item.caption.clone()));
        let mesh = selected
            .filter(|item| item.kind == 1)
            .and_then(|item| self.assets.get(&item.name));
        let png = selected.filter(|item| item.kind == 5);
        ui.set_content_is_image(png.is_some());
        let sound = selected
            .filter(|item| item.kind == 6)
            .and_then(|item| self.sounds.get(&item.name));
        ui.set_content_is_sound(sound.is_some());
        ui.set_content_wave(self.sound_wave.borrow_mut().trace(sound));
        ui.set_content_duration(sound.map_or(0, |clip| i64::from(clip.frames().div_ceil(48))));
        ui.set_content_image(png.map(|c| c.thumbnail.clone()).unwrap_or_default());
        ui.set_content_is_mesh(mesh.is_some());
        ui.set_use_count(
            selected.map_or(0, |row| self.users_of(map, row.key as usize).len() as i64),
        );
        if let Some(asset) = mesh {
            let bounds = asset.bounds();
            let size = bounds.size();
            let k = if bounds.valid() {
                2.6 / size.x.max(size.y).max(size.z).max(0.001)
            } else {
                1.
            };
            ui.set_content_scale(k);
            ui.set_content_x(-bounds.center().x * k);
            ui.set_content_y(-bounds.center().y * k);
            ui.set_content_z(-bounds.center().z * k);
            ui.set_content_model(asset.clone());
        } else {
            ui.set_content_model(Default::default());
        }
        if ui.get_content_items() != cards {
            ui.set_content_items(cards);
        }
    }
    pub(super) fn batch_content(
        &mut self,
        ui: &mut Studio,
        verb: &str,
        key: i64,
    ) -> io::Result<&'static str> {
        if self.session.is_some() || self.peer.is_some() || !ui.get_drawer() {
            return Err(invalid("Use the local content browser"));
        }
        let cards = ui.get_content_items();
        match verb {
            "batch-clear" => {
                self.marked_assets.clear();
                return Ok("Model selection cleared");
            }
            "batch-all" | "batch-mark" => {
                let names = cards
                    .iter()
                    .filter(|item| item.kind == 1 && (verb == "batch-all" || item.key == key))
                    .map(|item| item.name.clone())
                    .collect::<Vec<_>>();
                if names.is_empty() {
                    return Err(invalid("No models match filter"));
                }
                if verb == "batch-mark" && self.marked_assets.remove(&names[0]) {
                    return Ok("Selection cleared");
                }
                if self
                    .marked_assets
                    .iter()
                    .chain(&names)
                    .collect::<std::collections::BTreeSet<_>>()
                    .len()
                    > 64
                {
                    return Err(invalid("Batch limit 64 models, Narrow the filter"));
                }
                self.marked_assets.extend(names);
                return Ok("Model added · Selection persists across filters");
            }
            _ => {}
        }
        if self.marked_assets.is_empty() {
            return Err(invalid("Check models first"));
        }
        if self
            .marked_assets
            .iter()
            .any(|key| !self.assets.contains_key(key))
        {
            return Err(invalid("Selected model removed, Clear and select again"));
        }
        match verb {
            "batch-star" | "batch-unstar" => {
                let mut next = self.prefs.clone();
                for name in &self.marked_assets {
                    let key = self.star_key(1, name);
                    if verb == "batch-star" {
                        next.stars.insert(key);
                    } else {
                        next.stars.remove(&key);
                    }
                }
                self.persist(next)?;
                Ok("Favorites updated for checked models")
            }
            "batch-review" => self.batch_reimport(ui),
            "batch-place" => {
                let count = self.marked_assets.len();
                let cols = (count as f64).sqrt().ceil() as usize;
                let rows = count.div_ceil(cols);
                let map = self.doc.current();
                let size = map.extent().ok_or_else(|| invalid("Invalid dimensions"))?;
                let spatial = self
                    .preview
                    .then(|| self.scene_ground([360., 240.]))
                    .transpose()?;
                let center = if spatial.is_none() {
                    self.ground_at([360., 240.])?
                } else {
                    [0, 0]
                };
                let mut ids = Vec::new();
                self.doc.edit(|map| {
                    for (i, name) in self.marked_assets.iter().enumerate() {
                        if let Some([x, z]) = spatial {
                            let step = map.tile_size.map(|v| f64::from(v) / map.scene_units().2);
                            let x = x + ((i % cols) as f64 - (cols - 1) as f64 / 2.) * step[0];
                            let z = z + ((i / cols) as f64 - (rows - 1) as f64 / 2.) * step[1];
                            let at = super::spatial::floor(map, [x, z]);
                            ids.push(super::spatial::place(map, name, at)?);
                            continue;
                        }
                        let mut at = [0; 2];
                        for axis in 0..2 {
                            let span = [cols, rows][axis] as u32;
                            let step = map.tile_size[axis].max(1);
                            let width = (span - 1).saturating_mul(step);
                            let last = size[axis]
                                .checked_sub(1)
                                .and_then(|n| n.checked_sub(width))
                                .ok_or_else(|| invalid("Map too small. Selection will not fit"))?;
                            let start = center[axis].saturating_sub(width / 2).min(last);
                            at[axis] = start + [i % cols, i / cols][axis] as u32 * step;
                        }
                        ids.push(map.place(name, at)?);
                    }
                    self.inspector.validate(map)
                })?;
                self.selected = ids.first().copied();
                self.multiple = ids.len() > 1;
                self.selected_set = ids.into_iter().collect();
                self.brush = None;
                self.panels.mode = 0;
                ui.set_drawer(false);
                Ok("Models arranged at viewport center · Undo the entire batch")
            }
            _ => Err(invalid("Unknown batch action")),
        }
    }
    pub(super) fn users_of(&self, map: &WorldMap, key: usize) -> Vec<u32> {
        if let Some(name) = self.image_slot(key).or_else(|| self.sound_slot(key)) {
            map.objects
                .iter()
                .filter_map(|p| {
                    let data = map.scene.components(p.id)?;
                    let found = data.iter().any(|(component, fields)| {
                        fields.values().any(|v| v == name)
                            && self
                                .inspector
                                .registry()
                                .inspect_fields(component, Some(fields), None)
                                .is_ok_and(|row| {
                                    row.iter().any(|(_, prop, k)| {
                                        prop.kind == xrack_ecs::FieldKind::Asset && k == name
                                    })
                                })
                    });
                    found.then_some(p.id)
                })
                .collect()
        } else if let Some(name) = self.palette.get(key) {
            let mesh = self.assets.contains_key(name);
            map.objects
                .iter()
                .filter_map(|p| {
                    let matches = if mesh {
                        super::play::read::<super::play::Visual>(map, p.id, "Visual")
                            .as_ref()
                            .and_then(|v| v.model.key())
                            .unwrap_or(&p.kind)
                            == name
                    } else {
                        p.kind == *name
                    };
                    matches.then_some(p.id)
                })
                .collect()
        } else {
            map.scene
                .instances()
                .iter()
                .filter(|instance| instance.prefab() == key - self.palette.len())
                .filter_map(|instance| instance.members().first().copied())
                .collect()
        }
    }

    pub(super) fn level_map(&self, level: usize) -> Option<&WorldMap> {
        if level == self.levels.index {
            Some(self.doc.current())
        } else {
            Some(self.levels.parked.get(&level)?.doc.current())
        }
    }

    // Cross-level lookups use live documents (including parked, unsaved edits).
    // Prefab IDs are local to their owning document.
    pub(super) fn show_references(&self, ui: &mut Studio) -> io::Result<&'static str> {
        if self.session.is_some() || self.peer.is_some() || !ui.get_drawer() {
            return Err(invalid("Select an asset in the local content browser"));
        }
        let key = usize::try_from(ui.get_content_key()).map_err(|_| invalid("Select an asset"))?;
        let mut rows = Vec::new();
        let mut layers = 0;
        for (i, scene) in self.levels.catalog.names().iter().enumerate() {
            if i != self.levels.index && (self.palette.len()..FIRST_IMAGE).contains(&key) {
                continue;
            }
            let Some(map) = self.level_map(i) else {
                continue;
            };
            if let Some(name) = self.palette.get(key) {
                layers += map
                    .scene
                    .foliage_meshes
                    .values()
                    .filter(|v| *v == name)
                    .count();
            }
            if map
                .scene
                .tileset
                .as_ref()
                .is_some_and(|s| Some(&s.image) == self.image_slot(key))
            {
                rows.push(crate::studio_ui::Usage {
                    slot: rows.len() as i64,
                    level: i as i64,
                    scene: scene.clone(),
                    current: i == self.levels.index,
                    object: 0,
                    label: String::new(),
                });
            }
            for layer in &map.scene.tile_layers {
                if Some(&layer.image) == self.image_slot(key) {
                    rows.push(crate::studio_ui::Usage {
                        slot: rows.len() as i64,
                        level: i as i64,
                        scene: scene.clone(),
                        current: i == self.levels.index,
                        object: 0,
                        label: layer.id().into(),
                    });
                }
            }
            let ids: std::collections::BTreeSet<_> = self.users_of(map, key).into_iter().collect();
            for p in map.objects.iter().filter(|p| ids.contains(&p.id)) {
                rows.push(crate::studio_ui::Usage {
                    slot: rows.len() as i64,
                    level: i as i64,
                    scene: scene.clone(),
                    current: i == self.levels.index,
                    object: i64::from(p.id),
                    label: map.label(p.id).unwrap_or(&p.kind).to_owned(),
                });
            }
        }
        let mut inputs = Vec::new();
        if let Some(source) = self.content_name(key).and_then(|k| self.sources.source(k)) {
            for path in &source.inputs {
                inputs.push(super::Entry {
                    slot: inputs.len() as i64,
                    key: self.sources.affected(path).count() as i64,
                    chosen: source.file == *path,
                    label: path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                });
            }
        }
        ui.set_dependency_slot(-1);
        ui.set_dependents(vec![]);
        ui.set_layer_uses(layers as i64);
        ui.set_usage_rows(rows);
        ui.set_input_files(inputs);
        ui.set_viewing_references(true);
        Ok("Click a referencing object, Focus in source scene")
    }

    pub(super) fn jump_reference(
        &mut self,
        ui: &mut Studio,
        row: usize,
    ) -> io::Result<&'static str> {
        if self.session.is_some() || self.peer.is_some() || !ui.get_viewing_references() {
            return Err(invalid("Reference viewer closed"));
        }
        let rows = ui.get_usage_rows();
        let item = rows.get(row).ok_or_else(|| invalid("Invalid reference"))?;
        let level = item.level as usize;
        let id = item.object as u32;
        let key = ui.get_content_key() as usize;
        let map = self
            .level_map(level)
            .ok_or_else(|| invalid("Scene not found"))?;
        let name = self.content_name(key).or_else(|| {
            let i = key.checked_sub(self.palette.len())?;
            (level == self.levels.index)
                .then(|| map.scene.prefabs().get(i).map(|p| &p.name))
                .flatten()
        });
        if self.levels.catalog.names().get(level) != Some(&item.scene)
            || name != Some(&ui.get_content_title())
            || if id == 0 && !item.label.is_empty() {
                !map.scene
                    .tile_layers
                    .iter()
                    .any(|l| l.id() == item.label && Some(&l.image) == name)
            } else if id == 0 {
                map.scene
                    .tileset
                    .as_ref()
                    .is_none_or(|set| Some(&set.image) != name)
            } else {
                !self.users_of(map, key).contains(&id)
            }
        {
            return Err(invalid("Reference changed. Reopen the reference viewer"));
        }
        if id == 0 {
            self.switch_level(level)?;
            self.preview = false;
            self.panels.mode = 0;
            self.work.isolate = false;
            self.brush = None;
            self.placing = false;
            ui.set_art_target(item.label.clone());
            ui.set_art_level(level as i64);
            ui.set_art_frame(0);
            ui.set_art_bits(0);
            ui.set_art_erase(false);
            ui.set_tile_passability(false);
            if !item.label.is_empty() {
                ui.set_tile_edit(true);
            }
            return Ok("");
        }
        let sprite = self.image_slot(key).is_some_and(|k| {
            map.scene
                .components(id)
                .and_then(|c| c.get("Flipbook"))
                .and_then(|f| f.get("image"))
                == Some(k)
        });
        let p = map
            .objects
            .iter()
            .find(|p| p.id == id)
            .ok_or_else(|| invalid("Object not found"))?;
        let at = super::play::position(map, p);
        self.switch_level(level)?;
        self.selected = Some(id);
        self.selected_set.clear();
        self.multiple = false;
        self.work.hidden.remove(&id);
        self.work.isolate = false;
        self.properties = false;
        self.catalog = false;
        self.linking = false;
        self.brush = None;
        self.placing = false;
        self.drag = None;
        self.camera_drag = None;
        self.road_start = None;
        self.tool = 0;
        if self.sound_slot(key).is_some() {
            self.inspector.select_component("SoundSource")?;
            self.properties = true;
            self.preview = !crate::board::flat(self.doc.current());
        } else {
            self.preview = !sprite;
        }
        self.camera.focus(at);
        self.deck.center(at);
        Ok("Reference focused")
    }

    pub(super) fn locate_users(&mut self, key: usize) -> io::Result<()> {
        let ids = self.users_of(self.doc.current(), key);
        let Some(&id) = ids.first() else {
            return Err(invalid("Scene does not use asset"));
        };
        self.multiple = ids.len() > 1;
        self.selected = Some(id);
        self.selected_set.clear();
        for id in ids {
            self.work.hidden.remove(&id);
            if self.multiple {
                self.selected_set.insert(id);
            }
        }
        self.work.isolate = false;
        self.properties = false;
        self.catalog = false;
        self.linking = false;
        self.brush = None;
        Ok(())
    }
    pub(super) fn scene_ground(&self, screen: [f64; 2]) -> io::Result<[f64; 2]> {
        let map = self.doc.current();
        let mut at = self.ground_point(screen)?;
        if self.work.snap {
            for (value, tile) in at.iter_mut().zip(map.tile_size) {
                let step = f64::from(self.gizmo().step(tile)) / map.scene_units().2;
                *value = (*value / step).round() * step;
            }
        }
        if !at.iter().all(|v| v.is_finite()) {
            return Err(invalid("Invalid world position"));
        }
        let [x, z] = at;
        if !self.region().contains(map.project_position([x, 0., z])) {
            return Err(invalid("Load the target cell"));
        }
        Ok(at)
    }
    pub(super) fn ground_at(&self, b: [f64; 2]) -> io::Result<[u32; 2]> {
        let map = self.doc.current();
        let (w, h, scale) = dimensions(map);
        let mut at = if !self.preview {
            project(map, b)?
        } else {
            let [x, z] = self.ground_point(b)?;
            let px = [x * scale + w / 2., z * scale + h / 2.];
            let [x, z] = px.map(f64::round);
            if !(0.0..w).contains(&x) || !(0.0..h).contains(&z) {
                return Err(invalid("Outside map"));
            }
            [x as u32, z as u32]
        };
        if self.work.snap {
            for (value, step) in at.iter_mut().zip(map.tile_size) {
                let step = self.gizmo().step(step);
                *value = ((*value as f64 / step as f64).round() as u32).saturating_mul(step);
            }
        }
        if !self.region().contains(at) {
            return Err(invalid("Load the target cell"));
        }
        Ok(at)
    }
}

impl Editor {
    pub(super) fn source_dependents(
        &self,
        ui: &mut Studio,
        slot: usize,
    ) -> io::Result<&'static str> {
        if self.session.is_some()
            || self.peer.is_some()
            || !ui.get_viewing_references()
            || !ui.get_drawer()
        {
            return Err(invalid("Open the reference viewer"));
        }
        let title = ui.get_content_title();
        let source = self
            .sources
            .source(&title)
            .ok_or_else(|| invalid("Source file not found"))?;
        let path = source
            .inputs
            .iter()
            .nth(slot)
            .ok_or_else(|| invalid("Dependency file changed"))?;
        let mut entries = vec![];
        for model in self.sources.affected(path) {
            let Some(key) = self.content_slot(model) else {
                continue;
            };
            let count = (0..self.levels.catalog.names().len())
                .filter_map(|index| self.level_map(index))
                .map(|map| {
                    self.users_of(map, key).len()
                        + usize::from(map.scene.tileset.as_ref().is_some_and(|s| s.image == model))
                })
                .sum::<usize>();
            entries.push(crate::studio_ui::Dependent {
                slot: entries.len() as i64,
                key: key as i64,
                name: model.into(),
                count: count as i64,
                current: model == title,
            });
        }
        ui.set_dependency_slot(slot as i64);
        ui.set_dependents(entries);
        Ok("Select a model on the right to see where the scene uses it.")
    }
    pub(super) fn open_dependent(&self, ui: &mut Studio, slot: usize) -> io::Result<&'static str> {
        let list = ui.get_dependents();
        let target = list.get(slot).ok_or_else(|| invalid("Model not found"))?;
        if self.session.is_some()
            || self.peer.is_some()
            || !ui.get_viewing_references()
            || !ui.get_drawer()
            || self.content_name(target.key as usize) != Some(&target.name)
            || !(self.assets.contains_key(&target.name) || self.images.contains_key(&target.name))
        {
            return Err(invalid("Asset selection changed"));
        }
        let source = self
            .sources
            .source(&ui.get_content_title())
            .ok_or_else(|| invalid("Source model removed"))?;
        let path = source
            .inputs
            .iter()
            .nth(ui.get_dependency_slot() as usize)
            .ok_or_else(|| invalid("Dependencies changed"))?;
        if !self.sources.affected(path).any(|m| m == target.name) {
            return Err(invalid("Dependencies changed"));
        }
        ui.set_content_search(String::new());
        ui.set_content_filter(if self.images.contains_key(&target.name) {
            5
        } else {
            1
        });
        ui.set_content_key(target.key);
        self.draw_content(ui, self.doc.current());
        self.show_references(ui)
    }
}
