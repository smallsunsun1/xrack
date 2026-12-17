//! Offline instance proxies for static cells. Each level is independently
//! readable. Never bake dynamic actors or use a proxy as a gameplay collider.
use super::*;
use crate::partition::{CELL_METERS, SimulationTier};

/// Divide a cell into bins per axis and choose a mesh for each occupied bin.
/// Assets absent from the table keep their individual placements.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct ProxyRule {
    pub asset: u32,
    pub bins: u16,
    /// Upper bound for footprint growth when grouping foliage.
    pub max_scale: f64,
}
pub type Layer = BTreeMap<u32, ProxyRule>;
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Proxy {
    blob: Blob,
    count: usize,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Layers {
    cell: Cell,
    levels: [Proxy; 2],
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Hlod {
    version: u32,
    revision: String,
    cells: Vec<Layers>,
}
#[derive(Default)]
struct Cluster {
    members: Vec<usize>,
    position: [f64; 3],
    rgb: [u64; 3],
    area: f64,
}
fn group(rows: &[Object], layer: &Layer) -> Vec<Object> {
    let mut clusters = BTreeMap::new();
    let mut output = Vec::new();
    for (idx, row) in rows.iter().enumerate() {
        let Some(rule) = layer.get(&row.asset) else {
            let mut single = row.clone();
            single.collision = None;
            output.push(single);
            continue;
        };
        let bin = |i: usize| (row.position[i] / CELL_METERS * f64::from(rule.bins)).floor() as i64;
        let c = clusters
            .entry((row.asset, row.layers, bin(0), bin(2)))
            .or_insert_with(Cluster::default);
        c.members.push(idx);
        c.area += row.scale * row.scale;
        for i in 0..3 {
            c.position[i] += row.position[i];
            c.rgb[i] += u64::from(row.tint[i]);
        }
    }
    for ((asset, _, _, _), c) in clusters {
        let n = c.members.len();
        let center = c.position.map(|x| x / n as f64);
        let distance = |idx: usize| -> f64 {
            (0..3)
                .map(|i| (rows[idx].position[i] - center[i]).powi(2))
                .sum()
        };
        // Representative remains on an authored surface. Input IDs are
        // sorted, making ties and re-cooks deterministic.
        let Some(&index) = c
            .members
            .iter()
            .min_by(|&&a, &&b| distance(a).total_cmp(&distance(b)))
        else {
            continue;
        };
        let rule = layer[&asset];
        let mut proxy = rows[index].clone();
        proxy.asset = rule.asset;
        proxy.tint = c.rgb.map(|v| ((v + n as u64 / 2) / n as u64) as u8);
        proxy.scale = c.area.sqrt().min(proxy.scale * rule.max_scale).min(1e6);
        proxy.collision = None;
        output.push(proxy);
    }
    output.sort_unstable_by_key(|o| o.id);
    output
}
impl Hlod {
    /// Write immutable payloads followed by a revision-bound index. Existing
    /// readers keep the earlier blob references until explicitly reopened.
    pub fn bake(snapshot: &Snapshot, medium: &Layer, far: &Layer) -> io::Result<Self> {
        let revision = snapshot
            .revision()
            .ok_or_else(|| bad("empty HLOD input"))?
            .to_owned();
        for (&key, r) in medium.iter().chain(far) {
            if key == 0
                || r.asset == 0
                || !(1..=256).contains(&r.bins)
                || !(1.0..=64.).contains(&r.max_scale)
            {
                return Err(bad("invalid HLOD bin or mesh rule"));
            }
        }
        let mut cells = Vec::with_capacity(snapshot.cells().len());
        for e in snapshot.cells() {
            let rows = snapshot.read(e.cell)?;
            let bake = |layer: &Layer| -> io::Result<Proxy> {
                let group = group(&rows, layer);
                let blob = snapshot.cache.store(&serde_json::to_vec(&group)?)?;
                Ok(Proxy {
                    blob,
                    count: group.len(),
                })
            };
            cells.push(Layers {
                cell: e.cell,
                levels: [bake(medium)?, bake(far)?],
            });
        }
        let result = Self {
            revision,
            version: 1,
            cells,
        };
        let bytes = serde_json::to_vec(&result)?;
        if bytes.len() > MAX_CHUNK {
            return Err(bad("oversized HLOD catalog"));
        }
        replace(&snapshot.cache.root.join("hlod.json"), &bytes)?;
        Ok(result)
    }
    pub fn open(snapshot: &Snapshot) -> io::Result<Self> {
        let bytes = limited(&snapshot.cache.root.join("hlod.json"), MAX_CHUNK)?;
        let index: Self = serde_json::from_slice(&bytes)?;
        if index.version != 1
            || !index.matches(snapshot)
            || index.cells.len() != snapshot.cells().len()
        {
            return Err(bad("stale HLOD catalog"));
        }
        for (e, p) in snapshot.cells().iter().zip(&index.cells) {
            if e.cell != p.cell {
                return Err(bad("invalid HLOD cell"));
            }
            for proxy in &p.levels {
                proxy.blob.check()?;
                if !(1..=e.objects.len()).contains(&proxy.count) {
                    return Err(bad("invalid HLOD count"));
                }
            }
        }
        Ok(index)
    }
    pub fn matches(&self, snapshot: &Snapshot) -> bool {
        Some(self.revision.as_str()) == snapshot.revision()
    }
    fn proxy(&self, cell: Cell, tier: SimulationTier) -> Option<&Proxy> {
        let i = self.cells.binary_search_by_key(&cell, |p| p.cell).ok()?;
        let level = match tier {
            SimulationTier::Reduced => 0,
            SimulationTier::Background => 1,
            SimulationTier::Full => return None,
        };
        Some(&self.cells[i].levels[level])
    }
    /// Encoded bytes and placement count for admission before any read.
    pub fn cost(&self, cell: Cell, tier: SimulationTier) -> Option<(usize, usize)> {
        self.proxy(cell, tier)
            .map(|p| (p.blob.bytes as usize, p.count))
    }
    pub fn read(
        &self,
        snapshot: &Snapshot,
        cell: Cell,
        tier: SimulationTier,
    ) -> io::Result<Vec<Object>> {
        if !self.matches(snapshot) {
            return Err(bad("HLOD snapshot changed"));
        }
        if tier == SimulationTier::Full {
            return snapshot.read(cell);
        }
        let proxy = self
            .proxy(cell, tier)
            .ok_or_else(|| bad("unknown HLOD cell"))?;
        let entry = snapshot.entry(cell).ok_or_else(|| bad("unknown cell"))?;
        let rows: Vec<Object> = serde_json::from_slice(&snapshot.cache.read(&proxy.blob)?)?;
        if rows.len() != proxy.count || !rows.windows(2).all(|p| p[0].id < p[1].id) {
            return Err(bad("invalid HLOD payload"));
        }
        for row in &rows {
            row.check(cell)?;
            if row.collision.is_some() || entry.objects.binary_search(&row.id).is_err() {
                return Err(bad("unowned HLOD placement"));
            }
        }
        Ok(rows)
    }
}
