//! Stage the whole ordered set so paging through variants never discards edits.
use super::*;
use xrack_game::atlas::{TerrainPattern, TileVariant};

pub(in crate::desktop) struct PatternDraft {
    version: u64,
    surface: usize,
    image: String,
    rules: Vec<TerrainPattern>,
    row: usize,
    variant: usize,
}

fn rule(strip: Strip) -> TerrainPattern {
    TerrainPattern {
        variants: vec![TileVariant { strip, weight: 1 }],
        ..Default::default()
    }
}
fn sides(f: &mut AtlasForm) -> [&mut i64; 8] {
    [
        &mut f.north,
        &mut f.east,
        &mut f.south,
        &mut f.west,
        &mut f.ne,
        &mut f.se,
        &mut f.sw,
        &mut f.nw,
    ]
}
fn condition(pattern: &TerrainPattern, bit: u8) -> i64 {
    if let Some(surface) = pattern.neighbors.get(&bit) {
        3 + surface.palette_index() as i64
    } else if pattern.connected & bit != 0 {
        1
    } else if pattern.disconnected & bit != 0 {
        2
    } else {
        0
    }
}
fn page(i: usize, delta: i64, len: usize) -> usize {
    (i as i64 + delta.signum()).rem_euclid(len as i64) as usize
}

impl PatternDraft {
    fn display(&self, f: &mut AtlasForm) -> io::Result<()> {
        let p = &self.rules[self.row];
        let v = &p.variants[self.variant];
        f.advanced = true;
        f.pattern = self.row as i64;
        f.pattern_count = self.rules.len() as i64;
        f.variant = self.variant as i64;
        f.variant_count = p.variants.len() as i64;
        f.weight = v.weight.into();
        f.seed = p.seed.into();
        for (i, code) in sides(f).into_iter().enumerate() {
            *code = condition(p, 1 << i);
        }
        slice(f, grid(f)?, v.strip);
        Ok(())
    }

    fn store(&mut self, f: &AtlasForm) -> io::Result<()> {
        let clip = strip(f)?;
        let p = &mut self.rules[self.row];
        p.seed = f
            .seed
            .try_into()
            .map_err(|_| invalid("Invalid variation seed"))?;
        let v = &mut p.variants[self.variant];
        v.weight = f
            .weight
            .try_into()
            .ok()
            .filter(|&n| n != 0)
            .ok_or_else(|| invalid("Weight must be positive"))?;
        v.strip = clip;
        Ok(())
    }
    fn edit(&mut self, action: &str, n: i64) -> io::Result<()> {
        let count = self.rules.len();
        let p = &mut self.rules[self.row];
        match action {
            "side" => {
                let bit = u8::try_from(n)
                    .ok()
                    .filter(|b| b.is_power_of_two())
                    .ok_or_else(|| invalid("Invalid direction"))?;
                let next = (condition(p, bit) + 1) % 9;
                p.connected &= !bit;
                p.disconnected &= !bit;
                p.neighbors.remove(&bit);
                match next {
                    1 => p.connected |= bit,
                    2 => p.disconnected |= bit,
                    3..=8 => {
                        p.neighbors
                            .insert(bit, xrack_game::atlas::PALETTE[next as usize - 3]);
                    }
                    _ => {}
                }
            }
            "page" => {
                self.row = page(self.row, n, self.rules.len());
                self.variant = 0;
            }
            "order" => {
                let to = self
                    .row
                    .saturating_add_signed(n.signum() as isize)
                    .min(self.rules.len() - 1);
                self.rules.swap(self.row, to);
                self.row = to;
            }
            "new" if count < 256 => {
                let strip = self.rules[self.row].variants[self.variant].strip;
                self.row = self.rules.len();
                self.rules.push(rule(strip));
                self.variant = 0;
            }
            "variant" => self.variant = page(self.variant, n, p.variants.len()),
            "add" if p.variants.len() < 16 => {
                let v = TileVariant {
                    strip: p.variants[self.variant].strip,
                    weight: 1,
                };
                self.variant = p.variants.len();
                p.variants.push(v);
            }
            "drop" if p.variants.len() > 1 => {
                p.variants.remove(self.variant);
                self.variant = self.variant.min(p.variants.len() - 1);
            }
            "weight" if n > 0 => {
                p.variants[self.variant].weight =
                    n.try_into().map_err(|_| invalid("Invalid weight"))?
            }
            "seed" => p.seed = n.try_into().map_err(|_| invalid("Invalid seed"))?,
            _ => return Err(invalid("Use 1–16 variants and at most 256 rules")),
        }
        Ok(())
    }
}

impl Editor {
    pub(super) fn pattern_action(
        &mut self,
        ui: &mut Studio,
        mut f: AtlasForm,
        action: &str,
        n: i64,
    ) -> io::Result<bool> {
        if f.sprite || f.art || f.library {
            return Err(invalid("Select Tiles first"));
        }
        if action == "back" {
            self.pattern_draft = None;
            f.advanced = false;
            tile_rule(&mut f, self.doc.current());
            ui.set_atlas_form(f);
            return Ok(false);
        }
        if action == "open" {
            let surface = f.surface as usize;
            let mut rules = self
                .doc
                .current()
                .scene
                .tileset
                .as_ref()
                .map(|set| set.tiles[surface].patterns.clone())
                .unwrap_or_default();
            if rules.is_empty() {
                rules.push(rule(strip(&f)?));
            }
            self.pattern_draft = Some(PatternDraft {
                version: self.doc.cursor(),
                image: f.key.clone(),
                surface,
                rules,
                row: 0,
                variant: 0,
            });
        }
        let draft = self
            .pattern_draft
            .as_mut()
            .filter(|d| {
                d.version == self.doc.cursor()
                    && d.surface == f.surface as usize
                    && d.image == f.key
            })
            .ok_or_else(|| invalid("Reopen terrain patterns after changing the document"))?;
        if action != "open" && action != "delete" {
            draft.store(&f)?;
        }
        if !matches!(action, "apply" | "delete") {
            if action != "open" {
                draft.edit(action, n)?;
            }
            draft.display(&mut f)?;
            ui.set_atlas_form(f);
            return Ok(false);
        }
        let mut rules = draft.rules.clone();
        if action == "delete" {
            rules.remove(draft.row);
        }
        let image = self
            .images
            .get(&f.key)
            .ok_or_else(|| invalid("Select an image"))?;
        let grid = grid(&f)?;
        grid.frame_size([image.width() as u32, image.height() as u32])?;
        let changed = self.doc.transaction("Edit terrain patterns", |map| {
            ensure_grid(map)?;
            if map.scene.tileset.is_none() {
                map.scene.tileset = Some(TileSet::new(f.key.clone(), grid)?);
            }
            let set = map
                .scene
                .tileset
                .as_mut()
                .ok_or_else(|| invalid("Missing atlas"))?;
            if set.image != f.key || set.grid != grid {
                return Err(invalid("Apply the grid in Tiles first"));
            }
            set.tiles[draft.surface].patterns = rules;
            set.validate()?;
            terrain_mesh(map)?;
            board::validate(map, &self.images)?;
            map.to_scene()?;
            Ok::<_, io::Error>(())
        })?;
        self.pattern_draft = None;
        f.advanced = false;
        tile_rule(&mut f, self.doc.current());
        ui.set_atlas_form(f);
        if changed {
            self.set_terrain(ui)?;
        }
        Ok(changed)
    }
}
