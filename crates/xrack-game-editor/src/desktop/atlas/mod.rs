//! A draft is local to the panel. Commit a complete slice and rule (or
//! sprite edit) in one undoable document transaction after checking inputs.
mod clips;
mod layers;
mod patterns;
pub(super) use patterns::PatternDraft;
mod preset;
mod timing;
use super::{Editor, Studio, WorldMap, dimensions, invalid, terrain_mesh};
use crate::{board, play, studio_ui::AtlasForm};
use std::io;
use xrack_ecs::{AssetRef, Inspection};
use xrack_game::{
    atlas::{Flipbook, Grid, Playback, Strip, TileSet},
    terrain::{Surface, Terrain},
};

fn number(v: i64) -> io::Result<u16> {
    v.try_into()
        .map_err(|_| invalid("Atlas value outside range"))
}
fn grid(f: &AtlasForm) -> io::Result<Grid> {
    Ok(Grid {
        columns: number(f.cols)?,
        rows: number(f.rows)?,
        margin: number(f.margin)?,
        spacing: number(f.gap)?,
    })
}
fn strip(f: &AtlasForm) -> io::Result<Strip> {
    let clip = Strip {
        first: number(f.first)?,
        frames: number(f.frames)?,
        ticks: number(f.ticks)?,
    };
    clip.validate(grid(f)?)?;
    Ok(clip)
}
fn size(f: &AtlasForm) -> [u32; 2] {
    [f.w as u32, f.h as u32]
}
fn slice(f: &mut AtlasForm, grid: Grid, clip: Strip) {
    f.cols = grid.columns.into();
    f.rows = grid.rows.into();
    f.margin = grid.margin.into();
    f.gap = grid.spacing.into();
    f.first = clip.first.into();
    f.frames = clip.frames.into();
    f.ticks = clip.ticks.into();
}
fn tile_rule(f: &mut AtlasForm, map: &WorldMap) {
    f.assigned = false;
    f.terrain_set = 0;
    let Some(set) = map.scene.tileset.as_ref().filter(|s| s.image == f.key) else {
        let n = f.cols * f.rows;
        f.first = f.surface % n.max(1);
        f.frames = 1;
        return;
    };
    let Some(tile) = set.tiles.get(f.surface as usize) else {
        return;
    };
    f.terrain_set = i64::from(tile.terrain_set);
    f.assigned = f.mask >= 0 && tile.assigned(f.mask as u8);
    let clip = if f.mask < 0 {
        tile.fallback
    } else {
        tile.strip(f.mask as u8)
    };
    f.first = clip.first.into();
    f.frames = clip.frames.into();
    f.ticks = clip.ticks.into();
}

pub(super) fn ensure_grid(map: &mut WorldMap) -> io::Result<()> {
    if map.scene.terrain.is_none() {
        let (w, _, k) = dimensions(map);
        let size = map.tiles.map(|n| n as usize);
        let spacing = ((w / k * 100.) / size[0] as f64).round().clamp(1., 65535.) as u16;
        map.scene.terrain = Some(Terrain::sample(size, spacing, |_| 0, |_| Surface::Grass)?);
    }
    Ok(())
}

fn change_tiles(map: &mut WorldMap, f: &AtlasForm, remove: bool) -> io::Result<()> {
    if remove && f.mask < 0 {
        map.scene.tileset = None;
        return Ok(());
    }
    ensure_grid(map)?;
    if map.scene.tileset.is_none() {
        map.scene.tileset = Some(TileSet::new(f.key.clone(), grid(f)?)?);
    }
    let set = map
        .scene
        .tileset
        .as_mut()
        .ok_or_else(|| invalid("Missing tileset"))?;
    let tile = set
        .tiles
        .get_mut(f.surface as usize)
        .ok_or_else(|| invalid("Select a surface"))?;
    if remove {
        if set.image != f.key
            || tile
                .rules_mut(f.mask as u8)
                .remove(&(f.mask as u8))
                .is_none()
        {
            return Err(invalid("No saved neighbor rule"));
        }
    } else {
        set.image.clone_from(&f.key);
        set.grid = grid(f)?;
        set.play_2d = f.flat;
        tile.terrain_set = f
            .terrain_set
            .try_into()
            .map_err(|_| invalid("Invalid terrain set"))?;
        let clip = strip(f)?;
        if f.mask < 0 {
            tile.fallback = clip;
        } else {
            tile.rules_mut(f.mask as u8).insert(f.mask as u8, clip);
        }
    }
    set.validate()?;
    terrain_mesh(map)?;
    Ok(())
}
fn change_actor(map: &mut WorldMap, id: u32, f: &AtlasForm, remove: bool) -> io::Result<()> {
    let mut components = map.scene.components(id).cloned().unwrap_or_default();
    if remove {
        components
            .remove("Flipbook")
            .ok_or_else(|| invalid("No sprite attached"))?;
    } else {
        let mut sprite = play::read::<Flipbook>(map, id, "Flipbook").unwrap_or_default();
        sprite.image = AssetRef::new(&f.key).map_err(io::Error::other)?;
        sprite.grid = grid(f)?;
        sprite.mirror = f.mirror;
        let mode = clips::mode(f.mode)?;
        let active = sprite.active.clone();
        sprite.play(strip(f)?, mode)?;
        if !active.is_empty() {
            sprite.play_clip(&active, true)?;
        }
        sprite.validate()?;
        components.insert("Flipbook".into(), Inspection::collect(&sprite).stored);
        if f.follow || components.contains_key("CameraTarget2D") {
            let mut cam = play::read::<xrack_game::view::CameraTarget2D>(map, id, "CameraTarget2D")
                .unwrap_or_default();
            cam.zoom = number(f.zoom)?.clamp(100, 800);
            cam.enabled = f.follow;
            components.insert("CameraTarget2D".into(), Inspection::collect(&cam).stored);
        }
    }
    map.set_components(id, components)
}
impl Editor {
    pub(super) fn atlas_image(&mut self, f: &mut AtlasForm, key: &str) -> io::Result<()> {
        let Some(t) = self.images.get(key) else {
            return Err(invalid("Choose an imported PNG"));
        };
        f.key = key.into();
        f.w = t.width();
        f.h = t.height();
        f.pixels = self.board.sheet(&self.images, key, Grid::default())?.pixels;
        Ok(())
    }
    fn atlas_form(&mut self, ui: &Studio, sprite: bool) -> io::Result<AtlasForm> {
        let mut f = AtlasForm {
            sprite,
            flat: true,
            zoom: 100,
            mask: -1,
            surface: ui.get_tile_surface().clamp(0, 5),
            level: self.levels.index as i64,
            actor: self.selected.unwrap_or_default().into(),
            ..Default::default()
        };
        let map = self.doc.current();
        slice(&mut f, Grid::default(), Strip::default());
        let mut key = self.images.keys().next().cloned();
        if let Some(set) = &map.scene.tileset {
            f.flat = set.play_2d;
            key = Some(set.image.clone());
            slice(&mut f, set.grid, Strip::default());
        }
        if sprite
            && let Some(cam) = self.selected.and_then(|id| {
                play::read::<xrack_game::view::CameraTarget2D>(map, id, "CameraTarget2D")
            })
        {
            f.follow = cam.enabled;
            f.zoom = cam.zoom.into();
        }
        if sprite
            && let Some(s) = self
                .selected
                .and_then(|id| play::read::<Flipbook>(map, id, "Flipbook"))
        {
            f.assigned = true;
            if let Some(name) = s.image.key() {
                key = Some(name.into());
            }
            slice(&mut f, s.grid, s.clip);
            f.mode = clips::index(s.mode);
            f.clip_count = s.clips.len() as i64;
            f.mirror = s.mirror;
        }
        if let Some(name) = key {
            self.atlas_image(&mut f, &name)?;
        }
        if !sprite {
            tile_rule(&mut f, self.doc.current());
        }
        Ok(f)
    }
    pub(super) fn atlas_action(
        &mut self,
        ui: &mut Studio,
        verb: &str,
        a: f64,
        b: f64,
    ) -> io::Result<bool> {
        if matches!(verb, "atlas-close" | "atlas-tab" | "atlas-open") {
            self.pattern_draft = None;
        }
        if verb == "atlas-close" {
            self.clear_sprite_preview(ui);
            ui.set_atlas_open(false);
            ui.set_atlas_form(Default::default());
            return Ok(false);
        }
        if self.preview
            || self.session.is_some()
            || self.peer.is_some()
            || ui.get_player()
            || !ui.get_tile_edit()
            || ui.get_mirror_layout()
            || self.file.cell_session().is_some()
            || !a.is_finite()
            || !b.is_finite()
        {
            return Err(invalid("Open the local tile editor"));
        }
        if matches!(
            verb,
            "atlas-cycle"
                | "atlas-next-tile"
                | "atlas-prev-tile"
                | "atlas-rotate-tile"
                | "atlas-flip-tile"
                | "atlas-erase-tile"
        ) {
            return self.art_brush(ui, verb);
        }
        if matches!(verb, "atlas-tab" | "atlas-open") {
            self.clear_sprite_preview(ui);
        }
        if verb == "atlas-tab" && a == 3. {
            self.clip_form(ui, None)?;
            return Ok(false);
        }
        if verb == "atlas-tab" && a == 2. || verb == "atlas-open" && !ui.get_art_target().is_empty()
        {
            let layers = &self.doc.current().scene.tile_layers;
            let index = layers
                .iter()
                .position(|l| l.id() == ui.get_art_target())
                .or_else(|| (!layers.is_empty()).then_some(0));
            self.art_form(ui, index)?;
            return Ok(false);
        }
        if verb == "atlas-open" || verb == "atlas-tab" {
            let f = self.atlas_form(ui, verb == "atlas-tab" && a == 1.)?;
            ui.set_atlas_form(f);
            ui.set_atlas_open(true);
            return Ok(false);
        }
        let mut f = ui.get_atlas_form();
        if !ui.get_atlas_open()
            || f.level != self.levels.index as i64
            || !(-1..=255).contains(&f.mask)
            || !(0..6).contains(&f.surface)
        {
            return Err(invalid("Reopen the atlas panel"));
        }
        let n = a as i64;
        if let Some(action) = verb.strip_prefix("atlas-pattern-") {
            return self.pattern_action(ui, f, action, n);
        }
        if f.advanced
            && !matches!(
                verb,
                "atlas-pick" | "atlas-first" | "atlas-frames" | "atlas-ticks"
            )
        {
            return Err(invalid("Apply the pattern or return to Tiles first"));
        }
        if let Some(action) = verb.strip_prefix("atlas-frame-") {
            return self.frame_action(ui, &f, action, n);
        }
        match verb {
            "atlas-clip-new" if f.library => {
                self.clip_form(ui, Some(-1))?;
                return Ok(false);
            }
            "atlas-clip-page" if f.library && f.clip_count > 0 => {
                let i = if f.slot < 0 && n > 0 {
                    0
                } else {
                    (f.slot.max(0) + n.signum()).rem_euclid(f.clip_count)
                };
                self.clip_form(ui, Some(i))?;
                return Ok(false);
            }
            "atlas-clip-primary" if f.library => f.primary = !f.primary,
            "atlas-clip-auto" if f.library => f.automatic = !f.automatic,
            "atlas-layer-new" if f.art => {
                self.art_form(ui, None)?;
                return Ok(false);
            }
            "atlas-layer-page" if f.art && f.layer_count > 0 => {
                let i = if f.slot < 0 && n > 0 {
                    0
                } else {
                    (f.slot.max(0) + n.signum()).rem_euclid(f.layer_count)
                };
                self.art_form(ui, Some(i as usize))?;
                return Ok(false);
            }
            "atlas-layer-plane" if f.art => f.above = !f.above,
            "atlas-layer-visible" if f.art => f.shown = !f.shown,
            "atlas-layer-lock" if f.art => f.locked = !f.locked,
            "atlas-layer-opacity" if f.art => f.opacity = n.clamp(0, 100),
            "atlas-layer-order" if f.art => {
                f.order = n.clamp(1, f.layer_count + i64::from(!f.assigned))
            }
            "atlas-layer-rotate" if f.art => f.bits = layers::turn(f.bits),
            "atlas-layer-flip" if f.art => f.bits ^= if f.bits & 4 == 0 { 1 } else { 2 },
            "atlas-image" => {
                let count = self.images.len();
                if count == 0 {
                    return Err(invalid("Import a PNG first"));
                }
                let i = self.images.keys().position(|k| *k == f.key).unwrap_or(0);
                let next = (i as i64 + n.signum()).rem_euclid(count as i64) as usize;
                let key = self
                    .images
                    .keys()
                    .nth(next)
                    .cloned()
                    .ok_or_else(|| invalid("Missing image"))?;
                self.atlas_image(&mut f, &key)?;
                if !f.sprite && !f.art {
                    tile_rule(&mut f, self.doc.current());
                }
            }
            "atlas-cols" => f.cols = n.clamp(1, 256),
            "atlas-rows" => f.rows = n.clamp(1, 256),
            "atlas-gap" => f.gap = n.clamp(0, 4096),
            "atlas-margin" => f.margin = n.clamp(0, 4096),
            "atlas-first" => f.first = n.clamp(0, 65535),
            "atlas-frames" => f.frames = n.clamp(1, 65535),
            "atlas-ticks" => f.ticks = n.clamp(1, 65535),
            "atlas-pick" if a >= 0. && b >= 0. => {
                f.first = grid(&f)?
                    .pick(size(&f), [a as u32, b as u32])
                    .ok_or_else(|| invalid("Select a frame inside the grid"))?
                    .into();
            }
            "atlas-mode" => f.mode = (f.mode + 1) % 3,
            "atlas-follow" if f.sprite => f.follow = !f.follow,
            "atlas-zoom" if f.sprite => {
                f.zoom = n.clamp(100, 800);
                f.follow = true;
            }
            "atlas-flat" => f.flat = !f.flat,
            "atlas-terrain-set" if !f.sprite && !f.art && (0..=255).contains(&n) => {
                f.terrain_set = n
            }
            "atlas-mirror" => f.mirror = !f.mirror,
            "atlas-surface" | "atlas-rule" | "atlas-edge" if !f.sprite && !f.art => {
                match verb {
                    "atlas-surface" => f.surface = (f.surface + 1) % 6,
                    "atlas-rule" => f.mask = if f.mask < 0 { 0 } else { -1 },
                    _ if matches!(n, 1 | 2 | 4 | 8 | 16 | 32 | 64 | 128) => {
                        f.mask = f.mask.max(0) ^ n
                    }
                    _ => return Err(invalid("Invalid neighbor")),
                }
                let group = f.terrain_set;
                tile_rule(&mut f, self.doc.current());
                if verb != "atlas-surface" {
                    f.terrain_set = group;
                }
            }
            "atlas-apply" | "atlas-remove" => {
                let remove = verb == "atlas-remove";
                if !remove {
                    let image = self
                        .images
                        .get(&f.key)
                        .ok_or_else(|| invalid("Select an image"))?;
                    grid(&f)?.frame_size([image.width() as u32, image.height() as u32])?;
                    strip(&f)?;
                }
                if f.library {
                    return self.apply_clip(ui, &f, remove);
                }
                if f.art {
                    return self.apply_art(ui, &f, remove);
                }
                let registry = self.inspector.registry();
                let changed = self.doc.transaction("Edit 2D artwork", |map| {
                    if f.sprite {
                        let id = self
                            .selected
                            .filter(|&id| i64::from(id) == f.actor)
                            .ok_or_else(|| invalid("Reopen the sprite for the selected actor"))?;
                        change_actor(map, id, &f, remove)?;
                    } else {
                        change_tiles(map, &f, remove)?;
                    }
                    map.validate_components(registry)?;
                    map.validate_references(registry)?;
                    board::validate(map, &self.images)?;
                    map.to_scene()?;
                    Ok::<_, io::Error>(())
                })?;
                if changed {
                    self.set_terrain(ui)?;
                }
                if f.sprite {
                    f.assigned = !remove;
                } else {
                    ui.set_art_target(String::new());
                    ui.set_tile_surface(f.surface);
                    ui.set_tile_passability(false);
                    tile_rule(&mut f, self.doc.current());
                }
                ui.set_atlas_form(f);
                return Ok(changed);
            }
            _ => return Err(invalid("Unknown atlas action")),
        }
        if f.library
            && matches!(
                verb,
                "atlas-image"
                    | "atlas-cols"
                    | "atlas-gap"
                    | "atlas-margin"
                    | "atlas-rows"
                    | "atlas-first"
                    | "atlas-ticks"
                    | "atlas-frames"
                    | "atlas-mode"
                    | "atlas-pick"
            )
        {
            self.clear_sprite_preview(ui);
        }
        ui.set_atlas_form(f);
        Ok(false)
    }
}

impl Editor {
    /// A drop only prepares a draft. The original render order is also the
    /// hit order, so the topmost sprite owns the drop in overlapping stacks.
    pub(super) fn image_drop(
        &mut self,
        ui: &mut Studio,
        key: &str,
        at: [f64; 2],
    ) -> io::Result<&'static str> {
        let hit = self.drop_target(ui, at)?;
        self.image_panel(ui, key, hit)
    }
    pub(super) fn drop_target(&self, ui: &Studio, at: [f64; 2]) -> io::Result<Option<u32>> {
        if !at.into_iter().all(f64::is_finite)
            || !(0.0..720.).contains(&at[0])
            || !(0.0..480.).contains(&at[1])
        {
            return Err(invalid("Drop inside the scene"));
        }
        let hit = if !self.preview && ui.get_has_art() {
            ui.get_stamps()
                .iter()
                .rev()
                .find(|s| {
                    let dx = (at[0] - 360.) / 20. - s.x;
                    let dz = (at[1] - 240.) / 20. - s.z;
                    dx.abs() <= s.w * 0.5 && dz >= -s.h * s.anchor && dz <= s.h * (1. - s.anchor)
                })
                .map(|s| s.actor as u32)
        } else {
            ui.get_points()
                .iter()
                .filter_map(|p| {
                    let (x, y) = if self.preview {
                        (p.screen_x, p.screen_y)
                    } else {
                        (360. + p.x * 20., 240. + p.z * 20.)
                    };
                    let d = (at[0] - x).hypot(at[1] - y);
                    (d <= 14.).then_some((d, p.actor_key as u32))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map(|v| v.1)
        };
        Ok(hit)
    }
    pub(super) fn image_panel(
        &mut self,
        ui: &mut Studio,
        key: &str,
        actor: Option<u32>,
    ) -> io::Result<&'static str> {
        if self.session.is_some()
            || self.peer.is_some()
            || self.file.cell_session().is_some()
            || ui.get_player()
            || ui.get_mirror_layout()
            || self.pending_import.is_some()
            || !self.images.contains_key(key)
            || actor.is_some_and(|id| !self.doc.current().objects.iter().any(|p| p.id == id))
        {
            return Err(invalid("Select a PNG in a complete local scene"));
        }
        if let Some(id) = actor {
            self.selected = Some(id);
            self.selected_set.clear();
            self.multiple = false;
        }
        let mut f = self.atlas_form(ui, actor.is_some())?;
        if f.key != key {
            self.atlas_image(&mut f, key)?;
            // Prefer an existing cut of the same asset in this scene.
            let map = self.doc.current();
            if let Some(set) = map.scene.tileset.as_ref().filter(|s| s.image == key) {
                slice(&mut f, set.grid, Strip::default());
            } else if let Some(sprite) = map
                .objects
                .iter()
                .filter_map(|p| play::read::<Flipbook>(map, p.id, "Flipbook"))
                .find(|s| s.image.key() == Some(key))
            {
                slice(&mut f, sprite.grid, sprite.clip);
            } else {
                slice(&mut f, Grid::default(), Strip::default());
            }
            if actor.is_none() {
                tile_rule(&mut f, map);
            }
        }
        self.handle("flat", [0.; 2], [0.; 2])?;
        self.panels.mode = 0;
        self.brush = None;
        self.linking = false;
        ui.set_drawer(false);
        ui.set_tile_edit(true);
        ui.set_tile_passability(false);
        ui.set_atlas_form(f);
        ui.set_atlas_open(true);
        Ok("Choose a frame and apply")
    }
}
