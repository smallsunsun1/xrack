use super::{Cell, Data, Foliage, LIMIT, MAX_CELLS, Plant, Species, cell, invalid};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::Arc,
};

const STRIDE: usize = 12;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "ProxyRow", into = "ProxyRow")]
pub struct Proxy {
    pub center: [u32; 2],
    pub span: [u8; 2],
    pub species: Species,
    pub scale: u8,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Page {
    pub cell: Cell,
    pub count: u32,
    first: u32,
    checksum: u32,
    pub proxies: Vec<Proxy>,
}

type ProxyRow = ([u32; 2], [u8; 2], Species, u8);
impl From<ProxyRow> for Proxy {
    fn from((center, span, species, scale): ProxyRow) -> Self {
        Self {
            center,
            span,
            species,
            scale,
        }
    }
}
impl From<Proxy> for ProxyRow {
    fn from(p: Proxy) -> Self {
        (p.center, p.span, p.species, p.scale)
    }
}
// A checksum detects a damaged page or a companion file from the wrong build.
pub(crate) fn checksum(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c9dc5, |h, &b| {
        (h ^ u32::from(b)).wrapping_mul(0x01000193)
    })
}

impl Proxy {
    pub fn cluster(rows: &[Plant]) -> Vec<Self> {
        // Keep patches small enough to respect gaps in the canopy. Anchor
        // each proxy on a real instance rather than in the middle of a road.
        let mut patches = BTreeMap::<(Species, [u32; 2]), Vec<Plant>>::new();
        for &plant in rows {
            let patch = plant.0.map(|v| (v % 128) / 32);
            patches.entry((plant.1, patch)).or_default().push(plant);
        }
        patches
            .into_values()
            .map(|patch| {
                let Plant(mut lo, species, mut scale, _) = patch[0];
                let mut hi = lo;
                for &Plant(p, _, size, _) in &patch {
                    for i in 0..2 {
                        lo[i] = lo[i].min(p[i]);
                        hi[i] = hi[i].max(p[i]);
                    }
                    scale = scale.max(size);
                }
                let mid: [u32; 2] = std::array::from_fn(|i| lo[i].midpoint(hi[i]));
                let center = patch
                    .iter()
                    .map(|p| p.0)
                    .min_by_key(|p| p[0].abs_diff(mid[0]) + p[1].abs_diff(mid[1]))
                    .unwrap_or(mid);
                let span = std::array::from_fn(|i| (hi[i] - lo[i]) as u8);
                Proxy {
                    center,
                    species,
                    scale,
                    span,
                }
            })
            .collect()
    }
}

impl Foliage {
    pub fn pack(&self, extent: [u32; 2]) -> io::Result<(Self, Vec<u8>)> {
        self.validate(extent)?;
        let plants = self.plants().ok_or_else(|| invalid("already packed"))?;
        let mut groups = BTreeMap::new();
        for &p in plants {
            groups.entry(cell(p.0)).or_insert_with(Vec::new).push(p);
        }
        let mut data = Vec::with_capacity(plants.len() * STRIDE);
        let mut pages = Vec::with_capacity(groups.len());
        for (cell, rows) in groups {
            let start = data.len();
            for &Plant([x, z], species, size, seed) in &rows {
                data.extend(x.to_le_bytes());
                data.extend(z.to_le_bytes());
                data.extend([species as u8, size]);
                data.extend(seed.to_le_bytes());
            }
            pages.push(Page {
                cell,
                first: (start / STRIDE) as u32,
                count: rows.len() as u32,
                checksum: checksum(&data[start..]),
                proxies: Proxy::cluster(&rows),
            });
        }
        Ok((Self(Arc::new(Data::Paged(pages))), data))
    }
    pub(super) fn validate_pages(&self, extent: [u32; 2]) -> io::Result<()> {
        let rows = self.pages().ok_or_else(|| invalid("not a page index"))?;
        let mut next = 0u32;
        let mut previous = None;
        if rows.is_empty() || rows.len() > MAX_CELLS {
            return Err(invalid("invalid foliage index length"));
        }
        for page in rows {
            if previous.is_some_and(|p| p >= page.cell)
                || page.first != next
                || page.count == 0
                || page.count > LIMIT as u32 - next
                || page.proxies.is_empty()
                || page.proxies.len() > 64
                || page.proxies.len() > page.count as usize
                || page.proxies.iter().any(|p| {
                    cell(p.center) != page.cell
                        || p.center[0] >= extent[0]
                        || p.center[1] >= extent[1]
                        || !(30..=220).contains(&p.scale)
                        || p.span.iter().any(|&n| n >= 32)
                })
            {
                return Err(invalid("invalid foliage directory"));
            }
            next += page.count;
            previous = Some(page.cell);
        }
        Ok(())
    }
}

/// Reads only the requested pages. The path is derived from the scene file,
/// never from user-supplied JSON. Independent handles allow parallel seeks.
#[derive(Clone)]
pub struct PageFile {
    path: Arc<PathBuf>,
    extent: [u32; 2],
    index: Foliage,
    size: u64,
}
impl PageFile {
    pub fn open(scene: &Path, index: &Foliage, extent: [u32; 2]) -> io::Result<Self> {
        index.validate(extent)?;
        if index.pages().is_none() {
            return Err(invalid("missing page directory"));
        }
        let path = scene.with_extension("xrf");
        let size = (index.len() * STRIDE) as u64;
        let meta = path.symlink_metadata()?;
        if !meta.is_file() || meta.len() != size {
            return Err(invalid("invalid foliage page file"));
        }
        Ok(Self {
            path: Arc::new(path),
            extent,
            index: index.clone(),
            size,
        })
    }
    pub fn read(&self, at: Cell) -> io::Result<Vec<Plant>> {
        let pages = self
            .index
            .pages()
            .ok_or_else(|| invalid("not a paged map"))?;
        let slot = pages
            .binary_search_by_key(&at, |p| p.cell)
            .map_err(|_| invalid("unknown foliage cell"))?;
        let page = &pages[slot];
        let meta = self.path.symlink_metadata()?;
        if !meta.is_file() || meta.len() != self.size {
            return Err(invalid("foliage file changed"));
        }
        let mut file = File::open(self.path.as_ref())?;
        file.seek(SeekFrom::Start(u64::from(page.first) * STRIDE as u64))?;
        let mut bytes = vec![0; page.count as usize * STRIDE];
        file.read_exact(&mut bytes)?;
        if checksum(&bytes) != page.checksum {
            return Err(invalid("foliage checksum mismatch"));
        }
        let mut ids = BTreeSet::new();
        let mut result = Vec::with_capacity(page.count as usize);
        for row in bytes.as_chunks::<STRIDE>().0 {
            let read = |i| u32::from_le_bytes([row[i], row[i + 1], row[i + 2], row[i + 3]]);
            let species = *Species::ALL
                .get(row[8] as usize)
                .ok_or_else(|| invalid("unknown species"))?;
            let plant = Plant(
                [read(0), read(4)],
                species,
                row[9],
                u16::from_le_bytes([row[10], row[11]]),
            );
            if !plant.valid(self.extent) || cell(plant.0) != at || !ids.insert(plant.0) {
                return Err(invalid("invalid vegetation record"));
            }
            result.push(plant);
        }
        if Proxy::cluster(&result) != page.proxies {
            return Err(invalid("foliage proxy does not match page"));
        }
        Ok(result)
    }
    pub fn unpack(&self) -> io::Result<Foliage> {
        let mut rows = Vec::with_capacity(self.index.len());
        for page in self
            .index
            .pages()
            .ok_or_else(|| invalid("not a paged map"))?
        {
            rows.extend(self.read(page.cell)?);
        }
        Ok(Foliage(Arc::new(Data::Inline(rows))))
    }
}
