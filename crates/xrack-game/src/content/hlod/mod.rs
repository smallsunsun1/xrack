//! Offline instance proxies for static cells. Each level is independently
//! readable. Never bake dynamic actors or use a proxy as a gameplay collider.
use super::*;
use crate::partition::{CELL_METERS, SimulationTier};
mod merge;
pub use merge::{BakeMaterial, MergeLevel, MergeSettings, MergedProxy};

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

/// Limit visual representatives independently per cell. Only explicitly
/// listed static asset keys may be grouped. Colliders keep their own row.
#[derive(Clone, Debug, Serialize)]
pub struct AutoHlod {
    pub groupable: BTreeSet<u32>,
    pub medium_rows: usize,
    pub far_rows: usize,
    pub max_scale: f64,
}
#[derive(Default, Debug, Serialize)]
pub struct BakeReport {
    pub cells: usize,
    pub source_rows: usize,
    pub medium_rows: usize,
    pub far_rows: usize,
    pub reused_levels: usize,
    /// Encoded level payloads, counting each resident cell once per tier.
    pub medium_bytes: u64,
    pub far_bytes: u64,
    pub peak_cell: Option<Cell>,
    pub peak_cell_bytes: u64,
    pub published: bool,
}
impl AutoHlod {
    fn representatives(&self, rows: &[Object], limit: usize) -> io::Result<Vec<Object>> {
        let (eligible, mut singles): (Vec<_>, Vec<_>) = rows
            .iter()
            .cloned()
            .partition(|r| r.collision.is_none() && self.groupable.contains(&r.asset));
        for row in &mut singles {
            row.collision = None;
        }
        if rows.len() <= limit {
            singles.extend(eligible);
        } else {
            let allowance = limit
                .checked_sub(singles.len())
                .ok_or_else(|| bad("HLOD budget below protected row count"))?;
            let mut best = None;
            // Nested grids preserve monotonic counts. Select the finest fit,
            // independently of the density of adjacent cells.
            for bins in [1u16, 2, 4, 8, 16, 32, 64, 128, 256] {
                let mut occupied = BTreeSet::new();
                let index = |x: f64| (x / CELL_METERS * f64::from(bins)).floor() as u16;
                for row in &eligible {
                    occupied.insert((
                        row.asset,
                        row.layers,
                        index(row.position[0]),
                        index(row.position[2]),
                    ));
                    if occupied.len() > allowance {
                        break;
                    }
                }
                if occupied.len() > allowance {
                    break;
                }
                best = Some(bins);
                if occupied.len() == eligible.len() {
                    break;
                }
            }
            let bins =
                best.ok_or_else(|| bad("HLOD budget cannot preserve asset and layer boundaries"))?;
            let rules = self
                .groupable
                .iter()
                .map(|&asset| {
                    (
                        asset,
                        ProxyRule {
                            asset,
                            bins,
                            max_scale: self.max_scale,
                        },
                    )
                })
                .collect();
            singles.extend(group(&eligible, &rules));
        }
        singles.sort_unstable_by_key(|obj| obj.id);
        Ok(singles)
    }
}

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
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    merged: BTreeMap<u32, MergedProxy>,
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
        let [width, _, depth] = row.dimensions();
        c.area += width * depth;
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
    /// Reuse unchanged cell recipes across revisions. Validate all proxy
    /// ownership and budgets before replacing the revision-bound index.
    pub fn bake_auto(snapshot: &Snapshot, options: &AutoHlod) -> io::Result<(Self, BakeReport)> {
        Self::prepare_auto(snapshot, options, None, true)
    }
    /// A preview may warm immutable artifacts but cannot replace a live
    /// HLOD index. Enforce the encoded budget before publication.
    pub fn prepare_auto(
        snapshot: &Snapshot,
        options: &AutoHlod,
        max_bytes: Option<u64>,
        publish: bool,
    ) -> io::Result<(Self, BakeReport)> {
        if options.groupable.is_empty()
            || options.groupable.contains(&0)
            || options.groupable.len() > 4096
            || !(1..=MAX_OBJECTS).contains(&options.medium_rows)
            || !(1..=options.medium_rows).contains(&options.far_rows)
            || !(1.0..=64.).contains(&options.max_scale)
        {
            return Err(bad("Invalid automatic HLOD limits or asset keys"));
        }
        let revision = snapshot
            .revision()
            .ok_or_else(|| bad("Empty HLOD input"))?
            .to_owned();
        let mut result = Self {
            revision,
            version: 1,
            cells: vec![],
            merged: Default::default(),
        };
        let mut report = BakeReport::default();
        let keys = serde_json::to_vec(&options.groupable)?;
        for entry in snapshot.cells() {
            let rows = snapshot.read(entry.cell)?;
            let mut level = |limit: usize| -> io::Result<Proxy> {
                let artifact = snapshot.cache.derive(
                    "portable",
                    "auto-hlod-v1",
                    &[
                        entry.payload.hash.as_bytes(),
                        &keys,
                        &(limit as u64).to_le_bytes(),
                        &options.max_scale.to_le_bytes(),
                    ],
                    || Ok(serde_json::to_vec(&options.representatives(&rows, limit)?)?),
                )?;
                let proxies: Vec<Object> =
                    serde_json::from_slice(&snapshot.cache.read(&artifact.blob)?)?;
                if proxies.is_empty()
                    || proxies.len() > limit
                    || !proxies.windows(2).all(|p| p[0].id < p[1].id)
                {
                    return Err(bad("Invalid cached HLOD row count or order"));
                }
                for proxy in &proxies {
                    proxy.check(entry.cell)?;
                    let source = rows
                        .binary_search_by_key(&proxy.id, |row| row.id)
                        .ok()
                        .map(|i| &rows[i])
                        .ok_or_else(|| bad("Proxy does not belong to this cell"))?;
                    if proxy.asset != source.asset
                        || proxy.layers != source.layers
                        || proxy.collision.is_some()
                    {
                        return Err(bad("Invalid proxy identity or collision"));
                    }
                }
                report.reused_levels += usize::from(artifact.hit);
                Ok(Proxy {
                    blob: artifact.blob,
                    count: proxies.len(),
                })
            };
            let medium = level(options.medium_rows).map_err(|e| {
                io::Error::new(e.kind(), format!("Cell {:?} medium tier: {e}", entry.cell))
            })?;
            let far = level(options.far_rows).map_err(|e| {
                io::Error::new(e.kind(), format!("Cell {:?} far tier: {e}", entry.cell))
            })?;
            report.medium_bytes += medium.blob.bytes;
            report.far_bytes += far.blob.bytes;
            let bytes = medium.blob.bytes + far.blob.bytes;
            if bytes > report.peak_cell_bytes {
                report.peak_cell_bytes = bytes;
                report.peak_cell = Some(entry.cell);
            }
            report.cells += 1;
            report.source_rows += rows.len();
            report.medium_rows += medium.count;
            report.far_rows += far.count;
            result.cells.push(Layers {
                cell: entry.cell,
                levels: [medium, far],
            });
        }
        let bytes = report.medium_bytes + report.far_bytes;
        if let Some(limit) = max_bytes
            && bytes > limit
        {
            return Err(io::Error::other(format!(
                "HLOD tiers need {bytes} bytes, limit {limit}, largest cell {:?}",
                report.peak_cell
            )));
        }
        if publish {
            result.publish(snapshot)?;
            report.published = true;
        }
        Ok((result, report))
    }

    /// Write immutable payloads followed by a revision-bound index. Existing
    /// readers keep the earlier blob references until explicitly reopened.
    pub fn bake(snapshot: &Snapshot, medium: &Layer, far: &Layer) -> io::Result<Self> {
        Self::build(snapshot, medium, far, None)
    }
    /// Merge selected static assets per spatial bin and layer mask. Other
    /// assets follow the original instance grouping rules.
    pub fn bake_merged(
        snapshot: &Snapshot,
        medium: &Layer,
        far: &Layer,
        settings: &MergeSettings,
    ) -> io::Result<Self> {
        Self::build(
            snapshot,
            medium,
            far,
            Some(merge::Baker::new(snapshot, settings)?),
        )
    }
    /// Bake the same material atlas and whole-LOD proxies plus independently
    /// refinable geometry. Existing v1 meshes remain readable unchanged.
    pub fn bake_clustered(
        snapshot: &Snapshot,
        medium: &Layer,
        far: &Layer,
        settings: &MergeSettings,
    ) -> io::Result<Self> {
        let mut baker = merge::Baker::new(snapshot, settings)?;
        baker.clustered = true;
        Self::build(snapshot, medium, far, Some(baker))
    }
    /// Allow adjoining coarse pieces to share one atomic refinement page.
    pub fn bake_cluster_dag(
        snapshot: &Snapshot,
        medium: &Layer,
        far: &Layer,
        settings: &MergeSettings,
    ) -> io::Result<Self> {
        let mut baker = merge::Baker::new(snapshot, settings)?;
        baker.dag = true;
        Self::build(snapshot, medium, far, Some(baker))
    }
    pub fn merged(&self) -> &BTreeMap<u32, MergedProxy> {
        &self.merged
    }
    fn build(
        snapshot: &Snapshot,
        medium: &Layer,
        far: &Layer,
        mut baker: Option<merge::Baker<'_>>,
    ) -> io::Result<Self> {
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
        let mut used: BTreeSet<_> = medium
            .values()
            .chain(far.values())
            .map(|r| r.asset)
            .collect();
        let mut cells = Vec::with_capacity(snapshot.cells().len());
        for e in snapshot.cells() {
            let rows = snapshot.read(e.cell)?;
            if baker.is_some() {
                used.extend(rows.iter().map(|r| r.asset));
            }
            let mut bake = |layer: &Layer, far: bool| -> io::Result<Proxy> {
                let group = if let Some(b) = baker.as_mut() {
                    b.merge(&rows, layer, far)?
                } else {
                    group(&rows, layer)
                };
                for object in &group {
                    object.check(e.cell)?;
                }
                let blob = snapshot.cache.store(&serde_json::to_vec(&group)?)?;
                Ok(Proxy {
                    blob,
                    count: group.len(),
                })
            };
            cells.push(Layers {
                cell: e.cell,
                levels: [bake(medium, false)?, bake(far, true)?],
            });
        }
        let merged = baker.map(|b| b.assets).unwrap_or_default();
        if merged.keys().any(|k| used.contains(k)) {
            return Err(bad("merged mesh key overlaps instance key"));
        }
        let result = Self {
            revision,
            version: if merged.is_empty() { 1 } else { 2 },
            cells,
            merged,
        };
        result.publish(snapshot)?;
        Ok(result)
    }
    fn publish(&self, snapshot: &Snapshot) -> io::Result<()> {
        let bytes = serde_json::to_vec(self)?;
        if bytes.len() > MAX_CHUNK {
            return Err(bad("oversized HLOD catalog"));
        }
        Self::decode(snapshot, &bytes)?;
        replace(&Self::path(snapshot), &bytes)
    }
    pub(super) fn installed_path(snapshot: &Snapshot) -> PathBuf {
        snapshot.cache.root.join(format!(
            "hlod-{}.json",
            snapshot.revision().unwrap_or("empty")
        ))
    }
    fn path(snapshot: &Snapshot) -> PathBuf {
        let path = Self::installed_path(snapshot);
        if path.exists() {
            path
        } else {
            snapshot.cache.root.join("hlod.json")
        }
    }
    pub fn open(snapshot: &Snapshot) -> io::Result<Self> {
        Self::decode(snapshot, &limited(&Self::path(snapshot), MAX_CHUNK)?)
    }
    pub(super) fn decode(snapshot: &Snapshot, bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() > MAX_CHUNK {
            return Err(bad("oversized HLOD index"));
        }
        let index: Self = serde_json::from_slice(bytes)?;
        for (&key, asset) in &index.merged {
            if key == 0
                || snapshot.asset(key).is_some()
                || asset.sources == 0
                || asset.sources > MAX_OBJECTS
                || asset.tiles == 0
                || asset.tiles > asset.sources
                || !(1..=500_000).contains(&asset.triangles)
            {
                return Err(bad("invalid HLOD mesh"));
            }
            asset.geometry.check()?;
            asset.atlas.check()?;
        }
        if index.version != if index.merged.is_empty() { 1 } else { 2 }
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
    pub(super) fn payloads(&self) -> impl Iterator<Item = &Blob> {
        self.cells
            .iter()
            .flat_map(|s| s.levels.iter().map(|l| &l.blob))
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
