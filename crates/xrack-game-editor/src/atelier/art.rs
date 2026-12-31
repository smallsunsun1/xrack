//! Non-destructive sprite import. Native layer IDs survive renaming and
//! reordering. Keep the source and edits separate from packed texture pages.
use super::{blob, digest, folder, publish, read};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path as FilePath,
};
use xrack_game::art2d::*;
use xrack_resources::layered::{self, Artwork, Cel, Direction, Mode};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Override {
    pub material: Option<super::material::Surface>,
    pub material_file: Option<String>,
    /// Coordinate basis at edit time. Resize handles are applied to a copy.
    pub basis: [u32; 2],
    pub pivot: Option<Point>,
    pub sockets: BTreeMap<String, Attachment>,
    pub collision: Option<Vec<Contour>>,
    pub skin: Option<Skin>,
    pub visible: Option<bool>,
    /// Non-destructive source layer opacity, before cel and parent opacity.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opacity: Option<u8>,
}
impl Override {
    pub fn resized(&self, size: [u32; 2]) -> Result<Self> {
        Image::byte_count(size)?;
        let mut copy = self.clone();
        if self.basis == [0, 0] || self.basis == size {
            copy.basis = size;
            return Ok(copy);
        }
        Image::byte_count(self.basis)?;
        let scale = Transform::trs(
            [0.; 2],
            0.,
            std::array::from_fn(|i| size[i] as f32 / self.basis[i] as f32),
        );
        copy.pivot = copy.pivot.map(|p| scale.map(p));
        for socket in copy.sockets.values_mut() {
            socket.at = scale.map(socket.at);
        }
        if let Some(polys) = &mut copy.collision {
            for p in polys {
                *p = p.transform(scale);
            }
        }
        if let Some(rig) = &mut copy.skin {
            for p in &mut rig.mesh.points {
                *p = scale.map(*p);
            }
            for c in &mut rig.motion.constraints {
                c.target = scale.map(c.target);
                c.pole = scale.map(c.pole);
            }
            for joint in &mut rig.joints {
                if joint.parent.is_none() {
                    joint.rest = joint.rest.then(scale);
                }
            }
            for shape in &mut rig.shapes {
                for p in &mut shape.delta {
                    *p = scale.vector(*p);
                }
            }
            rig.validate()?;
        }
        copy.basis = size;
        Ok(copy)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Recipe {
    pub wardrobes: BTreeMap<String, Wardrobe>,
    pub layers: BTreeMap<String, Override>,
    pub settings: AtlasSettings,
    /// Flatten on the build machine for exact supported blend compositing.
    pub flatten: bool,
    pub automatic_collision: bool,
}
#[derive(Clone, Debug)]
pub struct Project {
    pub base: std::path::PathBuf,
    pub source: Artwork,
    pub recipe: Recipe,
}

fn message(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn source(bytes: &[u8]) -> Result<Artwork> {
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Artwork::decode(bytes).map_err(message);
    }
    let image = xrack_assets::decode_png(bytes)?;
    Image::byte_count(image.size)?;
    let layer = layered::Layer {
        name: "Image".into(),
        key: "image".into(),
        parent: None,
        opacity: 255,
        visible: true,
        blend: Mode::Normal,
        group: false,
    };
    let cel = Cel {
        layer: 0,
        at: [0, 0],
        order: 0,
        size: image.size,
        opacity: 255,
        rgba: image.rgba.into(),
    };
    Ok(Artwork {
        size: image.size,
        layers: vec![layer],
        frames: vec![layered::Frame {
            millis: 100,
            cels: vec![cel],
        }],
        ..Default::default()
    })
}
#[derive(Debug, Default, PartialEq)]
pub struct Changes {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub resized: Vec<String>,
    pub retained: usize,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectFile {
    source: String,
    recipe: Recipe,
}
pub(super) fn sibling(file: &FilePath, name: &str) -> Result<std::path::PathBuf> {
    let entry = FilePath::new(name);
    if entry.components().count() != 1
        || !matches!(
            entry.components().next(),
            Some(std::path::Component::Normal(_))
        )
        || name.contains(['/', char::from(92), ':'])
        || file.file_name() == entry.file_name()
    {
        return Err("Sprite source must be a separate file beside the project".into());
    }
    let path = folder(file).join(name);
    if path.is_symlink() {
        return Err("Choose a local sprite source".into());
    }
    Ok(path)
}
impl Project {
    pub fn open(path: &FilePath, recipe: Recipe) -> Result<Self> {
        let mut project = Self::import(&read(path, 256 << 20)?, recipe)?;
        project.base = path.to_owned();
        Ok(project)
    }
    pub fn import(bytes: &[u8], recipe: Recipe) -> Result<Self> {
        Ok(Self {
            source: source(bytes)?,
            base: "./untitled.xrsprite".into(),
            recipe,
        })
    }
    pub fn reimport(&mut self, bytes: &[u8]) -> Result<Changes> {
        let next = source(bytes)?;
        let ids = |source: &Artwork| {
            let mut size = BTreeMap::new();
            for frame in &source.frames {
                for cel in &frame.cels {
                    if let Some(layer) = source.layers.get(cel.layer) {
                        size.entry(layer.key.clone()).or_insert(cel.size);
                    }
                }
            }
            size
        };
        let old = ids(&self.source);
        let updated = ids(&next);
        let mut changes = Changes::default();
        for (name, &size) in &updated {
            if let Some(before) = old.get(name) {
                if *before != size {
                    changes.resized.push(name.clone());
                }
                if let Some(edits) = self.recipe.layers.get(name) {
                    edits.resized(size)?;
                    changes.retained += 1;
                }
            } else {
                changes.added.push(name.clone());
            }
        }
        changes.removed = old
            .keys()
            .filter(|k| !updated.contains_key(*k))
            .cloned()
            .collect();
        // Overrides for missing layers remain available if a later import restores them.
        self.source = next;
        Ok(changes)
    }
    pub fn cel(&self, frame: usize, key: &str) -> Result<&Cel> {
        self.source
            .frames
            .get(frame)
            .and_then(|f| {
                f.cels.iter().find(|c| {
                    self.source
                        .layers
                        .get(c.layer)
                        .is_some_and(|l| l.key == key)
                })
            })
            .ok_or_else(|| format!("No source pixels for layer '{key}' at frame {frame}"))
    }
    pub fn edit(&mut self, frame: usize, key: &str) -> Result<&mut Override> {
        let size = self.cel(frame, key)?.size;
        let overlay = self.recipe.layers.entry(key.into()).or_default();
        if overlay.basis != size {
            *overlay = overlay.resized(size)?;
        }
        Ok(overlay)
    }
    pub fn bind(
        &mut self,
        frame: usize,
        key: &str,
        grid: Option<[u32; 2]>,
        joints: Vec<Joint>,
        softness: f32,
    ) -> Result<()> {
        let cel = self.cel(frame, key)?;
        let mesh = if let Some(cells) = grid {
            Mesh::grid(cel.size.map(|x| x as f32), cells)?
        } else {
            Mesh::from_alpha(
                &Image::new(cel.size, cel.rgba.to_vec())?,
                self.recipe.settings.threshold,
            )?
        };
        let size = cel.size;
        let mut overlay = self
            .recipe
            .layers
            .get(key)
            .cloned()
            .unwrap_or_default()
            .resized(size)?;
        let skin = match &overlay.skin {
            Some(previous) if previous.joints == joints => previous.remesh(mesh, softness)?,
            _ => Skin::bind(mesh, joints, softness)?,
        };
        overlay.skin = Some(skin);
        self.recipe.layers.insert(key.to_owned(), overlay);
        Ok(())
    }
    pub fn paint(&mut self, frame: usize, key: &str, brush: &BrushStroke) -> Result<usize> {
        let skin = self
            .edit(frame, key)?
            .skin
            .as_mut()
            .ok_or("Bind the layer before painting")?;
        match brush {
            BrushStroke::Weight {
                joint,
                center,
                radius,
                amount,
                locked,
            } => skin.paint(*joint, *center, *radius, *amount, locked),
            BrushStroke::Shape {
                name,
                center,
                radius,
                offset,
            } => skin.sculpt(name, *center, *radius, *offset),
        }
    }
    pub fn save_document(&self, path: &FilePath, source: &str) -> Result<()> {
        let input = sibling(path, source)?;
        if !input.is_file() {
            return Err(format!("Missing image {}", input.display()));
        }
        let mut recipe = self.recipe.clone();
        for layer in recipe.layers.values_mut() {
            if let Some(mut m) = layer.surface(&self.base)? {
                m.relocate(&self.base, folder(path))?;
                if layer.material_file.is_some() {
                    if folder(&self.base).canonicalize().ok() != folder(path).canonicalize().ok() {
                        layer.material_file = Some(blob(
                            folder(path),
                            "xrm2d",
                            &serde_json::to_vec(&m).map_err(message)?,
                        )?);
                    }
                } else {
                    layer.material = Some(m);
                }
            }
        }
        let document = ProjectFile {
            source: source.to_owned(),
            recipe,
        };
        let data = serde_json::to_vec_pretty(&document).map_err(message)?;
        if data.len() > 64 << 20 {
            return Err("Sprite project exceeds 64 MiB".into());
        }
        publish(path, &data)
    }
    pub fn open_document(path: &FilePath) -> Result<(Self, std::path::PathBuf)> {
        let document: ProjectFile =
            serde_json::from_slice(&read(path, 64 << 20)?).map_err(message)?;
        let source = sibling(path, &document.source)?;
        Ok((Self::open(&source, document.recipe)?, source))
    }
    pub fn build(&self) -> Result<Bundle> {
        let mut pack = Packing::default();
        let warnings = self.source.warnings.clone();
        let mut exposures = Vec::new();
        let overridden = self.visible();
        if self.recipe.flatten && self.recipe.layers.values().any(|v| v.skin.is_some()) {
            return Err("Disable flattening to keep skinned layers in the book".into());
        }
        for (n, frame) in overridden.frames.iter().enumerate() {
            let mut parts = Vec::new();
            let guides = guides(&self.source, n);
            if self.recipe.flatten {
                let image = overridden.composite(n).map_err(message)?;
                let sprite = pack.insert(self, "composite", n, overridden.size, &image)?;
                parts.push(Part {
                    sprite,
                    layer: "composite".into(),
                    origin: [0.; 2],
                    opacity: 1.,
                    blend: Blend::Alpha,
                });
            } else {
                for cel in &frame.cels {
                    let layer = overridden
                        .layers
                        .get(cel.layer)
                        .ok_or("Missing cel layer")?;
                    let sprite = pack.insert(self, &layer.key, n, cel.size, &cel.rgba)?;
                    let opacity = opacity(&overridden, cel)?;
                    let blend = match layer.blend {
                        Mode::Normal => Blend::Alpha,
                        Mode::Multiply => Blend::Multiply,
                        Mode::Add => Blend::LinearDodge,
                        Mode::Screen => Blend::Screen,
                        Mode::Overlay => Blend::Overlay,
                        Mode::Difference => Blend::Difference,
                        Mode::Subtract => Blend::Subtract,
                        Mode::Darken => Blend::Darken,
                        Mode::Lighten => Blend::Lighten,
                    };
                    parts.push(Part {
                        layer: layer.key.clone(),
                        sprite,
                        origin: cel.at.map(|v| v as f32),
                        opacity,
                        blend,
                    });
                }
            }
            exposures.push(Exposure {
                millis: frame.millis,
                parts,
                guides,
            });
        }
        let mut settings = self.recipe.settings;
        if !pack.rigs.is_empty() {
            settings.trim = false;
        }
        let mut atlas = Atlas::pack(&pack.inputs, settings)?;
        let materials = atlas.pack_surfaces(pack.maps, settings.padding)?;
        let book = Book {
            materials,
            wardrobes: self.recipe.wardrobes.clone(),
            baked: None,
            canvas: self.source.size,
            pages: descriptors(&atlas),
            sprites: atlas.frames.clone(),
            exposures,
            sequences: sequences(&self.source)?,
            rigs: pack.rigs,
        };
        book.validate()?;
        Ok(Bundle {
            book,
            atlas,
            warnings,
        })
    }
    fn visible(&self) -> Artwork {
        let mut src = self.source.clone();
        for l in &mut src.layers {
            if let Some(show) = self.recipe.layers.get(&l.key).and_then(|v| v.visible) {
                l.visible = show;
            }
            if let Some(opacity) = self.recipe.layers.get(&l.key).and_then(|v| v.opacity) {
                l.opacity = opacity;
            }
        }
        src
    }
}

pub enum BrushStroke {
    Weight {
        joint: u16,
        center: Point,
        radius: f32,
        amount: f32,
        locked: BTreeSet<u16>,
    },
    Shape {
        name: String,
        center: Point,
        radius: f32,
        offset: Point,
    },
}

fn opacity(source: &Artwork, cel: &Cel) -> Result<f32> {
    let mut layer = Some(cel.layer);
    let mut opacity = cel.opacity as f32 / 255.;
    for _ in 0..=64 {
        let Some(i) = layer else { return Ok(opacity) };
        let l = source.layers.get(i).ok_or("Missing parent")?;
        if !l.visible {
            return Ok(0.);
        }
        opacity *= l.opacity as f32 / 255.;
        layer = l.parent;
    }
    Err("Layer cycle".into())
}

fn guides(source: &Artwork, n: usize) -> BTreeMap<String, Guide> {
    let mut active = BTreeMap::new();
    for key in source.slices.iter().filter(|k| k.frame as usize <= n) {
        let last = active.entry(&key.name).or_insert(key);
        if key.frame >= last.frame {
            *last = key;
        }
    }
    active
        .into_iter()
        .filter(|(_, s)| !s.size.contains(&0))
        .map(|(name, s)| {
            (
                name.clone(),
                Guide {
                    rect: [s.at[0], s.at[1], s.size[0] as i32, s.size[1] as i32],
                    pivot: s.pivot,
                    center: s.center,
                },
            )
        })
        .collect()
}
fn sequences(source: &Artwork) -> Result<BTreeMap<String, Sequence>> {
    let mut names = BTreeMap::new();
    for tag in &source.tags {
        let mut frames = (u32::from(tag.from)..=u32::from(tag.to)).collect::<Vec<_>>();
        if matches!(
            tag.direction,
            Direction::Reverse | Direction::PingPongReverse
        ) {
            frames.reverse();
        }
        if frames.len() > 2
            && matches!(
                tag.direction,
                Direction::PingPong | Direction::PingPongReverse
            )
        {
            let back = frames[1..frames.len() - 1]
                .iter()
                .copied()
                .rev()
                .collect::<Vec<_>>();
            frames.extend(back);
        }
        if names
            .insert(
                tag.name.clone(),
                Sequence {
                    frames,
                    cycles: u32::from(tag.repeat),
                },
            )
            .is_some()
        {
            return Err(format!("Duplicate animation tag '{}'", tag.name));
        }
    }
    names.entry("default".into()).or_insert_with(|| Sequence {
        frames: (0..source.frames.len() as u32).collect(),
        cycles: 0,
    });
    Ok(names)
}

#[derive(Default)]
struct Packing {
    maps: BTreeMap<String, SurfaceMaps>,
    by_content: BTreeMap<(String, [u32; 2], String), String>,
    inputs: Vec<SpriteInput>,
    rigs: BTreeMap<String, Skin>,
    bytes: usize,
}
impl Packing {
    fn insert(
        &mut self,
        project: &Project,
        key: &str,
        source_frame: usize,
        size: [u32; 2],
        rgba: &[u8],
    ) -> Result<FrameKey> {
        let identity = (key.to_owned(), size, digest(rgba));
        if let Some(name) = self.by_content.get(&identity) {
            return Ok(name.clone());
        }
        let n = self.inputs.len();
        self.bytes = self
            .bytes
            .checked_add(rgba.len())
            .filter(|&v| v <= 256 << 20)
            .ok_or("Source atlas exceeds 256 MiB")?;
        if n >= 8192 {
            return Err("Too many sprite frames".into());
        }
        // Packing may reorder layers by dimensions. Keys stay tied to the
        // source layer and its first exposure of this distinct image.
        let base = if key.len() <= 478 {
            key.to_owned()
        } else {
            format!("layer-{}", digest(key.as_bytes()))
        };
        let name = format!("{base}@{source_frame}");
        let mut src = SpriteInput::centered(&name, Image::new(size, rgba.to_vec())?);
        if let Some(edit) = project.recipe.layers.get(key) {
            let scaled = edit.resized(size)?;
            if let Some(paint) = edit.surface(&project.base)? {
                self.maps
                    .insert(name.clone(), paint.resolve(&project.base, size)?);
            }
            if let Some(p) = scaled.pivot {
                src.pivot = p;
            }
            src.sockets = scaled.sockets;
            src.collision = scaled.collision;
            if let Some(skin) = scaled.skin {
                self.rigs.insert(name.clone(), skin);
            }
        }
        if src.collision.is_none() && !project.recipe.automatic_collision {
            src.collision = Some(vec![]);
        }
        self.inputs.push(src);
        self.by_content.insert(identity, name.clone());
        Ok(name)
    }
}
pub fn descriptors(atlas: &Atlas) -> Vec<SheetPage> {
    atlas
        .pages
        .iter()
        .enumerate()
        .map(|(n, p)| SheetPage {
            file: format!("page-{n}.png"),
            size: p.pixels.size(),
        })
        .collect()
}

pub struct Bundle {
    pub book: Book,
    pub atlas: Atlas,
    pub warnings: Vec<String>,
}
impl Bundle {
    /// The index and external image pages can be packaged independently.
    pub fn write(&self, index: &FilePath) -> Result<Book> {
        let book = self.publish_pages(folder(index))?;
        publish(index, &book.encode()?)?;
        Ok(book)
    }
    pub fn publish_pages(&self, dir: &FilePath) -> Result<Book> {
        self.book.validate()?;
        if self.book.pages.len() != self.atlas.pages.len() || self.atlas.frames != self.book.sprites
        {
            return Err("Atlas does not match the book".into());
        }
        let mut book = self.book.clone();
        for (p, src) in book.pages.iter_mut().zip(&self.atlas.pages) {
            if src.pixels.size() != p.size {
                return Err("Atlas page dimensions changed".into());
            }
            let mut png = Vec::new();
            xrack_assets::write_rgba_png(&mut png, p.size, src.pixels.pixels())?;
            p.file = blob(dir, "png", &png)?;
        }

        Ok(book)
    }
    pub fn open(index: &FilePath) -> Result<Self> {
        let book = Book::decode(&read(index, 64 << 20)?)?;
        let atlas = book.load(|page| {
            let bytes = read(&folder(index).join(&page.file), 80 << 20)?;
            if format!("{}.png", digest(&bytes)) != page.file {
                return Err("Atlas page checksum mismatch".into());
            }
            let raster = xrack_assets::decode_png(&bytes)?;
            Image::new(raster.size, raster.rgba)
        })?;
        Ok(Self {
            book,
            atlas,
            warnings: vec![],
        })
    }
}

impl Project {
    /// Bind alternative source layers to a slot. Keep the layers in the atlas
    /// but hide their independent stack entries, so only the chosen item draws.
    pub fn wardrobe(
        &mut self,
        body: &str,
        bone: &str,
        slot: &str,
        variants: &[(String, String)],
        socket: Option<String>,
        order: i32,
    ) -> Result<()> {
        if variants.is_empty() || variants.len() > 256 || slot.is_empty() {
            return Err("Choose one or more wardrobe alternatives".into());
        }
        let mut next = self.clone();
        let base = self.build()?;
        let mut choices = BTreeMap::new();
        for (label, layer) in variants {
            if layer == body || label.is_empty() {
                return Err("Choose a separate accessory layer".into());
            }
            let part = base
                .book
                .exposures
                .iter()
                .flat_map(|f| &f.parts)
                .find(|p| &p.layer == layer)
                .ok_or("Missing accessory")?;
            if choices.insert(label.clone(), part.sprite.clone()).is_some() {
                return Err("Duplicate accessory name".into());
            }
            next.recipe.layers.entry(layer.clone()).or_default().visible = Some(false);
        }
        let rack = next.recipe.wardrobes.entry(body.to_owned()).or_default();
        rack.library.slots.insert(
            slot.to_owned(),
            Slot {
                bone: bone.into(),
                socket,
                default: variants[0].0.clone(),
                variants: choices,
                order,
            },
        );
        for (label, _) in variants {
            let look = rack.looks.entry(label.clone()).or_default();
            rack.library
                .dress(look, [(slot.to_string(), label.clone())])?;
        }
        rack.active = Some(variants[0].0.clone());
        next.build()?;
        self.recipe = next.recipe;
        Ok(())
    }
}
