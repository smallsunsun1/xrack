//! Edit a tile's collision in its local, unflipped cell space. Materials are
//! resolved on each animated frame before any atlas or history is replaced.
use super::*;

#[derive(Default)]
pub(super) struct Outline {
    pub vertices: Vec<art::Point>,
    pub transform: art::Transform,
    pub tile: u32,
}
impl Outline {
    pub fn append(
        &mut self,
        map: &art::WorldMap,
        layer: i32,
        p: art::Point,
        ms: u64,
    ) -> Result<u32> {
        if self.vertices.is_empty() {
            let mut found = None;
            let bounds = [
                difference(p, map.layout.size),
                translate(p, map.layout.size),
            ];
            map.visit(layer, map.coverage(bounds)?, |cell, tile, meta| {
                let size = meta.extent.unwrap_or(map.layout.size);
                let center = translate(
                    map.layout.center(cell),
                    translate(meta.offset, meta.displacement(ms)),
                );
                let projection = art::Transform {
                    x: tile.offset([1., 0.], size),
                    y: tile.offset([0., 1.], size),
                    offset: center,
                };
                if let Some(m) = projection.inverse() {
                    let local = m.map(p);
                    let distance = local[0].hypot(local[1]);
                    if local.into_iter().all(|n| n.abs() <= 0.50001)
                        && found.as_ref().is_none_or(|(d, _, _)| *d > distance)
                    {
                        found = Some((distance, tile.id, projection));
                    }
                }
            })?;
            let (_, id, transform) =
                found.ok_or("Start a collision outline on an occupied tile")?;
            self.tile = id;
            self.transform = transform;
        }
        let point = self.transform.inverse().ok_or("Invalid tile scale")?.map(p);
        if self.vertices.len() >= 2048 || point.iter().any(|v| !v.is_finite() || v.abs() > 4.) {
            return Err("Draw a local contour within four cell widths".into());
        }
        self.vertices.push(point);
        Ok(self.tile)
    }
}

pub(super) struct Coating {
    frames: BTreeMap<String, Option<art::SurfaceMaps>>,
    name: Option<String>,
}
impl Coating {
    pub fn for_tile(source: &tiled::Imported, brush: u32, file: Option<&Path>) -> Result<Self> {
        let tile = source
            .map
            .palette
            .get(&brush)
            .ok_or("Select a tile first")?;
        let layer = file
            .map(|p| -> Result<_> {
                let v: atelier::material::Surface =
                    serde_json::from_slice(&atelier::read(p, 1 << 20)?).map_err(err)?;
                Ok((p, v))
            })
            .transpose()?;
        let mut frames = BTreeMap::new();
        for name in std::iter::once(&tile.frame).chain(tile.animation.iter().map(|v| &v.0)) {
            let img = source
                .images
                .iter()
                .find(|v| v.key == *name)
                .ok_or("Tile image missing")?;
            let maps = layer
                .as_ref()
                .map(|(file, v)| v.resolve(file, img.image.size()))
                .transpose()?;
            frames.insert(name.clone(), maps);
        }
        Ok(Self { frames, name: None })
    }
    fn swap(&mut self, source: &mut tiled::Imported) {
        for (key, option) in &mut self.frames {
            *option = if let Some(maps) = option.take() {
                source.surfaces.insert(key.clone(), maps)
            } else {
                source.surfaces.remove(key)
            };
        }
    }
    pub fn apply(
        &mut self,
        source: &mut tiled::Imported,
        mounted: &mut view::Mounted,
        stage: &mut view::Stage,
        initial: bool,
    ) -> Result<()> {
        self.swap(source);
        let mut art = view::Artwork::new([800., 308.]);
        let result = (|| {
            let bundle = source.sprites(Default::default())?;
            // Use the exact page names the exporter will publish so the
            // illumination cache sees even a same-size texture replacement.
            if initial {
                let mut copy = bundle.book.clone();
                for (page, v) in copy.pages.iter_mut().zip(&bundle.atlas.pages) {
                    let mut png = Vec::new();
                    xrack_assets::write_rgba_png(&mut png, v.pixels.size(), v.pixels.pixels())?;
                    page.file = format!("{}.png", xrack::game::asset_id::digest(&png));
                }
                self.name = Some(format!(
                    "{}.xratlas",
                    xrack::game::asset_id::digest(&copy.encode()?)
                ));
            }
            source.index.lights.validate(bundle.book.pages.len())?;
            art.mount(bundle.book, bundle.atlas)
        })();
        match result {
            Err(e) => {
                self.swap(source);
                Err(e)
            }
            Ok(lib) => {
                std::mem::swap(&mut self.name, &mut source.index.atlas);
                *mounted = lib;
                stage.art.clear_draws();
                stage.art.textures = art.textures;
                Ok(())
            }
        }
    }
}
