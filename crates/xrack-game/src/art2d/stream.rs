//! Portable chunk catalog. Lazy reads work with packaged assets, disk or a
//! remote cache. Keep a separate writable overlay for gameplay saves.
use super::*;
use serde_json::Value;
use std::collections::BTreeSet;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct MapImage {
    pub frame: String,
    pub repeat: [bool; 2],
}
fn normal(blend: &Blend) -> bool {
    *blend == Blend::Alpha
}
fn zero(p: &Point) -> bool {
    *p == [0.; 2]
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct MapLayer {
    pub key: i32,
    pub order: i32,
    pub name: String,
    pub visible: bool,
    pub offset: Point,
    pub parallax: Point,
    #[serde(default, skip_serializing_if = "zero")]
    pub parallax_origin: Point,
    #[serde(default, skip_serializing_if = "normal")]
    pub blend: Blend,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<MapImage>,
    pub tint: [f32; 4],
    pub properties: BTreeMap<String, Value>,
}
impl MapLayer {
    pub fn translation(&self, camera: Point) -> Point {
        std::array::from_fn(|i| {
            self.offset[i] + (camera[i] - self.parallax_origin[i]) * (1. - self.parallax[i])
        })
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Landmark {
    pub shape: ObjectShape,
    pub visible: bool,
    pub template: Option<String>,
    pub projection: Transform,
    pub layer: i32,
    pub id: u32,
    pub name: String,
    pub class: String,
    pub at: Point,
    pub size: Point,
    pub angle: f32,
    pub properties: BTreeMap<String, Value>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct WorldIndex {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub irradiance: Vec<LightSection>,

    pub layout: Layout,
    pub palette: BTreeMap<u32, TileInfo>,
    pub layers: Vec<MapLayer>,
    pub strips: Vec<Strip>,
    pub landmarks: Vec<Landmark>,
    pub properties: BTreeMap<String, Value>,
    pub chunks: Vec<(Region, String)>,
    pub atlas: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light_map: Option<String>,
    #[serde(default)]
    pub lights: LightRig,
}
impl WorldIndex {
    pub fn decode(data: &[u8]) -> Result<Self> {
        require(data.len() <= 32 << 20, "World manifest exceeds 32 MiB")?;
        let index: Self = serde_json::from_slice(data).map_err(|e| e.to_string())?;
        index.world()?;
        Ok(index)
    }
    pub fn world(&self) -> Result<WorldMap> {
        self.lights.validate(usize::MAX)?;
        require(self.irradiance.len() <= 16384, "Too many light pages")?;
        for area in &self.irradiance {
            area.validate()?;
        }

        let mut ids = BTreeSet::new();
        for layer in &self.layers {
            require(
                ids.insert(layer.key)
                    && valid(layer.offset)
                    && valid(layer.parallax)
                    && valid(layer.parallax_origin)
                    && layer
                        .image
                        .as_ref()
                        .is_none_or(|im| !im.frame.is_empty() && im.frame.len() <= 512)
                    && layer.tint.iter().all(|c| (0.0..=1.).contains(c)),
                "Invalid tile layer metadata",
            )?;
        }
        require(self.strips.len() <= 8192, "Too many terrain paths")?;
        for strip in &self.strips {
            require(ids.contains(&strip.layer), "Terrain path has no layer")?;
            strip.validate(&self.palette)?;
        }
        let mut keys = BTreeSet::new();
        for (region, name) in &self.chunks {
            require(
                ids.contains(&region.layer)
                    && keys.insert(region)
                    && region.valid()
                    && file(name, ".xrchunk"),
                "Invalid chunk index",
            )?;
        }
        require(
            self.atlas
                .as_ref()
                .is_none_or(|name| file(name, ".xratlas")),
            "Invalid world atlas",
        )?;
        require(
            self.light_map.as_deref().is_none_or(|name| {
                file(name, ".xrlight")
                    && name.len() == 72
                    && name.as_bytes()[..64].iter().all(u8::is_ascii_hexdigit)
            }),
            "Invalid light map filename",
        )?;
        let mut objects = BTreeSet::new();
        for m in &self.landmarks {
            require(
                ids.contains(&m.layer) && objects.insert(m.id),
                "Missing object layer or duplicate object ID",
            )?;
            m.validate(self.layout, &self.palette)?;
        }
        WorldMap::new(self.layout, self.palette.clone())
    }
    /// Resolve the atlas without letting a stale catalog reach the renderer.
    pub fn atlas_bytes(&self, mut fetch: impl FnMut(&str) -> Result<Vec<u8>>) -> Result<Vec<u8>> {
        let name = self.atlas.as_deref().ok_or("World has no atlas")?;
        require(file(name, ".xratlas"), "Invalid world atlas")?;
        let data = fetch(name)?;
        require(
            data.len() <= 64 << 20 && crate::asset_id::matches(name, &data),
            "Broken world atlas checksum",
        )?;
        Ok(data)
    }
    pub fn window(&self, camera: Point, bounds: [Point; 2]) -> Result<BTreeSet<Region>> {
        let mut regions = BTreeSet::new();
        for layer in &self.layers {
            let delta = layer.translation(camera);
            let cells = self
                .layout
                .coverage(&self.palette, bounds.map(|v| sub(v, delta)))?;
            regions.extend(WorldMap::window_regions(layer.key, cells)?);
            require(regions.len() <= 8192, "Too many visible chunks")?;
        }
        Ok(regions)
    }
    pub fn mount<F: FnMut(&str) -> Result<Vec<u8>>>(&self, fetch: F) -> Result<ChunkCache<F>> {
        self.world()?;
        Ok(ChunkCache {
            names: self.chunks.iter().cloned().collect(),
            changes: BTreeMap::new(),
            fetch,
        })
    }
}
fn file(name: &str, suffix: &str) -> bool {
    name.len() <= 160
        && name.ends_with(suffix)
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|v| v.is_ascii_alphanumeric() || matches!(v, b'_' | b'-' | b'.'))
}

pub struct ChunkCache<F> {
    names: BTreeMap<Region, String>,
    pub changes: BTreeMap<Region, Vec<u8>>,
    fetch: F,
}
impl<F: FnMut(&str) -> Result<Vec<u8>>> ChunkStore for ChunkCache<F> {
    fn load(&mut self, key: Region) -> Result<Option<Vec<u8>>> {
        if let Some(v) = self.changes.get(&key) {
            return Ok(Some(v.clone()));
        }
        self.names
            .get(&key)
            .map(|name| {
                let data = (self.fetch)(name)?;
                require(
                    crate::asset_id::matches(name, &data),
                    "Broken world region checksum",
                )?;
                Ok(data)
            })
            .transpose()
    }
    fn save(&mut self, key: Region, data: &[u8]) -> Result<()> {
        self.changes.insert(key, data.to_vec());
        Ok(())
    }
}
