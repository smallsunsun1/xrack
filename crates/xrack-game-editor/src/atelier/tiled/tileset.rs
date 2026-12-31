use super::*;

pub(super) fn load(root: &FsPath, dir: &FsPath, name: &str) -> Result<Image> {
    let path = resolve(root, dir, name)?;
    let pixels = xrack_assets::decode_png(&read(&path, 80 << 20)?)?;
    Image::new(pixels.size, pixels.rgba)
}
fn crop(image: &Image, grid: &Value, tile: u32, size: [u32; 2]) -> Result<Image> {
    let stride = id(grid, "columns")?;
    if stride == 0 {
        return Err("An atlas must specify a positive column count".into());
    }
    let margin = int(grid, "margin", 0)?;
    let spacing = int(grid, "spacing", 0)?;
    if margin < 0 || spacing < 0 {
        return Err("Negative tileset margin or spacing".into());
    }
    let position = |axis: usize, n: u32| -> Result<u32> {
        let start = (spacing as u32)
            .checked_add(size[axis])
            .and_then(|d| d.checked_mul(n))
            .and_then(|d| d.checked_add(margin as u32))
            .ok_or("Tile rectangle overflow")?;
        if start
            .checked_add(size[axis])
            .is_none_or(|end| end > image.size()[axis])
        {
            return Err("Tile rectangle leaves the sheet".into());
        }
        Ok(start)
    };
    let x = position(0, tile % stride)?;
    let y = position(1, tile / stride)?;
    let mut out = Image::blank(size)?;
    for j in 0..size[1] {
        for i in 0..size[0] {
            out.put([i, j], image.get([x + i, y + j]));
        }
    }
    Ok(out)
}
fn outline(shape: &Value, extent: Point) -> Result<Contour> {
    let pos = xy(shape)?;
    let size = size(shape)?;
    let transform = Transform::trs(pos, number(shape, "rotation", 0.)?.to_radians(), [1.; 2]);
    let points = if shape["polygon"].is_array() {
        items(shape, "polygon")?
            .iter()
            .map(xy)
            .collect::<Result<Vec<_>>>()?
    } else if shape["ellipse"] == true {
        (0..24)
            .map(|i| {
                let (s, c) = (std::f32::consts::TAU * i as f32 / 24.).sin_cos();
                [(1. + c) * 0.5 * size[0], (1. + s) * 0.5 * size[1]]
            })
            .collect()
    } else if shape["point"] == true || !shape["polyline"].is_null() {
        return Err("Tile colliders must be closed shapes".into());
    } else {
        vec![[0.; 2], [size[0], 0.], size, [0., size[1]]]
    };
    let vertices = points
        .into_iter()
        .map(|p| {
            let [x, y] = transform.map(p);
            [x / extent[0] - 0.5, y / extent[1] - 0.5]
        })
        .collect();
    let contour = Contour { vertices };
    contour.validate()?;
    Ok(contour)
}
fn key(gid: u32) -> String {
    format!("tile-{gid}")
}
fn metadata(
    entry: &Value,
    first: u32,
    local: u32,
    extent: Point,
    offset: Point,
) -> Result<TileInfo> {
    let gid = first
        .checked_add(local)
        .filter(|&v| v < 1 << 28)
        .ok_or("Tile ID overflow")?;
    let mut info = TileInfo::new(key(gid));
    let values = properties(entry)?;
    info.extent = Some(extent);
    info.offset = offset;
    info.outlines = items(&entry["objectgroup"], "objects")?
        .iter()
        .map(|v| outline(v, extent))
        .collect::<Result<_>>()?;
    let flag = |name: &str, default: bool| -> Result<bool> {
        values.get(name).map_or(Ok(default), |v| {
            v.as_bool()
                .ok_or_else(|| format!("Expected a boolean '{name}'"))
        })
    };
    let label = |name: &str| values.get(name).and_then(Value::as_str).map(str::to_owned);
    let implicit = !info.outlines.is_empty() || label("xr_collision").is_some_and(|s| s == "solid");
    info.solid = flag("solid", implicit)?;
    info.occludes = flag("occludes", info.solid)?;
    if let Some(hp) = values.get("hit_points") {
        info.hit_points = hp
            .as_u64()
            .and_then(|v| u16::try_from(v).ok())
            .ok_or("Invalid hit_points value")?;
    }
    if let Some(platform) = values.get("xr_platform") {
        let settings: Platform = match platform.as_str() {
            Some(s) => serde_json::from_str(s),
            None => serde_json::from_value(platform.clone()),
        }
        .map_err(|e| format!("Invalid xr_platform on tile {gid}: {e}"))?;
        settings.validate()?;
        info.platform = Some(settings);
        info.solid = true;
    }
    info.material = label("material");
    info.sound = label("sound");
    info.action = label("action");
    if let Some(v) = values.get("xr_rules") {
        info.terrain = Some(
            if let Some(text) = v.as_str() {
                serde_json::from_str(text)
            } else {
                serde_json::from_value(v.clone())
            }
            .map_err(|e| e.to_string())?,
        );
    }
    info.properties = values;
    for frame in items(entry, "animation")? {
        let next = first
            .checked_add(id(frame, "tileid")?)
            .ok_or("Invalid animated tile index")?;
        info.animation.push((key(next), id(frame, "duration")?));
    }
    Ok(info)
}

struct Source<'a> {
    paths: Option<(&'a FsPath, &'a FsPath)>,
    layout: Layout,
    bytes: usize,
    images: &'a mut Vec<SpriteInput>,
    surfaces: &'a mut BTreeMap<String, SurfaceMaps>,
    entries: BTreeMap<u32, TileInfo>,
}
impl Source<'_> {
    fn process(&mut self, first: u32, set: &Value, directory: Option<&FsPath>) -> Result<()> {
        if first == 0 || first >= 1 << 28 {
            return Err("Invalid Tiled firstgid".into());
        }
        let bounds = [id(set, "tilewidth")?, id(set, "tileheight")?];
        Image::byte_count(bounds)?;
        let offset = xy(&set["tileoffset"])?;
        let image = |name: &str| -> Result<Option<Image>> {
            match (self.paths, directory) {
                (Some((root, _)), Some(dir)) if !name.is_empty() => load(root, dir, name).map(Some),
                _ => Ok(None),
            }
        };
        let base = image(text(set, "image"))?;
        let mut definitions = BTreeMap::new();
        for entry in items(set, "tiles")? {
            if definitions.insert(id(entry, "id")?, entry).is_some() {
                return Err("Repeated local tile ID".into());
            }
        }
        let ids = if int(set, "columns", 0)? == 0
            && !definitions.is_empty()
            && text(set, "image").is_empty()
        {
            definitions.keys().copied().collect::<Vec<_>>()
        } else {
            let count = id(set, "tilecount")?;
            if !(1..=65536).contains(&count) || definitions.keys().any(|&v| v >= count) {
                return Err("Invalid tile count".into());
            }
            (0..count).collect()
        };
        if ids.len() + self.entries.len() > 65536 {
            return Err("Too many palette entries".into());
        }
        let mut used = BTreeSet::new();
        let mut animated = BTreeSet::new();
        for local in ids {
            let entry = definitions.get(&local).copied().unwrap_or(&Value::Null);
            let pixels = if !text(entry, "image").is_empty() {
                image(text(entry, "image"))?
            } else {
                base.as_ref()
                    .map(|src| crop(src, set, local, bounds))
                    .transpose()?
            };
            let extent = pixels
                .as_ref()
                .map(Image::size)
                .unwrap_or(bounds)
                .map(|v| v as f32);
            let dx = if self.layout.kind == GridKind::Orthogonal {
                (extent[0] - self.layout.size[0]) * 0.5
            } else {
                0.
            };
            let shift = [
                offset[0] + dx,
                offset[1] + (self.layout.size[1] - extent[1]) * 0.5,
            ];
            let mut info = metadata(entry, first, local, extent, shift)?;
            info.alignment = Some(match text(set, "objectalignment") {
                "topleft" => [0., 0.],
                "top" => [0.5, 0.],
                "topright" => [1., 0.],
                "left" => [0., 0.5],
                "center" => [0.5, 0.5],
                "right" => [1., 0.5],
                "bottomleft" => [0., 1.],
                "bottom" => [0.5, 1.],
                "bottomright" => [1., 1.],
                "unspecified" | "" => {
                    if self.layout.kind == GridKind::Isometric {
                        [0.5, 1.]
                    } else {
                        [0., 1.]
                    }
                }
                _ => return Err("Invalid tile object alignment".into()),
            });
            if let Some(mut src) = pixels {
                self.bytes += src.pixels().len();
                if self.bytes > 256 << 20 {
                    return Err("Tile images exceed decoded budget".into());
                }
                if let Some(value) = set["transparentcolor"].as_str() {
                    let color = tint(value)?.map(|c| (c * 255.).round() as u8);
                    let [w, h] = src.size();
                    for y in 0..h {
                        for x in 0..w {
                            if src.get([x, y])[..3] == color[..3] {
                                src.put([x, y], [0; 4]);
                            }
                        }
                    }
                }
                if let Some(url) = info.properties.get("xr_material").and_then(Value::as_str) {
                    let (root, _) = self
                        .paths
                        .ok_or("Open the source map for material references")?;
                    let path = resolve(root, directory.ok_or("Tileset has no folder")?, url)?;
                    let surface: crate::atelier::material::Surface =
                        serde_json::from_slice(&read(&path, 1 << 20)?)
                            .map_err(|e| format!("Invalid material '{url}': {e}"))?;
                    for key in surface.paths() {
                        resolve(root, folder(&path), key)?;
                    }
                    let maps = surface.resolve(&path, src.size())?;
                    for img in maps.channels.iter().flatten() {
                        self.bytes += img.pixels().len();
                        if self.bytes > 256 << 20 {
                            return Err("Tile material textures exceed decoded budget".into());
                        }
                    }
                    self.surfaces.insert(info.frame.clone(), maps);
                }
                let mut input = SpriteInput::centered(&info.frame, src);
                input.collision = Some(vec![]);
                self.images.push(input);
            } else if self.paths.is_some() {
                return Err("Tile is missing its PNG source".into());
            }
            used.insert(info.frame.clone());
            animated.extend(info.animation.iter().map(|a| a.0.clone()));
            if self.entries.insert(first + local, info).is_some() {
                return Err("Overlapping Tiled tileset IDs".into());
            }
        }
        if !animated.is_subset(&used) {
            return Err("Animated tile targets a missing sprite".into());
        }
        Ok(())
    }
}
pub(super) fn palette(
    map: &Value,
    layout: Layout,
    paths: Option<(&FsPath, &FsPath)>,
    images: &mut Vec<SpriteInput>,
    surfaces: &mut BTreeMap<String, SurfaceMaps>,
) -> Result<BTreeMap<u32, TileInfo>> {
    let mut source = Source {
        layout,
        paths,
        images,
        surfaces,
        bytes: 0,
        entries: BTreeMap::new(),
    };
    for item in items(map, "tilesets")? {
        let first = id(item, "firstgid")?;
        let url = text(item, "source");
        if url.is_empty() {
            source.process(first, item, paths.map(|(_, dir)| dir))?;
        } else {
            let (root, dir) = paths.ok_or("Open a Tiled file to resolve external tilesets")?;
            let file = resolve(root, dir, url)?;
            source.process(first, &document(&file)?, Some(folder(&file)))?;
        }
    }
    Ok(source.entries)
}
