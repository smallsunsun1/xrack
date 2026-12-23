//! The fitted editor uses normalized scene units. Only the conversion at
//! the height field boundary depends on the source X/Z scale.
use super::{Editor, Studio, dimensions, invalid, terrain_mesh};
use std::io;
use xrack_game::terrain::{Brush, Surface, Terrain};

impl Editor {
    pub(super) fn ground_point(&self, screen: [f64; 2]) -> io::Result<[f64; 2]> {
        if !screen.into_iter().all(f64::is_finite) {
            return Err(invalid("Invalid viewport coordinates"));
        }
        let map = self.doc.current();
        let Some(t) = &map.scene.terrain else {
            return self
                .camera
                .intersect_plane(screen, 0.)
                .ok_or_else(|| invalid("Ray missed ground"));
        };
        let (w, h, scale) = dimensions(map);
        let [nx, nz] = t.size().map(|n| n as f64 * t.spacing());
        let [sx, sz] = [nx * scale / w, nz * scale / h];
        let (origin, direction) = self.camera.ray(screen);
        let at = |depth: f64| {
            [
                (origin[0] + depth * direction[0]) * sx,
                origin[1] + depth * direction[1],
                (origin[2] + depth * direction[2]) * sz,
            ]
        };
        let [x, _, z] = t
            .intersect_segment(at(0.01), at(1000.))
            .ok_or_else(|| invalid("Start on the terrain"))?;
        Ok([x / sx, z / sz])
    }

    /// A stroke spans press to release. Sculpting, painting and creating a
    /// flat field on the first edit are committed together or not at all.
    pub(super) fn stroke_landscape(
        &mut self,
        ui: &mut Studio,
        first: [f64; 2],
        last: [f64; 2],
    ) -> io::Result<&'static str> {
        if !self.preview
            || self.session.is_some()
            || self.peer.is_some()
            || ui.get_player()
            || !ui.get_landscape()
        {
            return Err(invalid("Open a local 3D Terrain mode"));
        }
        let (w, h, k) = dimensions(self.doc.current());
        let extent = self
            .doc
            .current()
            .extent()
            .ok_or_else(|| invalid("Invalid terrain extent"))?;
        let screen = self.world_view.take_path(first, last);
        ui.set_paint_trail(String::new());
        let path = screen
            .into_iter()
            .map(|p| self.ground_point(p))
            .collect::<io::Result<Vec<_>>>()?;
        let hardness = ui.get_hardness().clamp(0, 100) as f64 / 100.;
        let size = ui.get_brush_radius().clamp(1, 12) as f64;
        let strength = ui.get_brush_strength().clamp(1, 100) as i16;
        let mode = ui.get_ground_tool();
        let mirror = ui.get_mirror_brush();
        let mut prepared = None;
        let changed = self.doc.transaction("Terrain stroke", |map| {
            if map.scene.terrain.is_none() {
                let count = [w, h].map(|v| (v / k * 2.5).round().clamp(2., 96.) as usize);
                map.scene.terrain = Some(Terrain::sample(count, 40, |_| 0, |_| Surface::Grass)?);
            }
            let t = map
                .scene
                .terrain
                .as_mut()
                .ok_or_else(|| invalid("Missing terrain"))?;
            let [nx, nz] = t.size().map(|n| n as f64 * t.spacing());
            let convert = |[x, z]: [f64; 2]| [x * k / w * nx, z * k / h * nz];
            for &[x, z] in &path {
                if x.abs() * 2. * k > w + 1e-6 || z.abs() * 2. * k > h + 1e-6 {
                    return Err(invalid("Brush outside map"));
                }
            }
            let brush = if ui.get_paint_stack() {
                let amount = ui.get_paint_power().clamp(1, 100) * 255 / 100;
                Brush::Layer {
                    index: ui.get_paint_active() as usize,
                    amount: if ui.get_paint_erase() {
                        -amount as i16
                    } else {
                        amount as i16
                    },
                }
            } else {
                match mode {
                    0 => Brush::Raise(strength),
                    1 => Brush::Raise(-strength),
                    2 => Brush::Smooth,
                    3 => Brush::Flatten((t.elevation(convert(path[0])) * 100.).round() as i16),
                    4 => Brush::Paint(Surface::Grass),
                    5 => Brush::Paint(Surface::Earth),
                    6 => Brush::Paint(Surface::Rock),
                    7 => Brush::Paint(Surface::Road),
                    8 => Brush::Paint(Surface::Water),
                    9 => Brush::Paint(Surface::Bridge),
                    10 => Brush::Ramp,
                    13 => Brush::GradeRoad {
                        max_percent: strength as u16,
                    },
                    11 => Brush::Terrace(strength as u16),
                    12 => Brush::Noise {
                        amplitude: strength as u16,
                        seed: ui.get_plant_seed() as u32,
                    },
                    _ => return Err(invalid("Unknown terrain tool")),
                }
            };
            let path = path.iter().copied().map(convert).collect::<Vec<_>>();
            let previous = matches!(
                brush,
                Brush::GradeRoad { .. }
                    | Brush::Paint(Surface::Road | Surface::Water | Surface::Bridge)
            )
            .then(|| t.clone());
            t.stroke_path(&path, size * t.spacing(), brush, mirror, hardness)?;
            if let Some(before) = previous {
                map.scene.foliage.clear_new_corridors(extent, &before, t)?;
            }
            map.to_scene()?;
            prepared = Some(terrain_mesh(map)?);
            Ok::<_, io::Error>(())
        })?;
        if !changed {
            return Ok("Stroke had no effect");
        }
        let terrain = self
            .doc
            .current()
            .scene
            .terrain
            .as_ref()
            .ok_or_else(|| invalid("Missing terrain"))?;
        let [nx, nz] = terrain.size().map(|n| n as f64 * terrain.spacing());
        ui.set_ground_x(w / k / nx);
        ui.set_ground_z(h / k / nz);
        ui.set_has_terrain(true);
        self.forest.invalidate();
        ui.set_terrain(prepared.ok_or_else(|| invalid("Terrain generation failed"))?);
        Ok("Terrain stroke applied. Undo restores this stroke")
    }
}

const SURFACES: [(Surface, &str); 6] = [
    (Surface::Grass, "Grass"),
    (Surface::Earth, "Soil"),
    (Surface::Rock, "Rock"),
    (Surface::Road, "Road"),
    (Surface::Water, "Water"),
    (Surface::Bridge, "Bridge"),
];
impl Editor {
    pub(super) fn draw_paint(&self, ui: &mut Studio) {
        if !ui.get_landscape() || !ui.get_paint_stack() {
            return;
        }
        let layers = self
            .doc
            .current()
            .scene
            .terrain
            .as_ref()
            .map_or(&[][..], Terrain::layers);
        let slot = ui
            .get_paint_active()
            .clamp(0, layers.len().saturating_sub(1) as i64);
        ui.set_paint_active(slot);
        ui.set_paint_rows(
            layers
                .iter()
                .enumerate()
                .rev()
                .enumerate()
                .map(|(i, (k, l))| {
                    let title = SURFACES
                        .iter()
                        .find(|(s, _)| *s == l.material)
                        .map_or("", |(_, name)| *name);
                    crate::studio_ui::Entry {
                        slot: i as i64,
                        key: k as i64,
                        chosen: k as i64 == slot,
                        label: format!(
                            "{}  {}   {}%    {} cells {}",
                            if l.visible { "●" } else { "○" },
                            title,
                            (u16::from(l.opacity) * 100 + 127) / 255,
                            l.painted_cells(),
                            if l.locked { "Lock" } else { "" }
                        ),
                    }
                })
                .collect(),
        );
        ui.set_paint_locked(layers.get(slot as usize).is_some_and(|l| l.locked));
        ui.set_paint_visible(layers.get(slot as usize).is_some_and(|l| l.visible));
    }
    pub(super) fn paint_action(
        &mut self,
        ui: &mut Studio,
        verb: &str,
        n: i64,
    ) -> io::Result<&'static str> {
        if self.session.is_some()
            || self.peer.is_some()
            || !ui.get_landscape()
            || ui.get_ground_mode() != 0
            || ui.get_player()
        {
            return Err(invalid("Enter terrain mode first"));
        }
        if verb == "paint-layer-open" {
            return Ok("Paint layers do not change traversal");
        }
        if !ui.get_paint_stack() {
            return Err(invalid("Open paint layers"));
        }
        if verb == "paint-layer-pick" {
            if self
                .doc
                .current()
                .scene
                .terrain
                .as_ref()
                .is_none_or(|t| t.layers().get(n as usize).is_none())
            {
                return Err(invalid("Invalid paint layer"));
            }
            ui.set_paint_active(n);
            return Ok("Paint layer selected");
        }
        let mut index = ui.get_paint_active() as usize;
        self.doc.transaction("Paint layer", |map| {
            if map.scene.terrain.is_none() && verb == "paint-layer-new" {
                let (w, h, k) = dimensions(map);
                let count = [w, h].map(|v| (v / k * 2.5).round().clamp(2., 96.) as usize);
                map.scene.terrain = Some(Terrain::sample(count, 40, |_| 0, |_| Surface::Grass)?);
            }
            let t = map
                .scene
                .terrain
                .as_mut()
                .ok_or_else(|| invalid("Add a paint layer"))?;
            match verb {
                "paint-layer-new" => {
                    index = t.new_layer(
                        SURFACES
                            .get(n as usize)
                            .ok_or_else(|| invalid("Invalid material"))?
                            .0,
                    )?;
                }
                "paint-layer-visible" => {
                    let layer = t.layer_mut(index)?;
                    layer.visible = !layer.visible;
                }
                "paint-layer-lock" => {
                    let layer = t.layer_mut(index)?;
                    layer.locked = !layer.locked;
                }
                "paint-layer-fade" => {
                    let layer = t.layer_mut(index)?;
                    if layer.locked {
                        return Err(invalid("Layer locked"));
                    }
                    layer.opacity =
                        (i64::from(layer.opacity) + n.signum() * 26).clamp(0, 255) as u8;
                }
                "paint-layer-move" => {
                    let to = index
                        .checked_add_signed(n.signum() as isize)
                        .ok_or_else(|| invalid("Reached the layer boundary"))?;
                    t.reorder_layer(index, to)?;
                    index = to;
                }
                "paint-layer-delete" => {
                    t.remove_layer(index)?;
                    index = index.saturating_sub(1);
                }
                _ => return Err(invalid("Unknown paint action")),
            }
            map.to_scene()?;
            terrain_mesh(map)?;
            Ok::<_, io::Error>(())
        })?;
        ui.set_paint_active(index as i64);
        self.set_terrain(ui)?;
        Ok("Surface composite updated. Undo to restore")
    }
}

/// The flat editor projects the same surface grid used by the 3D player.
/// One texel per cell avoids creating scene items for individual tiles.
pub(super) fn draw_tiles(ui: &mut Studio, map: &super::WorldMap, board: &mut crate::board::Board) {
    use xrack_runtime::Image;
    let brushes: Vec<_> = map
        .scene
        .prefabs()
        .iter()
        .filter(|p| p.is_scene_tile())
        .map(|p| p.name.clone())
        .collect();
    if ui.get_scene_brushes() != brushes {
        ui.set_scene_brush(0);
        ui.set_scene_erase(false);
        ui.set_scene_brushes(brushes);
    }
    let Some(t) = map.scene.terrain.as_ref() else {
        ui.set_tile_columns(i64::from(map.tiles[0]));
        ui.set_tile_rows(i64::from(map.tiles[1]));
        ui.set_tile_colors(Image::Empty);
        ui.set_tile_walk(Image::Empty);
        ui.set_platform_sheet(Image::Empty);
        ui.set_platform_cells(vec![]);
        ui.set_platform_fallback(false);
        return;
    };
    let size = t.size().map(|n| n as u32);
    ui.set_tile_columns(i64::from(size[0]));
    ui.set_tile_rows(i64::from(size[1]));
    let (colors, walk) = board.colors(t);
    ui.set_tile_colors(colors);
    ui.set_tile_walk(walk);
    let (sheet, cells) = board.platforms(t);
    ui.set_platform_sheet(sheet);
    ui.bind_model_platform_cells(cells);
    ui.set_platform_fallback(crate::board::platform_fallback(map));
}
impl Editor {
    pub(super) fn tile_stroke(
        &mut self,
        ui: &mut Studio,
        first: [f64; 2],
        last: [f64; 2],
    ) -> io::Result<&'static str> {
        use xrack_game::terrain::TileBrush;
        let path = self.world_view.take_path(first, last);
        ui.set_paint_trail(String::new());
        if self.preview
            || self.session.is_some()
            || self.peer.is_some()
            || ui.get_player()
            || !ui.get_tile_edit()
            || ui.get_mirror_layout()
            || self.file.cell_session().is_some()
        {
            return Err(invalid("Open a complete local scene in the 2D tile editor"));
        }
        let material = SURFACES
            .get(ui.get_tile_surface() as usize)
            .ok_or_else(|| invalid("Select a tile material"))?
            .0;
        let tool = match ui.get_tile_tool() {
            0 => TileBrush::Stroke,
            1 => TileBrush::Rectangle,
            2 => TileBrush::Flood,
            _ => return Err(invalid("Select a tile brush")),
        };
        let (w, h, k) = dimensions(self.doc.current());
        let target = ui.get_art_target();
        let platform = target.is_empty() && ui.get_platform_paint();
        let needs_terrain = self.doc.current().scene.terrain.is_none();
        let stamp = if target.is_empty() && !platform && ui.get_scene_brush() > 0 {
            let (index, _) = self
                .doc
                .current()
                .scene
                .prefabs()
                .iter()
                .enumerate()
                .filter(|(_, p)| p.is_scene_tile())
                .nth((ui.get_scene_brush() - 1) as usize)
                .ok_or_else(|| invalid("Choose a scene tile"))?;
            Some((!ui.get_scene_erase()).then_some(index))
        } else {
            None
        };
        let registry = self.inspector.registry();
        if !target.is_empty()
            && (ui.get_art_level() != self.levels.index as i64 || ui.get_tile_passability())
        {
            return Err(invalid("Select an artwork layer in the normal view"));
        }
        let changed = self.doc.transaction(
            if stamp.is_some() {
                "Paint scene tiles"
            } else if platform {
                "Paint platform collision"
            } else if target.is_empty() {
                "Paint terrain tiles"
            } else {
                "Paint tile layer"
            },
            |map| {
                let extent = map
                    .extent()
                    .ok_or_else(|| invalid("Invalid terrain extent"))?;
                super::atlas::ensure_grid(map)?;
                let t = map
                    .scene
                    .terrain
                    .as_mut()
                    .ok_or_else(|| invalid("Missing grid"))?;
                let [cols, rows] = t.size();
                let cells = path
                    .into_iter()
                    .map(|[x, y]| {
                        let u = (x - 360.) * k / (20. * w) + 0.5;
                        let v = (y - 240.) * k / (20. * h) + 0.5;
                        if !(0.0..1.).contains(&u) || !(0.0..1.).contains(&v) {
                            return Err(invalid("Draw inside the tile grid"));
                        }
                        Ok([(u * cols as f64) as usize, (v * rows as f64) as usize])
                    })
                    .collect::<io::Result<Vec<_>>>()?;
                if let Some(prefab) = stamp {
                    map.paint_scene_tiles(prefab, &cells, tool, registry)?;
                    map.to_scene()?;
                    return Ok(());
                }
                if platform {
                    let kind = xrack_game::terrain::PlatformTile::ALL
                        .get(ui.get_platform_brush() as usize)
                        .copied()
                        .ok_or_else(|| invalid("Select a platform tile"))?;
                    t.paint_platform(&cells, kind, tool)?;
                    map.to_scene()?;
                    return Ok(());
                }
                if !target.is_empty() {
                    let layer = map
                        .scene
                        .tile_layers
                        .iter_mut()
                        .find(|l| l.id() == target)
                        .ok_or_else(|| invalid("Select a tile layer"))?;
                    layer.paint(
                        &cells,
                        tool,
                        if ui.get_art_erase() {
                            -1
                        } else {
                            ui.get_art_frame()
                        },
                        ui.get_art_bits(),
                    )?;
                    map.to_scene()?;
                    return Ok(());
                }
                let old = t.clone();
                t.paint_tiles(&cells, material, tool)?;
                map.scene.foliage.clear_new_corridors(extent, &old, t)?;
                map.to_scene()?;
                terrain_mesh(map)?;
                Ok::<_, io::Error>(())
            },
        )?;
        if changed && stamp.is_some() {
            self.reconcile_selection();
        }
        if changed && target.is_empty() && (!platform || needs_terrain) {
            self.set_terrain(ui)?;
        }
        Ok("")
    }
}
