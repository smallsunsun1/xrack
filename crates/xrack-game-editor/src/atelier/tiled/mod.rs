//! Read Tiled JSON/TMX, bake packed external pages and stream signed regions.
use super::{
    art::{Bundle, descriptors},
    blob, digest, folder, publish, read,
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path as FsPath, PathBuf},
};
use xrack_game::art2d::*;
mod brushes;
mod objects;
mod sectors;
pub use brushes::Brushes;
pub use sectors::{LightRevision, Partitions};
mod tileset;

type Properties = BTreeMap<String, Value>;
fn items<'a>(v: &'a Value, key: &str) -> Result<&'a [Value]> {
    match &v[key] {
        Value::Null => Ok(&[]),
        Value::Array(a) => Ok(a),
        _ => Err(format!("Expected array for '{key}'")),
    }
}
fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}
fn number(v: &Value, key: &str, default: f32) -> Result<f32> {
    if v[key].is_null() {
        return Ok(default);
    }
    v[key]
        .as_f64()
        .map(|v| v as f32)
        .filter(|v| v.abs() <= 1e7)
        .ok_or_else(|| format!("Invalid coordinate '{key}'"))
}
fn int(v: &Value, key: &str, default: i32) -> Result<i32> {
    if v[key].is_null() {
        return Ok(default);
    }
    v[key]
        .as_i64()
        .and_then(|v| i32::try_from(v).ok())
        .ok_or_else(|| format!("Invalid integer '{key}'"))
}
fn id(v: &Value, key: &str) -> Result<u32> {
    v[key]
        .as_u64()
        .and_then(|v| u32::try_from(v).ok())
        .ok_or_else(|| format!("Missing or invalid '{key}'"))
}
fn xy(v: &Value) -> Result<Point> {
    Ok([number(v, "x", 0.)?, number(v, "y", 0.)?])
}
fn size(v: &Value) -> Result<Point> {
    Ok([number(v, "width", 0.)?, number(v, "height", 0.)?])
}
fn properties(v: &Value) -> Result<Properties> {
    let mut props = BTreeMap::new();
    for row in items(v, "properties")? {
        let name = text(row, "name");
        if name.is_empty()
            || props
                .insert(name.to_owned(), row["value"].clone())
                .is_some()
        {
            return Err("Invalid or duplicate custom property".into());
        }
    }
    Ok(props)
}
fn tint(value: &str) -> Result<[f32; 4]> {
    if value.is_empty() {
        return Ok([1.; 4]);
    }
    let s = value.trim_start_matches('#');
    if !matches!(s.len(), 6 | 8) || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Invalid Tiled tint".into());
    }
    let rgb = u32::from_str_radix(s, 16).map_err(|e| e.to_string())?;
    let [a, r, g, b] = rgb.to_be_bytes();
    Ok([r, g, b, if s.len() == 8 { a } else { 255 }].map(|v| v as f32 / 255.))
}
fn resolve(root: &FsPath, dir: &FsPath, url: &str) -> Result<PathBuf> {
    let file = dir
        .join(url)
        .canonicalize()
        .map_err(|e| format!("Cannot locate '{url}': {e}"))?;
    if !file.starts_with(root) || !file.is_file() {
        return Err(format!("Asset '{url}' is outside the project"));
    }
    Ok(file)
}
fn document(path: &FsPath) -> Result<Value> {
    let bytes = match path.extension().and_then(|v| v.to_str()) {
        Some("tmx" | "tsx" | "tx") => xrack_resources::normalize_tiled_xml(path)?.into_bytes(),
        _ => read(path, 64 << 20)?,
    };
    serde_json::from_slice(&bytes).map_err(|e| e.to_string())
}

pub struct Imported {
    pub partitions: Partitions,
    pub index: WorldIndex,
    pub map: WorldMap,
    pub images: Vec<SpriteInput>,
    pub surfaces: BTreeMap<String, SurfaceMaps>,
    pub warnings: Vec<String>,
}
impl Imported {
    /// For JSON with inlined tile metadata. Texture bytes can be supplied
    /// separately by a game that already has a library of matching IDs.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > 64 << 20 {
            return Err("Map is too large".into());
        }
        Self::build(
            serde_json::from_slice(bytes).map_err(|e| e.to_string())?,
            None,
        )
    }
    pub fn open(root: &FsPath, path: &FsPath) -> Result<Self> {
        let root = root.canonicalize().map_err(|e| e.to_string())?;
        let path = path.canonicalize().map_err(|e| e.to_string())?;
        if !path.starts_with(&root) {
            return Err("Map is outside its project".into());
        }
        let mut data = document(&path)?;
        objects::expand(&mut data, &root, folder(&path))?;
        let mut result = Self::build(data, Some((&root, folder(&path))))?;
        for warning in &mut result.warnings {
            *warning = format!(
                "{} — {warning}",
                path.file_name().unwrap_or_default().to_string_lossy()
            );
        }
        Ok(result)
    }
    fn build(data: Value, paths: Option<(&FsPath, &FsPath)>) -> Result<Self> {
        let projection = Projection::new(&data)?;
        let mut images = vec![];
        let mut surfaces = BTreeMap::new();
        let palette =
            tileset::palette(&data, projection.layout, paths, &mut images, &mut surfaces)?;
        let index = WorldIndex {
            irradiance: vec![],
            strips: vec![],
            layout: projection.layout,
            palette,
            layers: vec![],
            landmarks: vec![],
            chunks: vec![],
            atlas: None,
            light_map: None,
            lights: Default::default(),
            properties: properties(&data)?,
        };
        let mut state = Reader {
            paths,
            projection,
            import: Self {
                partitions: Default::default(),
                map: index.world()?,
                index,
                images,
                surfaces,
                warnings: vec![],
            },
            count: 0,
            keys: BTreeSet::new(),
        };
        let root = MapLayer {
            key: 0,
            order: 0,
            name: String::new(),
            visible: true,
            offset: [0.; 2],
            parallax: [1.; 2],
            parallax_origin: [
                number(&data, "parallaxoriginx", 0.)?,
                number(&data, "parallaxoriginy", 0.)?,
            ],
            blend: Blend::Alpha,
            image: None,
            tint: [1.; 4],
            properties: BTreeMap::new(),
        };
        state.layers(&data, &root, 0)?;
        state.import.index.world()?;
        Ok(state.import)
    }
    pub fn sprites(&self, settings: AtlasSettings) -> Result<Bundle> {
        let mut atlas = Atlas::pack(&self.images, settings)?;
        let materials = atlas.pack_surfaces(self.surfaces.clone(), settings.padding)?;
        let book = Book {
            materials,
            wardrobes: BTreeMap::new(),
            baked: None,
            canvas: self.index.layout.size.map(|x| x as u32),
            pages: descriptors(&atlas),
            sprites: atlas.frames.clone(),
            exposures: vec![Exposure {
                millis: 100,
                parts: vec![],
                guides: BTreeMap::new(),
            }],
            sequences: BTreeMap::new(),
            rigs: BTreeMap::new(),
        };
        book.validate()?;
        Ok(Bundle {
            book,
            atlas,
            warnings: vec![],
        })
    }
    pub fn write(&self, path: &FsPath, settings: AtlasSettings) -> Result<WorldIndex> {
        self.write_lit(path, settings, None)
    }
    pub fn write_lit(
        &self,
        path: &FsPath,
        settings: AtlasSettings,
        lighting: Option<&LightMap>,
    ) -> Result<WorldIndex> {
        let mut index = self.index.clone();
        index.light_map = None;
        index.palette = self.map.palette.clone();
        index.layout = self.map.layout;
        index.chunks.clear();
        let dir = folder(path);
        index.chunks = self.partitions.publish(&self.map, dir)?;
        if !self.images.is_empty() {
            let bundle = self.sprites(settings)?;
            let book = bundle.publish_pages(dir)?;
            index.lights.validate(book.pages.len())?;
            index.atlas = Some(blob(dir, "xratlas", &book.encode()?)?);
        }
        self.publish_pages(dir, &mut index)?;
        if let Some(page) = lighting.or(self.valid_base()?) {
            let data = page.encode(index.light_key()?)?;
            index.light_map = Some(blob(dir, "xrlight", &data)?);
        }
        let data = serde_json::to_vec(&index).map_err(|e| e.to_string())?;
        WorldIndex::decode(&data)?;
        publish(path, &data)?;
        Ok(index)
    }
}

pub struct Disk {
    dir: PathBuf,
    names: BTreeMap<Region, String>,
    index: WorldIndex,
    path: PathBuf,
}
impl Disk {
    pub fn open(path: &FsPath) -> Result<(WorldMap, Self)> {
        let index = WorldIndex::decode(&read(path, 32 << 20)?)?;
        let map = index.world()?;
        let store = Self {
            dir: folder(path).to_owned(),
            names: index.chunks.iter().cloned().collect(),
            index,
            path: path.to_owned(),
        };
        Ok((map, store))
    }
    pub fn index(&self) -> &WorldIndex {
        &self.index
    }
    pub fn flush(&mut self, map: &mut WorldMap) -> Result<()> {
        map.save(self)?;
        let mut index = self.index.clone();
        index.layout = map.layout;
        index.palette = map.palette.clone();
        index.chunks = self.names.iter().map(|(&k, n)| (k, n.clone())).collect();
        if index.light_map.is_some() && index.light_key()? != self.index.light_key()? {
            index.light_map = None;
        }
        index.retain_current_pages()?;
        let json = serde_json::to_vec(&index).map_err(|e| e.to_string())?;
        WorldIndex::decode(&json)?;
        publish(&self.path, &json)?;
        self.index = index;
        Ok(())
    }
}
impl ChunkStore for Disk {
    fn load(&mut self, key: Region) -> Result<Option<Vec<u8>>> {
        self.names
            .get(&key)
            .map(|name| {
                let data = read(&self.dir.join(name), 1 << 20)?;
                if format!("{}.xrchunk", digest(&data)) != *name {
                    return Err("Tile region checksum mismatch".into());
                }
                Ok(data)
            })
            .transpose()
    }
    fn save(&mut self, key: Region, data: &[u8]) -> Result<()> {
        self.names.insert(key, blob(&self.dir, "xrchunk", data)?);
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct Projection {
    layout: Layout,
    even: bool,
    stagger: Option<bool>,
}
impl Projection {
    fn new(v: &Value) -> Result<Self> {
        let [w, h] = [id(v, "tilewidth")? as f32, id(v, "tileheight")? as f32];
        let (mut origin, mut hex_side, mut stagger) = ([w * 0.5, h * 0.5], None, None);
        let even = text(v, "staggerindex") == "even";
        let kind = match text(v, "orientation") {
            "orthogonal" => GridKind::Orthogonal,
            "isometric" => {
                origin[0] = int(v, "height", 0)?.max(0) as f32 * w * 0.5;
                GridKind::Isometric
            }
            form @ ("hexagonal" | "staggered") => {
                if !matches!(text(v, "staggerindex"), "odd" | "even") {
                    return Err("Expected odd or even stagger index".into());
                }
                let rows = match text(v, "staggeraxis") {
                    "y" => true,
                    "x" => false,
                    _ => return Err("Missing Tiled stagger axis".into()),
                };
                if even {
                    let i = usize::from(!rows);
                    origin[i] *= 2.;
                }
                if form == "staggered" {
                    stagger = Some(rows);
                    GridKind::Isometric
                } else {
                    hex_side = Some(id(v, "hexsidelength")? as f32);
                    if rows {
                        GridKind::HexPointy
                    } else {
                        GridKind::HexFlat
                    }
                }
            }
            _ => return Err("Unknown Tiled map orientation".into()),
        };
        let layout = Layout {
            origin,
            size: [w, h],
            kind,
            hex_side,
        };
        layout.validate()?;
        Ok(Self {
            layout,
            even,
            stagger,
        })
    }
    fn cell(self, x: i32, y: i32) -> Result<Cell> {
        if x.unsigned_abs() > 4_194_303 || y.unsigned_abs() > 4_194_303 {
            return Err("Map cell outside supported coordinate range".into());
        }
        let half = |i: i32| (i + i32::from(self.even)).div_euclid(2);
        Ok(match self.stagger {
            Some(true) => [x + y - half(y), half(y) - x],
            Some(false) => [y + x - half(x), y - half(x)],
            None => match self.layout.kind {
                GridKind::HexPointy => [x - half(y), y],
                GridKind::HexFlat => [x, y - half(x)],
                _ => [x, y],
            },
        })
    }
    fn tile(self, gid: u32) -> Option<Tile> {
        let id = gid & 0x0fff_ffff;
        if id == 0 {
            return None;
        }
        let flip = (gid >> 31) as u8 | (((gid >> 30) as u8 & 1) << 1);
        let diagonal = (gid >> 29) as u8 & 1;
        let transform = if self.layout.hex() {
            flip | ((diagonal + 2 * ((gid >> 28) as u8 & 1)) << 3)
        } else {
            flip | (diagonal << 2)
        };
        Some(Tile {
            id,
            transform,
            damage: 0,
        })
    }
}

struct Reader<'a> {
    paths: Option<(&'a FsPath, &'a FsPath)>,
    projection: Projection,
    import: Imported,
    count: usize,
    keys: BTreeSet<i32>,
}
impl Reader<'_> {
    fn layers(&mut self, parent: &Value, base: &MapLayer, depth: usize) -> Result<()> {
        if depth > 64 {
            return Err("Layer nesting exceeds 64 levels".into());
        }
        for row in items(parent, "layers")? {
            let order = self.import.index.layers.len() as i32;
            if order >= 4096 {
                return Err("Too many map layers".into());
            }
            let key = int(row, "id", -(1 + order))?;
            let mut color = tint(text(row, "tintcolor"))?;
            color[3] *= number(row, "opacity", 1.)?;
            let name = text(row, "name");
            let blend = match text(row, "mode") {
                "normal" | "" => base.blend,
                "multiply" => Blend::Multiply,
                "screen" => Blend::Screen,
                "add" => Blend::Add,
                "overlay" => Blend::Overlay,
                "darken" => Blend::Darken,
                "lighten" => Blend::Lighten,
                "difference" => Blend::Difference,
                "subtract" => Blend::Subtract,
                mode => {
                    self.import.warnings.push(format!("Layer '{name}' ({key}) uses unsupported mode '{mode}'. Imported with parent blending."));
                    base.blend
                }
            };
            if text(row, "type") == "group" && blend != Blend::Alpha {
                self.import.warnings.push(format!("Group '{name}' ({key}) uses stacked blending. Mode is applied to children individually."));
            }
            let mut layer = MapLayer {
                key,
                blend,
                image: None,
                parallax_origin: base.parallax_origin,
                order,
                name: text(row, "name").to_owned(),
                visible: base.visible && row["visible"].as_bool().unwrap_or(true),
                tint: std::array::from_fn(|i| color[i] * base.tint[i]),
                offset: [
                    base.offset[0] + number(row, "offsetx", 0.)?,
                    base.offset[1] + number(row, "offsety", 0.)?,
                ],
                parallax: [
                    base.parallax[0] * number(row, "parallaxx", 1.)?,
                    base.parallax[1] * number(row, "parallaxy", 1.)?,
                ],
                properties: properties(row)?,
            };
            match text(row, "type") {
                "group" => {
                    self.layers(row, &layer, depth + 1)?;
                    continue;
                }
                "imagelayer" => {
                    let url = text(row, "image");
                    let Some((root, dir)) = self.paths.filter(|_| !url.is_empty()) else {
                        self.import.warnings.push(format!(
                            "Image layer '{name}' ({key}) needs a file-backed image source."
                        ));
                        continue;
                    };
                    let mut pixels = tileset::load(root, dir, url)?;
                    let total = self
                        .import
                        .images
                        .iter()
                        .map(|v| v.image.pixels().len())
                        .sum::<usize>();
                    if total.saturating_add(pixels.pixels().len()) > 256 << 20 {
                        return Err("Map images exceed decoded budget".into());
                    }
                    if let Some(value) = row["transparentcolor"].as_str() {
                        let color = tint(value)?.map(|t| (t * 255.).round() as u8);
                        let [w, h] = pixels.size();
                        for y in 0..h {
                            for x in 0..w {
                                if pixels.get([x, y])[..3] == color[..3] {
                                    pixels.put([x, y], [0; 4]);
                                }
                            }
                        }
                    }
                    let frame = format!("image-{key}");
                    let mut input = SpriteInput::centered(&frame, pixels);
                    input.collision = Some(vec![]);
                    self.import.images.push(input);
                    layer.image = Some(MapImage {
                        frame,
                        repeat: [row["repeatx"] == true, row["repeaty"] == true],
                    });
                }
                "tilelayer" => {
                    let mut occupied = BTreeSet::new();
                    if row["chunks"].is_null() {
                        self.chunk(key, row, row, false, &mut occupied)?;
                    } else {
                        for chunk in items(row, "chunks")? {
                            self.chunk(key, row, chunk, true, &mut occupied)?;
                        }
                    }
                }
                "objectgroup" => {
                    for marker in items(row, "objects")? {
                        let class = if text(marker, "class").is_empty() {
                            text(marker, "type")
                        } else {
                            text(marker, "class")
                        };
                        let mut at = xy(marker)?;
                        if self.import.index.layout.kind == GridKind::Isometric
                            && self.projection.stagger.is_none()
                        {
                            let layout = self.projection.layout;
                            let [x, y] = at;
                            at = [
                                layout.origin[0] + (x - y) * layout.size[0] * 0.5 / layout.size[1],
                                (x + y) * 0.5,
                            ];
                        }
                        self.import.index.landmarks.push(Landmark {
                            shape: objects::shape(marker, self.projection)?,
                            visible: marker["visible"].as_bool().unwrap_or(true),
                            template: marker["xr_template"].as_str().map(str::to_owned),
                            projection: objects::basis(marker, self.projection),
                            layer: key,
                            id: id(marker, "id")?,
                            name: text(marker, "name").to_owned(),
                            class: class.to_owned(),
                            at,
                            size: size(marker)?,
                            angle: number(marker, "rotation", 0.)?.to_radians(),
                            properties: properties(marker)?,
                        });
                    }
                }
                _ => {
                    self.import
                        .warnings
                        .push(format!("Skipped non-tile layer '{}'", layer.name));
                    continue;
                }
            }
            if !self.keys.insert(key) {
                return Err("Duplicate map layer ID".into());
            }
            self.import.index.layers.push(layer);
        }
        Ok(())
    }
    fn chunk(
        &mut self,
        layer: i32,
        row: &Value,
        chunk: &Value,
        relative: bool,
        occupied: &mut BTreeSet<Cell>,
    ) -> Result<()> {
        let w = id(chunk, "width")?;
        let h = id(chunk, "height")?;
        let count = w
            .checked_mul(h)
            .filter(|n| *n <= 4_194_304)
            .ok_or("Map chunk is too large")? as usize;
        self.count += count;
        if self.count > 8_388_608 {
            return Err("Source map exceeds the 8M import budget".into());
        }
        let base = |name: &str| -> Result<i32> {
            let start = if relative { int(row, name, 0)? } else { 0 };
            start
                .checked_add(int(chunk, name, 0)?)
                .ok_or_else(|| "Tiled origin overflow".to_owned())
        };
        let (x, y) = (base("x")?, base("y")?);
        let gids = match &chunk["data"] {
            Value::Array(data) if data.len() == count => data
                .iter()
                .map(|v| {
                    v.as_u64()
                        .and_then(|n| u32::try_from(n).ok())
                        .ok_or("Invalid Tiled global ID")
                })
                .collect::<std::result::Result<Vec<_>, _>>()?,
            Value::String(data) if text(row, "encoding") == "base64" => {
                xrack_resources::decode_tiled_layer(data, text(row, "compression"), count)?
            }
            _ => {
                return Err("Malformed Tiled layer. Expected a GID array or base64 payload".into());
            }
        };
        let mut edits = Vec::new();
        for (i, gid) in gids.into_iter().enumerate() {
            let Some(tile) = self.projection.tile(gid) else {
                continue;
            };
            let at = self.projection.cell(
                x.checked_add(i as i32 % w as i32)
                    .ok_or("Tiled X overflow")?,
                y.checked_add(i as i32 / w as i32)
                    .ok_or("Tiled Y overflow")?,
            )?;
            if !occupied.insert(at) {
                return Err("Overlapping Tiled chunks".into());
            }
            edits.push(Edit {
                layer,
                at,
                value: Some(tile),
            });
            if edits.len() == 512 {
                self.import.apply_import_batch(std::mem::take(&mut edits))?;
            }
        }
        self.import.apply_import_batch(edits)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;

impl Imported {
    /// Materialize the editable resident set for a previously cooked world.
    /// Larger players can keep using Disk or a package-backed ChunkCache.
    pub fn reopen(path: &FsPath) -> Result<Self> {
        let (mut map, disk) = Disk::open(path)?;
        let index = disk.index.clone();
        let mut partitions = Partitions::new(folder(path), &index);
        let first = index.chunks.iter().map(|v| v.0).take(512);
        map.stream(first, &mut partitions)?;
        let key = index
            .atlas
            .as_ref()
            .ok_or("The world has no atlas. Open its source map to attach images.")?;
        let binding = folder(path).join(key);
        if format!("{}.xratlas", digest(&read(&binding, 64 << 20)?)) != *key {
            return Err("Damaged world atlas".into());
        }
        let bundle = Bundle::open(&binding)?;
        let mut images = vec![];
        let mut surfaces = BTreeMap::new();
        let mut decoded = 0usize;
        for (name, sprite) in bundle.book.sprites {
            let mut unpack = |page: u32| -> Result<Image> {
                decoded = decoded
                    .checked_add(Image::byte_count(sprite.size)?)
                    .ok_or("Map image allocation overflow")?;
                if decoded > 256 << 20 {
                    return Err("Unpacked map tiles exceed the authoring budget".into());
                }
                let mut image = Image::blank(sprite.size)?;
                let source = &bundle
                    .atlas
                    .pages
                    .get(page as usize)
                    .ok_or("Missing map image page")?
                    .pixels;
                let [x, y] = sprite.trim;
                let [w, h] = sprite.source_size();
                for row in 0..h {
                    for col in 0..w {
                        let [u, v] = if sprite.rotated {
                            [h - 1 - row, col]
                        } else {
                            [col, row]
                        };
                        image.put(
                            [x + col, y + row],
                            source.get([sprite.rect[0] + u, sprite.rect[1] + v]),
                        );
                    }
                }
                Ok(image)
            };
            let image = unpack(sprite.page)?;
            if let Some(mut spec) = bundle.book.materials.get(&name).copied() {
                let mut maps = SurfaceMaps::default();
                for (dest, index) in maps.channels.iter_mut().zip([
                    spec.normals.take(),
                    spec.mask.take(),
                    spec.surface.take(),
                    spec.glow.take(),
                ]) {
                    *dest = index.map(&mut unpack).transpose()?;
                }
                maps.material = spec;
                maps.silhouette = sprite.silhouette.clone();
                surfaces.insert(name.clone(), maps);
            }
            images.push(SpriteInput {
                key: name,
                image,
                pivot: sprite.pivot,
                sockets: sprite.sockets,
                collision: Some(sprite.collision),
            });
        }
        let mut result = Self {
            partitions,
            map,
            index,
            images,
            surfaces,
            warnings: vec![],
        };
        result.read_base()?;
        Ok(result)
    }
}
