//! Shared projection for flat editing, play in editor and portable releases.
//! The cache contains immutable image handles, never a second simulation.
use crate::{assets::Images, invalid, play};
use std::{collections::BTreeMap, io};
use xrack_ecs::Reflect;
use xrack_game::{
    atlas::{Flipbook, Grid, TileLayer, TilePlan, TileSet},
    map::WorldMap,
    terrain::{Surface, Terrain},
};
use xrack_runtime::{Color, Image, LoadedImage, TextureData2D, VecModel};

pub fn flat(map: &WorldMap) -> bool {
    if has_platforms(map) || platform_fallback(map) {
        return true;
    }
    map.scene.tileset.as_ref().map_or_else(
        || !map.scene.tile_layers.is_empty() || has_sprites(map),
        |s| s.play_2d,
    )
}
pub fn has_platforms(map: &WorldMap) -> bool {
    map.objects.iter().any(|p| {
        map.scene
            .components(p.id)
            .is_some_and(|c| c.contains_key("PlatformController2D"))
    })
}
/// Render collision art only for an unskinned side-view scene. Studio can
/// also turn this overlay on while authoring a separate art layer.
pub fn platform_fallback(map: &WorldMap) -> bool {
    map.scene.tileset.is_none()
        && map.scene.tile_layers.is_empty()
        && (has_platforms(map)
            || map
                .scene
                .terrain
                .as_ref()
                .is_some_and(Terrain::has_platform_tiles))
}
pub fn has_sprites(map: &WorldMap) -> bool {
    map.objects.iter().any(|p| {
        map.scene
            .components(p.id)
            .and_then(|c| c.get("Flipbook"))
            .and_then(|d| d.get("image"))
            .is_some_and(|s| !s.is_empty())
    })
}

/// Highest priority wins, then lowest stable placement ID. Resolve the
/// inherited ECS pose on every tick so parenting and runtime edits work.
pub fn focus(session: &play::Session) -> [f64; 3] {
    use xrack_game::{map::Placement, view::CameraTarget2D};
    session
        .runtime
        .app
        .world
        .join::<CameraTarget2D, Placement>()
        .filter(|(_, cam, _)| cam.enabled)
        .filter_map(|(_, cam, p)| {
            let pos = session.display_pose(p.id)?.origin();
            Some((
                (std::cmp::Reverse(cam.priority), p.id),
                [
                    pos.x + f64::from(cam.offset_x) * 0.01,
                    pos.z + f64::from(cam.offset_z) * 0.01,
                    f64::from(cam.zoom.clamp(100, 800)) * 0.01,
                ],
            ))
        })
        .min_by_key(|v| v.0)
        .map_or([0.; 3], |v| v.1)
}

fn dimensions(image: &TextureData2D) -> [u32; 2] {
    [image.width() as u32, image.height() as u32]
}
fn texture<'a>(images: &'a Images, key: &str, grid: Grid) -> io::Result<&'a TextureData2D> {
    let image = images
        .get(key)
        .ok_or_else(|| invalid(&format!("Missing 2D image {key}")))?;
    grid.frame_size(dimensions(image))
        .map_err(|e| invalid(&format!("{key}: {e}")))?;
    Ok(image)
}

/// Also check unplaced prefab parts. A missing image, wrong asset type or
/// incomplete re-slice is diagnosed before publication or session activation.
pub fn validate(map: &WorldMap, images: &Images) -> io::Result<()> {
    if let Some(set) = &map.scene.tileset {
        set.validate()?;
        texture(images, &set.image, set.grid)?;
    }
    for layer in &map.scene.tile_layers {
        texture(images, &layer.image, layer.grid)?;
    }
    for components in map.scene.component_sets() {
        let Some(fields) = components.get("Flipbook") else {
            continue;
        };
        let mut sprite = Flipbook::default();
        for (key, value) in fields {
            if key != "$version" {
                sprite.write_field(key, value).map_err(io::Error::other)?;
            }
        }
        sprite.validate()?;
        if let Some(name) = sprite.image.key() {
            texture(images, name, sprite.grid)?;
        }
    }
    Ok(())
}

#[derive(Clone, Default)]
pub struct Sheet {
    pub pixels: Image,
    pub grid: Grid,
    pub inner: [u32; 2],
}

pub struct ArtPlane {
    pub layer: TileLayer,
    pub sheet: Sheet,
    pub cells: VecModel<i64>,
    pub transforms: VecModel<i64>,
}
struct Published {
    layer: TileLayer,
    pixels: TextureData2D,
    cells: VecModel<i64>,
    transforms: VecModel<i64>,
}
fn publish_rows(old: Option<(&[i64], &VecModel<i64>)>, next: &[i64]) -> VecModel<i64> {
    let Some((before, model)) = old.filter(|(before, _)| before.len() == next.len()) else {
        return next.to_vec().into();
    };
    if !std::ptr::eq(before, next) {
        model.set_sorted_rows(
            before
                .iter()
                .zip(next)
                .enumerate()
                .filter_map(|(i, (&a, &b))| (a != b).then_some((i, b)))
                .collect(),
        );
    }
    model.clone()
}

pub struct Pose {
    pub id: u32,
    pub position: [f64; 2],
    pub tint: Color,
    pub selected: bool,
}
pub struct Stamp {
    pub actor: Pose,
    pub angle: f64,
    pub size: [f64; 2],
    pub anchor: f64,
    pub mirror: bool,
    pub frame: i64,
    pub sheet: Sheet,
    layer: i16,
}

fn orientation(map: &WorldMap, id: u32, session: Option<&play::Session>) -> (f64, [f64; 2]) {
    use xrack_game::scene::{SceneTransform, TRANSFORM};
    let output = session.and_then(|s| s.actors.get(id)).unwrap_or_default();
    let mut visual = session
        .and_then(|s| {
            s.runtime
                .app
                .world
                .get::<play::Appearance>(s.entity(id)?)
                .copied()
        })
        .unwrap_or_else(|| play::appearance(map, id));
    visual = output.apply(visual);
    let seconds = session.map_or(0., |s| {
        let clock = s.runtime.app.time();
        clock.tick as f64 * clock.delta.as_secs_f64()
    });
    let mut yaw = f64::from(visual.yaw);
    let mut scale = [f64::from(visual.scale) * 0.01; 2];
    if output.pose.is_none()
        && map
            .scene
            .components(id)
            .is_some_and(|d| d.contains_key(TRANSFORM))
        && let Some(t) = session
            .and_then(|s| s.display_pose(id))
            .or_else(|| map.world_pose(id).ok())
        && let Ok(pose) = SceneTransform::from_matrix(t)
    {
        yaw = pose.yaw;
        scale = [pose.scale_x, pose.scale_z];
    }
    // A positive yaw about Y turns +X toward -Z. The board's Z points down.
    let channels =
        xrack_game::view::cinematic::Channels::sample(session.and_then(|s| s.cinematic_track(id)));
    let angle = channels
        .yaw
        .unwrap_or(yaw + f64::from(visual.spin) * seconds);
    (-angle % 360., channels.scale.map_or(scale, |s| [s; 2]))
}

#[derive(Default)]
pub struct Board {
    images: std::cell::RefCell<BTreeMap<String, (TextureData2D, Image)>>,
    floor: TilePlan,
    published: Vec<Published>,
    cells: xrack_runtime::VecModel<i64>,
    topology: Option<(TileSet, [usize; 2], Vec<Surface>)>,
    ground: Option<(Terrain, Image, Image)>,
    platform_sheet: Option<Image>,
    platform_tiles: VecModel<i64>,
}
impl Board {
    pub fn sheet(&self, images: &Images, key: &str, grid: Grid) -> io::Result<Sheet> {
        let texture = texture(images, key, grid)?;
        let size = dimensions(texture);
        let mut cache = self.images.borrow_mut();
        let pixels = if let Some((_, pixels)) = cache.get(key).filter(|(old, _)| old == texture) {
            pixels.clone()
        } else {
            let pixels = Image::Loaded(
                LoadedImage::from_texture(texture.clone())
                    .ok_or_else(|| invalid("Invalid atlas pixels"))?,
            );
            cache.insert(key.to_owned(), (texture.clone(), pixels.clone()));
            pixels
        };
        Ok(Sheet {
            pixels,
            grid,
            inner: size.map(|n| n - 2 * u32::from(grid.margin)),
        })
    }
    /// The navigation overlay and the fallback ground retain their texture
    /// identities across unrelated inspector edits.
    pub fn colors(&mut self, t: &Terrain) -> (Image, Image) {
        if let Some((old, color, walk)) = &self.ground
            && old == t
        {
            return (color.clone(), walk.clone());
        }
        let size = t.size().map(|n| n as u32);
        let rgb = |s| match s {
            Surface::Grass => [51., 101., 82.],
            Surface::Earth => [131., 97., 70.],
            Surface::Rock => [89., 98., 125.],
            Surface::Road => [183., 151., 101.],
            Surface::Water => [33., 92., 155.],
            Surface::Bridge => [189., 111., 68.],
        };
        let mut colors = Vec::with_capacity(t.surfaces().len() * 4);
        let mut walk = Vec::with_capacity(colors.capacity());
        for (i, &cell) in t.surfaces().iter().enumerate() {
            let [r, g, b] = t.paint_color(i, rgb).unwrap_or_else(|| rgb(cell));
            colors.extend([r as u8, g as u8, b as u8, 255]);
            walk.extend(if cell.passable() {
                [38, 103, 91, 255]
            } else {
                [153, 62, 73, 255]
            });
        }
        let image = |rgba| LoadedImage::from_rgba8(size, rgba).map_or(Image::Empty, Image::Loaded);

        let colors = image(colors);
        let walk = image(walk);
        self.platform_tiles = t
            .platform_cells()
            .map(|tile| tile as i64 - 1)
            .collect::<Vec<_>>()
            .into();
        self.ground = Some((t.clone(), colors.clone(), walk.clone()));
        (colors, walk)
    }

    /// A single six-cell diagnostic sheet. The regular GPU tile map draws
    /// the cells in both editor and player. No per-tile scene nodes.
    pub fn platforms(&mut self, t: &Terrain) -> (Image, VecModel<i64>) {
        if self.ground.as_ref().is_none_or(|r| &r.0 != t) {
            self.colors(t);
        }
        let image = self.platform_sheet.get_or_insert_with(|| {
            use xrack_game::terrain::PlatformTile;
            const W: usize = 24;
            let mut rgba = vec![0u8; 6 * W * W * 4];
            for (i, &kind) in PlatformTile::ALL.iter().skip(1).enumerate() {
                for z in 0..W {
                    for x in 0..W {
                        let pixel = match kind {
                            PlatformTile::Solid if z < 3 => [114, 202, 247, 255],
                            PlatformTile::Solid if x == 0 || x == W - 1 || z == W - 1 => {
                                [35, 58, 81, 255]
                            }
                            PlatformTile::Solid => [49, 94, 144, 238],
                            PlatformTile::OneWay if z < 3 => [255, 205, 110, 255],
                            PlatformTile::OneWay if z < 7 && (x + z) % 8 < 4 => [217, 128, 45, 226],
                            PlatformTile::RiseRight | PlatformTile::RiseLeft => {
                                let edge = if kind == PlatformTile::RiseRight {
                                    W - 1 - x
                                } else {
                                    x
                                };
                                if z < edge {
                                    continue;
                                } else if z - edge < 3 {
                                    [96, 231, 188, 255]
                                } else {
                                    [46, 115, 111, 238]
                                }
                            }
                            PlatformTile::Ladder
                                if (4..=6).contains(&x) || (17..=19).contains(&x) =>
                            {
                                [244, 184, 113, 255]
                            }
                            PlatformTile::Ladder if (7..17).contains(&x) && z % 8 < 2 => {
                                [250, 226, 170, 255]
                            }
                            _ => continue,
                        };
                        let offset = ((z * 6 + i) * W + x) * 4;
                        rgba[offset..offset + 4].copy_from_slice(&pixel);
                    }
                }
            }
            LoadedImage::from_rgba8([6 * W as u32, W as u32], rgba)
                .map_or(Image::Empty, Image::Loaded)
        });
        (image.clone(), self.platform_tiles.clone())
    }
    pub fn stage(&mut self, map: &WorldMap, images: &Images) -> io::Result<Option<Sheet>> {
        self.images
            .get_mut()
            .retain(|key, (prev, _)| images.get(key) == Some(prev));
        if map.scene.terrain.is_none() {
            self.ground = None;
        }
        let Some(set) = &map.scene.tileset else {
            if self.topology.take().is_some() {
                self.floor = Default::default();
                self.cells = Default::default();
            }
            return Ok(None);
        };
        let sheet = self.sheet(images, &set.image, set.grid)?;
        let t = map
            .scene
            .terrain
            .as_ref()
            .ok_or_else(|| invalid("Missing tile grid"))?;
        if self.topology.as_ref().is_none_or(|(before, size, tiles)| {
            before != set || *size != t.size() || tiles != t.surfaces()
        }) {
            let next = set.resolve(t)?;
            if self
                .topology
                .as_ref()
                .is_some_and(|(_, size, _)| *size == t.size())
            {
                let changed = next
                    .frames()
                    .iter()
                    .zip(self.floor.frames())
                    .enumerate()
                    .filter_map(|(i, (&a, &b))| (a != b).then_some((i, a)))
                    .collect();
                self.cells.set_sorted_rows(changed);
            } else {
                self.cells = next.frames().to_vec().into();
            }
            self.topology = Some((set.clone(), t.size(), t.surfaces().to_vec()));
            self.floor = next;
        }
        Ok(Some(sheet))
    }
    /// Only emit a new set after an edit or texture replacement. Animated
    /// floor cells and actor motion do not clone any artwork layer arrays.
    pub fn layers(&mut self, map: &WorldMap, images: &Images) -> io::Result<Option<Vec<ArtPlane>>> {
        let layers = &map.scene.tile_layers;
        if self.published.len() == layers.len()
            && self.published.iter().zip(layers).all(|(prior, layer)| {
                prior.layer == *layer && images.get(&layer.image) == Some(&prior.pixels)
            })
        {
            return Ok(None);
        }
        // Stage every fallible resource lookup first. A rejected change
        // must not leak partial edits into data already bound in the UI.
        let prepared = layers
            .iter()
            .map(|layer| {
                let texture = texture(images, &layer.image, layer.grid)?;
                let sheet = self.sheet(images, &layer.image, layer.grid)?;
                Ok((layer, texture, sheet))
            })
            .collect::<io::Result<Vec<_>>>()?;
        let mut next = Vec::with_capacity(layers.len());
        let mut result = Vec::new();
        for (layer, texture, sheet) in prepared {
            let old = self
                .published
                .iter()
                .find(|p| p.layer.id() == layer.id() && p.layer.size() == layer.size());
            let cells = publish_rows(
                old.map(|p| (p.layer.stage().frames.as_slice(), &p.cells)),
                &layer.stage().frames,
            );
            let transforms = publish_rows(
                old.map(|p| (p.layer.stage().transforms.as_slice(), &p.transforms)),
                &layer.stage().transforms,
            );
            if layer.visible && layer.opacity > 0 {
                result.push(ArtPlane {
                    layer: layer.clone(),
                    sheet,
                    cells: cells.read_only(),
                    transforms: transforms.read_only(),
                });
            }
            next.push(Published {
                layer: layer.clone(),
                pixels: texture.clone(),
                cells,
                transforms,
            });
        }
        self.published = next;
        Ok(Some(result))
    }
    pub fn tiles(&self) -> xrack_runtime::VecModel<i64> {
        self.cells.read_only()
    }
    pub fn update(&mut self, tick: u64) -> usize {
        let mut changes = Vec::new();
        self.floor
            .sample_changed(tick, |index, frame| changes.push((index, frame)));
        self.cells.set_sorted_rows(changes)
    }
    pub fn actors(
        &mut self,
        map: &WorldMap,
        images: &Images,
        session: Option<&play::Session>,
        poses: impl IntoIterator<Item = Pose>,
    ) -> Vec<Stamp> {
        let mut out = poses
            .into_iter()
            .map(|actor| {
                let (angle, [sx, sz]) = orientation(map, actor.id, session);
                let authored;
                let sprite = if let Some(s) = session {
                    s.entity(actor.id)
                        .and_then(|e| s.runtime.app.world.get::<Flipbook>(e))
                } else {
                    authored = play::read::<Flipbook>(map, actor.id, "Flipbook");
                    authored.as_ref()
                };
                if let Some(sprite) = sprite
                    && let Some(key) = sprite.image.key()
                    && sprite.current().0.validate(sprite.grid).is_ok()
                    && let Ok(sheet) = self.sheet(images, key, sprite.grid)
                    && let Ok([w, h]) = sprite
                        .grid
                        .frame_size(sheet.inner.map(|n| n + 2 * u32::from(sprite.grid.margin)))
                {
                    let width = f64::from(sprite.width_cm) * 0.01;
                    return Stamp {
                        actor,
                        angle,
                        size: [width * sx, width * sz * f64::from(h) / f64::from(w)],
                        anchor: f64::from(sprite.anchor_y) / 100.,
                        mirror: sprite.mirror,
                        frame: i64::from(sprite.frame()),
                        sheet,
                        layer: sprite.layer,
                    };
                }
                let lift = if let Some(s) = session {
                    s.entity(actor.id).and_then(|e| {
                        s.runtime
                            .app
                            .world
                            .get::<xrack_game::platform::MovingPlatform2D>(e)
                            .copied()
                    })
                } else {
                    play::read::<xrack_game::platform::MovingPlatform2D>(
                        map,
                        actor.id,
                        "MovingPlatform2D",
                    )
                };
                if let Some(lift) = lift.filter(|v| v.enabled) {
                    let mut actor = actor;
                    actor.position[1] += f64::from(lift.offset) * 0.01;
                    actor.tint = Color(0xf7bd65ff);
                    return Stamp {
                        actor,
                        angle: 0.,
                        size: [f64::from(lift.width) * 0.01, 0.16],
                        anchor: 0.,
                        mirror: false,
                        frame: -1,
                        sheet: Sheet::default(),
                        layer: -1,
                    };
                }
                Stamp {
                    actor,
                    angle,
                    size: [0.7 * sx, 0.7 * sz],
                    anchor: 0.5,
                    mirror: false,
                    frame: -1,
                    sheet: Sheet::default(),
                    layer: 0,
                }
            })
            .collect::<Vec<_>>();
        out.sort_by(|a, b| {
            a.layer
                .cmp(&b.layer)
                .then_with(|| a.actor.position[1].total_cmp(&b.actor.position[1]))
                .then_with(|| a.actor.id.cmp(&b.actor.id))
        });
        out
    }
}

/// The two standalone AOT roots generate distinct Rust record types for the
/// same board.xr input. Keep that structural conversion in one place.
#[doc(hidden)]
#[macro_export]
macro_rules! board_projection {
    ($sheet:ident, $stamp:ident, $layer:ident, $view:ident) => {
        fn project_view(v: $crate::play::PlayerView) -> $view {
            let [left, top, w, h] = v.viewport.bounds.map(f64::from);
            let [x, z, zoom] = v.focus;
            let [ex, ey, ez] = v.rig.eye();
            let [ax, ay, az] = v.rig.center();
            $view {
                actor: i64::from(v.viewport.actor),
                left,
                top,
                w,
                h,
                x,
                z,
                zoom,
                ex,
                ey,
                ez,
                ax,
                ay,
                az,
                fov: v.rig.field_of_view(),
                span: if v.rig.perspective() {
                    0.
                } else {
                    v.rig.height()
                },
            }
        }
        $crate::board_projection!($sheet, $stamp, $layer);
    };
    ($sheet:ident, $stamp:ident, $layer:ident) => {
        fn project_layers(planes: Vec<$crate::board::ArtPlane>) -> (Vec<$layer>, Vec<$layer>) {
            let mut below = Vec::new();
            let mut above = Vec::new();
            for plane in planes {
                let art = plane.layer.stage();
                let row = $layer {
                    name: art.id.clone(),
                    sheet: project_sheet(plane.sheet),
                    alpha: f64::from(plane.layer.opacity) * 0.01,
                    cells: plane.cells,
                    transforms: plane.transforms,
                };
                if plane.layer.above() {
                    above.push(row);
                } else {
                    below.push(row);
                }
            }
            (below, above)
        }
        fn project_sheet(s: $crate::board::Sheet) -> $sheet {
            $sheet {
                pixels: s.pixels,
                columns: s.grid.columns.into(),
                rows: s.grid.rows.into(),
                gap: s.grid.spacing.into(),
                margin: s.grid.margin.into(),
                inner_w: s.inner[0].into(),
                inner_h: s.inner[1].into(),
            }
        }
        fn project_stamp(s: $crate::board::Stamp) -> $stamp {
            $stamp {
                actor: s.actor.id.into(),
                angle: s.angle,
                x: s.actor.position[0],
                z: s.actor.position[1],
                tint: s.actor.tint,
                selected: s.actor.selected,
                w: s.size[0],
                h: s.size[1],
                anchor: s.anchor,
                mirror: s.mirror,
                frame: s.frame,
                sheet: project_sheet(s.sheet),
            }
        }
    };
}

#[test]
fn a_tile_patch_keeps_unchanged_rows_and_decoded_texture_handles() -> io::Result<()> {
    use xrack_game::{
        atlas::{Grid, Strip, TileSet},
        terrain::TileBrush,
    };
    let mut map = WorldMap::new([32, 24], [32; 2])?;
    let mut set = TileSet::new(
        "map.xrtex".into(),
        Grid {
            columns: 6,
            ..Default::default()
        },
    )?;
    set.tiles[4].fallback = Strip {
        first: 4,
        frames: 2,
        ticks: 3,
    };
    map.scene.tileset = Some(set);
    let mut t = Terrain::sample([32, 24], 32, |_| 0, |_| Surface::Grass)?;
    t.paint_tiles(&[[1, 0]], Surface::Water, TileBrush::Stroke)?;
    map.scene.terrain = Some(t);
    let mut images = Images::new();
    images.insert(
        "map.xrtex".into(),
        TextureData2D::from_rgba8(6, 1, vec![255; 24]),
    );
    let mut board = Board::default();
    let sheet = board.stage(&map, &images)?.unwrap();
    let model = board.tiles();
    let id = model.row_key(1).unwrap();
    assert!(model.is_read_only());
    assert_eq!(model.row(1), Some(4));
    assert_eq!(board.update(1), 0);
    assert_eq!(board.update(3), 1);
    assert_eq!(model.row(1), Some(5));
    assert_eq!(board.update(3), 0);
    assert_eq!(board.stage(&map, &images)?.unwrap().pixels, sheet.pixels);
    assert_eq!(board.update(4), 0);
    map.scene
        .terrain
        .as_mut()
        .unwrap()
        .paint_tiles(&[[0, 1]], Surface::Rock, TileBrush::Stroke)?;
    board.stage(&map, &images)?;
    assert_eq!(model.row(32), Some(2));
    assert_eq!(board.tiles().row_key(1), Some(id));
    assert_eq!(board.update(0), 0);
    assert_eq!(model.row(1), Some(4));
    assert!(!model.set_row(1, 0));
    assert_eq!(board.update(3), 1);
    assert_eq!(board.update(0), 1);
    images.insert(
        "map.xrtex".into(),
        TextureData2D::from_rgba8(6, 1, vec![123; 24]),
    );
    assert_ne!(board.stage(&map, &images)?.unwrap().pixels, sheet.pixels);
    assert_eq!(board.tiles().row_key(1), Some(id));
    Ok(())
}

#[test]
fn layer_models_retain_cell_identity_and_keep_the_last_complete_publication() -> io::Result<()> {
    use xrack_game::terrain::TileBrush;
    let mut map = WorldMap::new([4, 3], [16; 2])?;
    map.scene.terrain = Some(Terrain::sample([4, 3], 16, |_| 0, |_| Surface::Grass)?);
    let key = "art.xrtex";
    let grid = Grid {
        columns: 2,
        ..Default::default()
    };
    let mut first = TileLayer::new("tracks".into(), key.into(), grid, [4, 3])?;
    first.paint(&[[0, 1]], TileBrush::Stroke, 0, 6)?;
    map.scene.tile_layers.push(first);
    let mut images = Images::new();
    images.insert(key.into(), TextureData2D::from_rgba8(2, 1, vec![255; 8]));
    let mut board = Board::default();
    let before = board.layers(&map, &images)?.unwrap();
    let key = before[0].cells.row_key(0);
    assert!(before[0].cells.is_read_only());
    assert!(board.layers(&map, &images)?.is_none());
    map.scene.tile_layers[0].paint(&[[3, 2]], TileBrush::Stroke, 1, 5)?;
    map.scene.tile_layers.push(TileLayer::new(
        "roof".into(),
        "missing.xrtex".into(),
        grid,
        [4, 3],
    )?);
    assert!(board.layers(&map, &images).is_err());
    assert_eq!(before[0].cells.snapshot()[11], -1);
    map.scene.tile_layers.pop();
    let after = board.layers(&map, &images)?.unwrap();
    assert_eq!(after[0].cells.row_key(0), key);
    assert_eq!(before[0].cells.snapshot()[11], 1);
    assert_eq!(after[0].transforms.snapshot()[11], 5);
    map.scene.tile_layers[0].visible = false;
    assert!(board.layers(&map, &images)?.unwrap().is_empty());
    map.scene.tile_layers[0].visible = true;
    assert_eq!(
        board.layers(&map, &images)?.unwrap()[0].cells.row_key(0),
        key
    );
    Ok(())
}
