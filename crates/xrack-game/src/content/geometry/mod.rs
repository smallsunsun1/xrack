//! Offline spatial clustering for rigid triangle soups. A page contains
//! at most 64 triangles. The coarsest complete LOD is the fallback.
use super::*;
mod clusters;
pub use clusters::{ClusterNode, ClusterTree};
const STRIDE: usize = 32;
const PAGE: usize = 64 * 3;
const MAX: usize = 1_500_000;
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}
impl Vertex {
    fn encode(&self, out: &mut Vec<u8>) -> io::Result<()> {
        for x in self.position.into_iter().chain(self.normal).chain(self.uv) {
            if !x.is_finite() {
                return Err(bad("nonfinite geometry"));
            }
            out.extend(x.to_le_bytes());
        }
        Ok(())
    }
    fn decode(data: &[u8]) -> io::Result<Self> {
        let read = |i: usize| f32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);
        let v = Self {
            position: [read(0), read(4), read(8)],
            normal: [read(12), read(16), read(20)],
            uv: [read(24), read(28)],
        };
        if !v
            .position
            .iter()
            .chain(&v.normal)
            .chain(&v.uv)
            .all(|v| v.is_finite())
        {
            return Err(bad("invalid vertex"));
        }
        Ok(v)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Level {
    error: f64,
    pages: Vec<Blob>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Geometry {
    version: u32,
    radius: f64,
    levels: Vec<Level>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    clusters: Option<ClusterTree>,
}
pub struct Resident {
    pub index: usize,
    pub vertices: Vec<Vertex>,
    pub bytes: u64,
}
/// A 10-bit Morton code keeps nearby triangles adjacent within a level.
fn morton(p: [u32; 3]) -> u32 {
    let mut out = 0;
    for i in 0..10 {
        for (axis, x) in p.iter().enumerate() {
            out |= ((x >> i) & 1) << (3 * i + axis);
        }
    }
    out
}
fn length(p: [f32; 3]) -> f64 {
    p.into_iter()
        .map(|x| f64::from(x).powi(2))
        .sum::<f64>()
        .sqrt()
}
impl Geometry {
    /// Immutable page references can be included in a patch manifest.
    pub fn pages(&self) -> impl Iterator<Item = &Blob> {
        self.levels
            .iter()
            .flat_map(|l| &l.pages)
            .chain(self.clusters.iter().flat_map(ClusterTree::pages))
    }
    /// Read exactly one immutable page. Fallback and publication are
    /// decided by the caller after the complete level is available.
    pub fn read_page(&self, cache: &Cache, level: usize, page: usize) -> io::Result<Vec<Vertex>> {
        let blob = self
            .levels
            .get(level)
            .and_then(|l| l.pages.get(page))
            .ok_or_else(|| bad("unknown geometry page"))?;
        let raw = cache.read(blob)?;
        raw.as_chunks::<STRIDE>()
            .0
            .iter()
            .map(|bytes| Vertex::decode(bytes))
            .collect()
    }
    pub fn levels(&self) -> usize {
        self.levels.len()
    }
    pub fn radius(&self) -> f64 {
        self.radius
    }
    pub fn vertex_count(&self, index: usize) -> Option<usize> {
        self.bytes(index).map(|n| n as usize / STRIDE)
    }
    pub fn bytes(&self, index: usize) -> Option<u64> {
        Some(self.levels.get(index)?.pages.iter().map(|p| p.bytes).sum())
    }
    pub fn decode(data: &[u8]) -> io::Result<Self> {
        if data.len() > MAX_CHUNK {
            return Err(bad("oversized mesh index"));
        }
        let g: Self = serde_json::from_slice(data)?;
        if g.version != g.clusters.as_ref().map_or(1, ClusterTree::version)
            || !(1..=10).contains(&g.levels.len())
            || !g.radius.is_finite()
            || g.radius <= 0.
        {
            return Err(bad("bad mesh index"));
        }
        let mut previous = u64::MAX;
        for (i, l) in g.levels.iter().enumerate() {
            if l.pages.is_empty()
                || l.pages.len() > MAX.div_ceil(PAGE)
                || !l.error.is_finite()
                || (i == 0 && l.error != 0.)
                || (i > 0 && l.error <= g.levels[i - 1].error)
            {
                return Err(bad("invalid LOD"));
            }
            for (j, p) in l.pages.iter().enumerate() {
                if j + 1 < l.pages.len() && p.bytes != (PAGE * STRIDE) as u64 {
                    return Err(bad("short interior geometry page"));
                }
                p.check()?;
                if p.bytes == 0
                    || !p.bytes.is_multiple_of((3 * STRIDE) as u64)
                    || p.bytes > (PAGE * STRIDE) as u64
                {
                    return Err(bad("invalid geometry page"));
                }
            }
            let bytes = l.pages.iter().map(|p| p.bytes).sum::<u64>();
            if bytes >= previous || bytes > (MAX * STRIDE) as u64 {
                return Err(bad("nondecreasing LOD"));
            }
            previous = bytes;
        }
        if let Some(tree) = &g.clusters {
            tree.validate(g.vertex_count(0).ok_or_else(|| bad("missing geometry"))?)?;
        }
        Ok(g)
    }
    pub fn compile(cache: &Cache, target: &str, input: &[Vertex]) -> io::Result<(Self, Artifact)> {
        if input.is_empty() || input.len() > MAX || !input.len().is_multiple_of(3) {
            return Err(bad("expected triangle soup"));
        }
        let mut source = Vec::with_capacity(input.len() * STRIDE);
        for v in input {
            v.encode(&mut source)?;
        }
        let bake = || -> io::Result<Vec<u8>> {
            let mut min = [f64::INFINITY; 3];
            let mut max = [f64::NEG_INFINITY; 3];
            let mut radius = 0.001f64;
            for v in input {
                radius = radius.max(length(v.position));
                for i in 0..3 {
                    let p = f64::from(v.position[i]);
                    min[i] = min[i].min(p);
                    max[i] = max[i].max(p);
                }
            }
            let extent = (0..3)
                .map(|i| max[i] - min[i])
                .fold(0f64, f64::max)
                .max(1e-10);
            let quant = |p: [f32; 3], n: u32| {
                std::array::from_fn(|i| {
                    (((f64::from(p[i]) - min[i]) / extent * f64::from(n)) as u32).min(n - 1)
                })
            };
            let mut triangles: Vec<_> = input.as_chunks::<3>().0.iter().collect();
            triangles.sort_by_cached_key(|tri| {
                morton(std::array::from_fn(|i| {
                    tri.iter().map(|v| quant(v.position, 1024)[i]).sum::<u32>() / 3
                }))
            });
            let mut levels = Vec::new();
            let mut last = usize::MAX;
            for n in [0, 512, 256, 128, 64, 32, 16, 8, 4, 2] {
                let mut data = Vec::with_capacity(source.len());
                let mut centers = BTreeMap::<[u32; 3], [f32; 3]>::new();
                let mut error = 0f64;
                for tri in &triangles {
                    let mut group = [tri[0], tri[1], tri[2]];
                    if n != 0 {
                        for v in &mut group {
                            let p = *centers.entry(quant(v.position, n)).or_insert(v.position);
                            error =
                                error.max(length(std::array::from_fn(|i| v.position[i] - p[i])));
                            v.position = p;
                        }
                        if group[0].position == group[1].position
                            || group[0].position == group[2].position
                            || group[1].position == group[2].position
                        {
                            continue;
                        }
                    }
                    for v in group {
                        v.encode(&mut data)?;
                    }
                }
                if data.is_empty() {
                    break;
                }
                if data.len() >= last || levels.last().is_some_and(|l: &Level| l.error >= error) {
                    continue;
                }
                last = data.len();
                let pages = data
                    .chunks(PAGE * STRIDE)
                    .map(|page| cache.store(page))
                    .collect::<io::Result<Vec<_>>>()?;
                levels.push(Level { pages, error });
                if last <= PAGE * STRIDE {
                    break;
                }
            }
            Ok(serde_json::to_vec(&Self {
                version: 1,
                clusters: None,
                levels,
                radius,
            })?)
        };
        let mut asset = cache.derive(target, "rigid-morton-1", &[&source], bake)?;
        let geometry = Self::decode(&cache.read(&asset.blob)?)?;
        if asset.hit && geometry.pages().any(|p| cache.read(p).is_err()) {
            let raw = bake()?;
            if digest(&raw) != asset.blob.hash {
                return Err(bad("inconsistent geometry recipe"));
            }
            asset.hit = false;
        }
        Ok((geometry, asset))
    }
    pub fn select(&self, radius_pixels: f64, error_pixels: f64) -> io::Result<usize> {
        if !radius_pixels.is_finite()
            || radius_pixels < 0.
            || !error_pixels.is_finite()
            || error_pixels < 0.
        {
            return Err(bad("invalid projection"));
        }
        Ok(self
            .levels
            .iter()
            .rposition(|l| l.error / self.radius * radius_pixels <= error_pixels)
            .unwrap_or(0))
    }
    /// Larger errors are allowed under pressure, but never mix data from
    /// an incomplete level with the fallback.
    pub fn load(&self, cache: &Cache, desired: usize, limit: u64) -> io::Result<Resident> {
        for index in desired..self.levels.len() {
            let level = &self.levels[index];
            let bytes = level.pages.iter().map(|p| p.bytes).sum::<u64>();
            if bytes > limit {
                continue;
            }
            let mut vertices = Vec::with_capacity(bytes as usize / STRIDE);
            for page in &level.pages {
                let raw = match cache.read(page) {
                    Ok(b) => b,
                    Err(e) if e.kind() == io::ErrorKind::NotFound => break,
                    Err(e) => return Err(e),
                };
                for data in raw.as_chunks::<STRIDE>().0 {
                    vertices.push(Vertex::decode(data)?);
                }
            }
            if vertices.len() as u64 * STRIDE as u64 == bytes {
                return Ok(Resident {
                    index,
                    vertices,
                    bytes,
                });
            }
        }
        Err(bad("no complete geometry level fits the budget"))
    }
    pub fn switch_radius(&self, index: usize, max_error: f64) -> Option<f32> {
        let e = self.levels.get(index)?.error;
        let px = (max_error * self.radius / e) as f32;
        (px.is_finite() && px > 0.).then_some(px)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stream_complete_levels_only_and_repair_missing_pages() -> io::Result<()> {
        let dir = super::super::tests::Scratch::new();
        let cache = Cache::new(&dir.0);
        let mut triangles = Vec::new();
        for i in 0..16 {
            for j in 0..16 {
                for (u, v) in [(0, 0), (1, 0), (0, 1), (1, 0), (1, 1), (0, 1)] {
                    triangles.push(Vertex {
                        position: [(i + u) as f32, 0., (j + v) as f32],
                        normal: [0., 1., 0.],
                        uv: [0.; 2],
                    });
                }
            }
        }
        let (g, record) = Geometry::compile(&cache, "test", &triangles)?;
        assert!(!record.hit && g.levels() >= 2);
        let fine = g.select(1e5, 1.)?;
        let coarse = g.select(0.1, 1.)?;
        assert_eq!(fine, 0);
        assert_eq!(coarse, g.levels() - 1);
        assert_eq!(g.load(&cache, 0, g.bytes(coarse).unwrap())?.index, coarse);
        assert_eq!(g.load(&cache, 0, u64::MAX)?.vertices.len(), triangles.len());
        fs::remove_file(dir.0.join("objects").join(&g.levels[0].pages[1].hash))?;
        assert!(g.load(&cache, 0, u64::MAX)?.index > 0);
        let (_, after) = Geometry::compile(&cache, "test", &triangles)?;
        assert!(!after.hit);
        assert!(Geometry::compile(&cache, "test", &triangles)?.1.hit);
        Ok(())
    }
}
