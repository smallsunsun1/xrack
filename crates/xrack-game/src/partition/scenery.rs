//! Immutable static scenery pages for a Tiled level. Collision and gameplay
//! stay in the main document. Chunks contain only non-interactive roots and
//! the high resolution terrain surface for their source cell.
mod hlod;
use super::{CELL_METERS, Cell, invalid};
use crate::{
    content::{Blob, Cache},
    map::{Placement, WorldMap},
    terrain::Terrain,
};
pub use hlod::Hull;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::Path,
};
use xrack_ecs::{ComponentData, FieldKind, Registry};

const MAX_PAGES: usize = 8192;
const MAX_BYTES: u64 = 48 << 20;
pub const TEXELS: usize = 8;

pub fn cache_for(scene: &Path) -> Cache {
    Cache::new(scene.with_file_name("cells"))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Index {
    pages: Vec<Page>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Page {
    pub cell: Cell,
    pub actors: Vec<Hint>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hulls: Vec<Hull>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub models: BTreeMap<u32, FarModel>,
    pub patch: Option<[usize; 4]>,
    payload: Blob,
}

/// The model key retains all material slots and UV sets of its imported LOD.
/// Placement and scale share the same ID as the lightweight shape hint.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FarModel {
    pub key: String,
    pub euler: [i16; 3],
    pub tint: [u8; 3],
}

/// Identity, position, host-defined coarse shape and uniform scale percent.
/// These remain readable before the full component records arrive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hint(pub u32, pub [u32; 2], pub u8, pub u16);
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Actor {
    pub point: Placement,
    pub name: String,
    pub components: ComponentData,
}

pub struct Loaded {
    pub actors: Vec<Actor>,
    pub rgba: Vec<u8>,
}

fn address(at: [u32; 2]) -> Cell {
    at.map(|a| i64::from(a / (CELL_METERS as u32)))
}

fn patches(map: &WorldMap) -> io::Result<BTreeMap<Cell, [usize; 4]>> {
    let mut tiles = BTreeMap::new();
    let Some(t) = &map.scene.terrain else {
        return Ok(tiles);
    };
    let ext = map.extent().ok_or_else(|| invalid("invalid extent"))?;
    let [w, h] = t.size();
    let runs = |n: usize, len: u32| {
        let mut parts = BTreeMap::<i64, (usize, usize)>::new();
        for i in 0..n {
            let id =
                ((2 * i as u64 + 1) * u64::from(len) / (2 * n as u64 * CELL_METERS as u64)) as i64;
            parts.entry(id).or_insert((i, i)).1 = i + 1;
        }
        parts
    };
    let xs = runs(w, ext[0]);
    let zs = runs(h, ext[1]);
    if xs.len() * zs.len() > MAX_PAGES {
        return Err(invalid("too many terrain cells"));
    }
    for (&x, &(x0, x1)) in &xs {
        for (&z, &(z0, z1)) in &zs {
            if (x1 - x0).max(z1 - z0) * TEXELS > 4096 {
                return Err(invalid("terrain patch exceeds texture limit"));
            }
            tiles.insert([x, z], [x0, z0, x1, z1]);
        }
    }
    Ok(tiles)
}

pub(crate) fn pinned(map: &WorldMap, reg: &Registry) -> io::Result<BTreeSet<u32>> {
    let mut keep = BTreeSet::new();
    for p in &map.objects {
        if let Some(parent) = map.scene.parent_id(p.id) {
            keep.extend([parent, p.id]);
        }
        if map.scene.parent(p.id).is_some() {
            keep.insert(p.id);
        }
        if let Some(fields) = map.scene.components(p.id) {
            for (name, values) in fields {
                // Unknown extensions may encode links that cannot be inspected.
                if reg.version(name).is_none() {
                    return Ok(map.objects.iter().map(|o| o.id).collect());
                }
                let inspected = reg
                    .inspect_fields(name, Some(values), None)
                    .map_err(io::Error::other)?;
                for (_, meta, value) in inspected.iter() {
                    if meta.kind == FieldKind::Entity && value != "0" {
                        keep.insert(
                            value
                                .parse::<u32>()
                                .map_err(|_| invalid("invalid entity reference"))?,
                        );
                    }
                }
            }
        }
    }
    Ok(keep)
}

impl Index {
    pub fn bake_models(&mut self, mut lookup: impl FnMut(u32) -> Option<FarModel>) {
        for p in &mut self.pages {
            p.models = p
                .actors
                .iter()
                .filter_map(|hint| lookup(hint.0).map(|model| (hint.0, model)))
                .collect();
        }
    }
    pub fn pages(&self) -> &[Page] {
        &self.pages
    }
    pub fn page(&self, at: Cell) -> Option<&Page> {
        self.pages
            .binary_search_by_key(&at, |p| p.cell)
            .ok()
            .map(|slot| &self.pages[slot])
    }
    /// The host selects eligible actor classes. Hierarchy members, prefab
    /// parts and targets of reflected references remain in the base map.
    pub fn bake(
        map: &WorldMap,
        reg: &Registry,
        cache: &Cache,
        describe: impl Fn(&Placement) -> Option<(u8, u16)>,
        texture: impl Fn(&Terrain, [usize; 4]) -> Vec<u8>,
    ) -> io::Result<WorldMap> {
        map.validate()?;
        if map.scene.scenery.is_some() {
            return Err(invalid("scene already packed"));
        }
        let protected = pinned(map, reg)?;
        let mut terrain = patches(map)?;
        let mut groups: BTreeMap<Cell, Vec<Actor>> = BTreeMap::new();
        for &cell in terrain.keys() {
            groups.entry(cell).or_default();
        }
        let mut keys = BTreeSet::new();
        let mut hints = BTreeMap::new();
        for p in &map.objects {
            if !protected.contains(&p.id)
                && let Some((shape, scale)) = describe(p)
            {
                hints.insert(p.id, Hint(p.id, p.at, shape, scale));
                groups.entry(address(p.at)).or_default().push(Actor {
                    point: p.clone(),
                    name: map.label(p.id).unwrap_or_default().to_owned(),
                    components: map.scene.components(p.id).cloned().unwrap_or_default(),
                });
                keys.insert(p.id);
            }
        }
        if groups.len() > MAX_PAGES {
            return Err(invalid("too many static cells"));
        }
        let mut pages = Vec::new();
        for (cell, mut actors) in groups {
            actors.sort_by_key(|a| a.point.id);
            let entries: Vec<Hint> = actors.iter().map(|a| hints[&a.point.id]).collect();
            let patch = terrain.remove(&cell);
            let meta = serde_json::to_vec(&actors)?;
            let mut bytes = Vec::from((meta.len() as u32).to_le_bytes());
            bytes.extend(meta);
            if let (Some(t), Some(rect)) = (&map.scene.terrain, patch) {
                let pixels = texture(t, rect);
                if pixels.len() != texel_bytes(rect) {
                    return Err(invalid("wrong surface page size"));
                }
                bytes.extend(pixels);
            }
            let payload = cache.store(&bytes)?;
            pages.push(Page {
                cell,
                models: Default::default(),
                hulls: hlod::cook(map, &entries)?,
                actors: entries,
                patch,
                payload,
            });
        }
        let mut packed = map.clone();
        packed.strip_scenery(&keys);
        if !pages.is_empty() {
            packed.scene.scenery = Some(Self { pages });
        }
        packed.validate()?;
        packed.validate_references(reg)?;
        Ok(packed)
    }
    pub(crate) fn check(&self, map: &WorldMap, next_id: u32, max_objects: usize) -> io::Result<()> {
        if self.pages.is_empty()
            || self.pages.len() > MAX_PAGES
            || self.pages.windows(2).any(|w| w[0].cell >= w[1].cell)
        {
            return Err(invalid("invalid scenery directory"));
        }
        let mut terrain = patches(map)?;
        let mut ids: BTreeSet<_> = map.objects.iter().map(|p| p.id).collect();
        let mut total = 0u64;
        let extent = map.extent().ok_or_else(|| invalid("invalid map size"))?;
        let last = address(extent.map(|v| v - 1));
        for p in &self.pages {
            if (0..2).any(|i| p.cell[i] < 0 || p.cell[i] > last[i])
                || p.patch != terrain.remove(&p.cell)
                || (p.actors.is_empty() && p.patch.is_none())
                || p.actors.iter().any(|&Hint(id, at, _, scale)| {
                    id == 0
                        || id >= next_id
                        || !ids.insert(id)
                        || !(1..=500).contains(&scale)
                        || address(at) != p.cell
                        || (0..2).any(|i| at[i] >= extent[i])
                })
                || ids.len() > max_objects
                || p.payload.bytes < 6
                || p.payload.bytes > MAX_BYTES - total
            {
                return Err(invalid("invalid scenery page descriptor"));
            }
            if !p.models.is_empty() {
                let known = p.actors.iter().map(|h| h.0).collect::<BTreeSet<_>>();
                if p.models.iter().any(|(id, m)| {
                    !known.contains(id)
                        || m.key.trim().is_empty()
                        || m.key.len() > 256
                        || m.euler.iter().any(|v| v.unsigned_abs() > 360)
                }) {
                    return Err(invalid("invalid distant model binding"));
                }
            }
            if !p.hulls.is_empty() && !hlod::check(&p.hulls, &p.actors) {
                return Err(invalid("invalid baked scenery hulls"));
            }
            total += p.payload.bytes;
        }
        if !terrain.is_empty() {
            return Err(invalid("missing terrain page"));
        }
        Ok(())
    }
    pub(crate) fn restore(&self, cache: &Cache, map: &mut WorldMap) -> io::Result<()> {
        let extent = map.extent().ok_or_else(|| invalid("invalid extent"))?;
        for page in &self.pages {
            for a in page.load(cache, extent)?.actors {
                let id = a.point.id;
                map.objects.push(a.point);
                if !a.name.is_empty() {
                    map.set_label(id, &a.name)?;
                }
                map.set_components(id, a.components)?;
            }
        }
        map.objects.sort_by_key(|p| p.id);
        map.validate()
    }
}
fn texel_bytes([x, z, u, v]: [usize; 4]) -> usize {
    (u - x) * (v - z) * TEXELS * TEXELS * 4
}
impl Page {
    /// Admission estimate for the detail pool. Include the source data,
    /// expanded terrain vertices and the static actor records.
    pub fn detail_bytes(&self) -> usize {
        let vertices = self.patch.map_or(0, |[x, z, u, v]| (u - x) * (v - z) * 6);
        self.bytes()
            .saturating_add(
                vertices.saturating_mul(std::mem::size_of::<xrack_runtime::scene3d::MeshVertex>()),
            )
            .saturating_add(self.actors.len() * 512)
    }
    pub fn bytes(&self) -> usize {
        self.payload.bytes as usize
    }
    pub fn load(&self, cache: &Cache, extent: [u32; 2]) -> io::Result<Loaded> {
        let mut bytes = cache.read(&self.payload)?;
        let length = bytes
            .first_chunk::<4>()
            .copied()
            .map(u32::from_le_bytes)
            .ok_or_else(|| invalid("truncated cell"))? as usize;
        let split = 4 + length;
        if split > bytes.len() || bytes.len() - split != self.patch.map_or(0, texel_bytes) {
            return Err(invalid("inconsistent scenery page"));
        }
        let actors: Vec<Actor> = serde_json::from_slice(&bytes[4..split])?;
        if actors.len() != self.actors.len()
            || actors
                .iter()
                .zip(&self.actors)
                .any(|(a, &Hint(id, at, _, _))| {
                    let p = &a.point;
                    p.id != id
                        || p.at != at
                        || p.kind.is_empty()
                        || p.kind.len() > 96
                        || address(p.at) != self.cell
                        || (0..2).any(|i| p.at[i] >= extent[i])
                })
        {
            return Err(invalid("scenery payload does not match its index"));
        }
        Ok(Loaded {
            actors,
            rgba: bytes.split_off(split),
        })
    }
}
