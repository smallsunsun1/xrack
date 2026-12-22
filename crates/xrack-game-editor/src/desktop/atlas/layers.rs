//! The brush belongs to the local UI. Only authored layers enter scene
//! history. A form cannot replace artwork from another level or revision.
use super::{AtlasForm, Editor, Strip, Studio, board, ensure_grid, grid, invalid, io, slice};
use xrack_game::atlas::TileLayer;

fn select(ui: &mut Studio, level: usize, name: &str, frame: i64, bits: i64) {
    ui.set_art_target(name.into());
    ui.set_art_level(level as i64);
    ui.set_art_frame(frame);
    ui.set_art_bits(bits);
    ui.set_art_erase(false);
    ui.set_tile_passability(false);
}

pub(super) fn turn(bits: i64) -> i64 {
    // Tile transforms swap axes before flipping. Compose the inverse UV
    // map with one clockwise display rotation, including reflected brushes.
    if bits & 4 == 0 { bits ^ 6 } else { bits ^ 5 }
}
impl Editor {
    pub(in crate::desktop) fn sync_art_selection(&self, ui: &mut Studio) {
        let layers = &self.doc.current().scene.tile_layers;
        ui.set_art_count(layers.len() as i64);
        let name = ui.get_art_target();
        if name.is_empty() {
            ui.set_art_readonly(false);
            return;
        }
        let Some(layer) = layers
            .iter()
            .find(|l| l.id() == name)
            .filter(|_| ui.get_art_level() == self.levels.index as i64)
        else {
            select(ui, self.levels.index, "", 0, 0);
            ui.set_art_readonly(false);
            return;
        };
        ui.set_art_readonly(layer.locked || !layer.visible);
        if ui.get_art_frame() < 0
            || ui.get_art_frame() >= i64::from(layer.grid.count().unwrap_or(0))
        {
            ui.set_art_frame(0);
        }
    }

    pub(super) fn art_brush(&self, ui: &mut Studio, verb: &str) -> io::Result<bool> {
        if ui.get_atlas_open() {
            return Err(invalid("Close the atlas before painting"));
        }
        let name = ui.get_art_target();
        let layers = &self.doc.current().scene.tile_layers;
        if verb == "atlas-cycle" {
            let next = if name.is_empty() {
                0
            } else {
                layers
                    .iter()
                    .position(|l| l.id() == name)
                    .ok_or_else(|| invalid("Layer changed"))?
                    + 1
            };
            select(
                ui,
                self.levels.index,
                layers.get(next).map_or("", TileLayer::id),
                0,
                0,
            );
            self.sync_art_selection(ui);
            return Ok(false);
        }
        let layer = layers
            .iter()
            .find(|l| l.id() == name)
            .ok_or_else(|| invalid("Select an art layer"))?;
        let count = i64::from(layer.grid.count()?).min(4096);
        let bits = ui.get_art_bits();
        match verb {
            "atlas-next-tile" => ui.set_art_frame((ui.get_art_frame() + 1).rem_euclid(count)),
            "atlas-prev-tile" => ui.set_art_frame((ui.get_art_frame() - 1).rem_euclid(count)),
            "atlas-rotate-tile" => ui.set_art_bits(turn(bits)),
            "atlas-flip-tile" => ui.set_art_bits(bits ^ if bits & 4 == 0 { 1 } else { 2 }),
            "atlas-erase-tile" => ui.set_art_erase(!ui.get_art_erase()),
            _ => return Err(invalid("Unknown tile layer tool")),
        }
        if verb != "atlas-erase-tile" {
            ui.set_art_erase(false);
        }
        Ok(false)
    }

    pub(super) fn art_form(&mut self, ui: &mut Studio, index: Option<usize>) -> io::Result<()> {
        let mut f = self.atlas_form(ui, false)?;
        let layers = &self.doc.current().scene.tile_layers;
        f.art = true;
        f.version = self.doc.cursor() as i64;
        f.layer_count = layers.len() as i64;
        f.opacity = 100;
        f.shown = true;
        f.assigned = index.is_some();
        f.mask = -1;
        f.first = 0;
        f.frames = 1;
        f.ticks = 1;
        if let Some(i) = index {
            let layer = layers
                .get(i)
                .ok_or_else(|| invalid("Select an art layer"))?;
            let key = layer.image.clone();
            f.original = layer.id().into();
            f.slot = i as i64;
            f.order = f.slot + 1;
            f.above = layer.above();
            f.shown = layer.visible;
            f.locked = layer.locked;
            f.opacity = layer.opacity.into();
            f.bits = 0;
            let first = if ui.get_art_target() == layer.id() {
                f.bits = ui.get_art_bits();
                ui.get_art_frame().try_into().unwrap_or_default()
            } else {
                0
            };
            slice(
                &mut f,
                layer.grid,
                Strip {
                    first,
                    ..Default::default()
                },
            );
            self.atlas_image(&mut f, &key)?;
            ui.set_art_name(f.original.clone());
        } else {
            f.slot = -1;
            f.order = layers.len() as i64 + 1;
            let next = (1..=layers.len() + 1)
                .map(|i| format!("Art-{i}"))
                .find(|name| layers.iter().all(|l| l.id() != name))
                .ok_or_else(|| invalid("Choose a layer name"))?;
            ui.set_art_name(next);
        }
        ui.set_atlas_form(f);
        ui.set_atlas_open(true);
        Ok(())
    }

    pub(super) fn apply_art(
        &mut self,
        ui: &mut Studio,
        f: &AtlasForm,
        remove: bool,
    ) -> io::Result<bool> {
        if f.version != self.doc.cursor() as i64 || f.level != self.levels.index as i64 {
            return Err(invalid("Layer changed. Reopen the atlas"));
        }
        let name = ui.get_art_name().trim().to_string();
        let changed = self.doc.transaction("Edit tile layer", |map| {
            ensure_grid(map)?;
            let size = map
                .scene
                .terrain
                .as_ref()
                .ok_or_else(|| invalid("Missing terrain"))?
                .size();
            let layers = &mut map.scene.tile_layers;
            let prior = if f.assigned {
                let i = usize::try_from(f.slot).map_err(|_| invalid("Select a layer"))?;
                if layers.get(i).is_none_or(|l| l.id() != f.original) {
                    return Err(invalid("Layer changed"));
                }
                if layers[i].locked
                    && (remove
                        || f.locked
                            && (layers[i].id() != name
                                || layers[i].image != f.key
                                || layers[i].grid != grid(f)?))
                {
                    return Err(invalid("Unlock the layer before editing its content"));
                }
                Some(layers.remove(i))
            } else {
                None
            };
            if !remove {
                let grid = grid(f)?;
                if !(0..i64::from(grid.count()?).min(4096)).contains(&f.first)
                    || !(0..8).contains(&f.bits)
                {
                    return Err(invalid("Invalid layer brush"));
                }
                let mut layer = match prior {
                    Some(mut old) => {
                        old.rename(name.clone())?;
                        old.grid = grid;
                        old.image = f.key.clone();
                        old
                    }
                    None => TileLayer::new(name.clone(), f.key.clone(), grid, size)?,
                };
                layer.set_above(f.above);
                layer.locked = f.locked;
                layer.visible = f.shown;
                layer.opacity = f
                    .opacity
                    .try_into()
                    .map_err(|_| invalid("Invalid layer opacity"))?;
                let order = usize::try_from(f.order)
                    .ok()
                    .and_then(|n| n.checked_sub(1))
                    .filter(|i| *i <= layers.len())
                    .ok_or_else(|| invalid("Invalid layer order"))?;
                layers.insert(order, layer);
            } else if prior.is_none() {
                return Err(invalid("No layer selected"));
            }
            board::validate(map, &self.images)?;
            map.to_scene()?;
            Ok::<_, io::Error>(())
        })?;
        if remove {
            select(ui, self.levels.index, "", 0, 0);
        } else {
            select(ui, self.levels.index, &name, f.first, f.bits);
        }
        ui.set_atlas_open(false);
        ui.set_atlas_form(Default::default());
        if changed {
            self.set_terrain(ui)?;
        }
        self.sync_art_selection(ui);
        Ok(changed)
    }
}
