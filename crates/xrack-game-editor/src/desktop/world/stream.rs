//! Per-scene vegetation residency and instance batches shared by all viewports.
use super::{Region, Studio, WorldMap, dimensions};
use std::{collections::BTreeMap, io, path::Path};
use xrack_assets::{TerrainCell, TerrainStream};
use xrack_game::{
    foliage::{Foliage, Ground, PageFile, Plant, Proxy, Species, cell, mesh},
    partition::{Cell, CellPlan, SimulationTier},
};
use xrack_runtime::{InstanceTable3D, MeshAsset3D, scene3d::MAX_MESH_INSTANCES};

pub(crate) struct Frame<'a> {
    pub region: Region,
    pub source: Cell,
    pub playing: bool,
    pub proxies: bool,
    pub path: &'a Path,
    pub assets: &'a BTreeMap<String, MeshAsset3D>,
}
#[derive(PartialEq)]
struct ViewKey {
    overrides: BTreeMap<Species, MeshAsset3D>,
    region: Region,
    player: Option<Cell>,
    radius: u8,
    proxies: bool,
}

// A corrupt page is still a completed request. Keep its proxy and allow
// other cells to finish instead of retrying it on every frame.
type Resident = Result<Vec<Plant>, String>;
struct Source {
    snapshot: Foliage,
    inline: BTreeMap<Cell, Vec<Plant>>,
    clusters: BTreeMap<Cell, Vec<Proxy>>,
    stream: Option<(PageFile, TerrainStream<Resident>)>,
}
impl Source {
    fn open(map: &WorldMap, path: &Path) -> io::Result<Self> {
        let snapshot = map.scene.foliage.clone();
        let mut inline = BTreeMap::<Cell, Vec<Plant>>::new();
        let clusters;
        let mut stream = None;
        if let Some(pages) = snapshot.pages() {
            let file = PageFile::open(
                path,
                &snapshot,
                map.extent()
                    .ok_or_else(|| io::Error::other("Invalid dimensions"))?,
            )?;
            stream = Some((file, TerrainStream::with_workers(512 * 1024, 3)));
            clusters = pages.iter().map(|p| (p.cell, p.proxies.clone())).collect();
        } else {
            for &row in snapshot.plants().unwrap_or_default() {
                inline.entry(cell(row.0)).or_default().push(row);
            }
            clusters = inline
                .iter()
                .map(|(&at, rows)| (at, Proxy::cluster(rows)))
                .collect();
        }
        Ok(Self {
            snapshot,
            inline,
            clusters,
            stream,
        })
    }
}
#[derive(Default)]
pub(crate) struct Forest {
    source: Option<Source>,
    shown: Option<ViewKey>,
    meshes: BTreeMap<(Species, bool), MeshAsset3D>,
    pending: usize,
    error: Option<String>,
}
type Rows = BTreeMap<(Species, bool), Vec<[[f32; 4]; 5]>>;

struct Placement {
    ground_pos: [u32; 2],
    kind: Species,
    size: u8,
    turn: u16,
    cluster: Option<[u8; 2]>,
}
impl Placement {
    fn push(self, rows: &mut Rows, ground: Ground<'_>, scale: f64, simple: bool) {
        let Self {
            ground_pos,
            kind,
            size,
            turn,
            cluster,
        } = self;
        let [x, z] = std::array::from_fn(|i| {
            ((f64::from(ground_pos[i]) - f64::from(ground.extent[i]) * 0.5) / scale) as f32
        });
        let y = ground.height(ground_pos) as f32;
        let diameter = kind.spacing() as f32 * f32::from(size) / 100. / scale as f32;
        let [w, d] = cluster
            .unwrap_or_default()
            .map(|a| diameter + f32::from(a) / scale as f32);
        let (s, c) = (f32::from(turn) * std::f32::consts::TAU / 65536.).sin_cos();
        let variation = 0.76 + f32::from(turn % 121) / 520.;
        rows.entry((kind, simple)).or_default().push([
            [c * w, 0., s * d, x],
            [0., diameter, 0., y],
            [-s * w, 0., c * d, z],
            [variation, variation, variation, 1.],
            [0.; 4],
        ]);
    }
}

impl Forest {
    pub fn invalidate(&mut self) {
        self.shown = None;
        self.error = None;
    }
    pub fn show(&mut self, ui: &mut Studio, map: &WorldMap, frame: Frame<'_>) {
        if self
            .source
            .as_ref()
            .is_none_or(|s| !s.snapshot.same_snapshot(&map.scene.foliage))
        {
            self.invalidate();
            self.pending = 0;
            ui.set_world_error(String::new());
            self.source = None;
            ui.set_forest(Vec::new());
            ui.set_plant_count(map.scene.foliage.len() as i64);
            ui.set_visible_plants(0);
            ui.set_proxy_count(0);
            ui.set_loaded_cells(0);
            ui.set_world_pending(0);
            match Source::open(map, frame.path) {
                Ok(source) => self.source = Some(source),
                Err(e) => {
                    ui.set_world_error(e.to_string());
                    return;
                }
            }
        }
        if self.error.is_some() {
            return;
        }
        if let Err(e) = self.update(ui, map, frame) {
            self.error = Some(e.to_string());
            ui.set_world_error(e.to_string());
            ui.set_world_pending(0);
        }
    }

    fn update(&mut self, ui: &mut Studio, map: &WorldMap, frame: Frame<'_>) -> io::Result<()> {
        let Some(src) = self.source.as_mut() else {
            return Ok(());
        };
        let key = ViewKey {
            overrides: map
                .scene
                .foliage_meshes
                .iter()
                .filter_map(|(&kind, name)| frame.assets.get(name).map(|mesh| (kind, mesh.clone())))
                .collect(),
            region: frame.region,
            player: frame.playing.then_some(frame.source),
            radius: map.scene.stream_quality.radius(),
            proxies: frame.proxies || frame.playing,
        };
        let same = self.shown.as_ref() == Some(&key);
        if same && self.pending == 0 {
            return Ok(());
        }
        let plan = if let Some(center) = key.player {
            Some(CellPlan::build(
                &[super::source_for(map, center)],
                std::iter::empty(),
            )?)
        } else {
            None
        };
        let tier = |at: Cell| {
            if let Some(plan) = &plan {
                return plan.tier(at);
            }
            if frame.region.includes(at) {
                Some(SimulationTier::Full)
            } else {
                None
            }
        };
        let active = if let Some((file, stream)) = src.stream.as_mut() {
            let file = file.clone();
            let wanted: Vec<_> = plan
                .as_ref()
                .map_or_else(
                    || src.clusters.keys().copied().collect(),
                    |plan| plan.cells().to_vec(),
                )
                .into_iter()
                .filter(|&at| {
                    src.clusters.contains_key(&at)
                        && matches!(
                            tier(at),
                            Some(SimulationTier::Full | SimulationTier::Reduced)
                        )
                })
                .map(|[x, z]| TerrainCell { x, z, lod: 0 })
                .collect();
            let pages = src.snapshot.pages().unwrap_or_default();
            let changed = stream
                .update_async(
                    &wanted,
                    3,
                    |key| {
                        pages
                            .binary_search_by_key(&[key.x, key.z], |p| p.cell)
                            .map_or(0, |i| {
                                pages[i].count as usize * std::mem::size_of::<Plant>()
                            })
                    },
                    move |key, token| {
                        if !token.is_alive() {
                            return Err("Cell load canceled".to_string());
                        }
                        Ok(file.read([key.x, key.z]).map_err(|e| e.to_string()))
                    },
                )
                .map_err(io::Error::other)?;
            self.pending = wanted.len().saturating_sub(stream.cells().count());
            ui.set_world_pending(self.pending as i64);
            if same && !changed {
                return Ok(());
            }
            ui.set_world_error(String::new());
            let mut active = BTreeMap::new();
            for (p, data) in stream.cells() {
                match data {
                    Ok(rows) => {
                        active.insert([p.x, p.z], rows.as_slice());
                    }
                    Err(reason) => ui.set_world_error(format!(
                        "Foliage cells {},{} Distant proxies retained · {reason}",
                        p.x, p.z
                    )),
                }
            }
            active
        } else {
            BTreeMap::new()
        };
        let mut batches = Rows::new();
        let (mut visible, mut proxies, mut resident) = (0, 0, 0);
        let ground = Ground {
            extent: map
                .extent()
                .ok_or_else(|| io::Error::other("Invalid map dimensions"))?,
            terrain: map.scene.terrain.as_ref(),
        };
        let scale = dimensions(map).2;
        for (&at, canopies) in &src.clusters {
            let detail = tier(at);
            if matches!(detail, Some(SimulationTier::Full | SimulationTier::Reduced))
                && let Some(rows) = active
                    .get(&at)
                    .copied()
                    .or_else(|| src.inline.get(&at).map(Vec::as_slice))
            {
                visible += rows.len();
                resident += 1;
                for &Plant(ground_pos, kind, size, turn) in rows {
                    Placement {
                        ground_pos,
                        kind,
                        size,
                        turn,
                        cluster: None,
                    }
                    .push(
                        &mut batches,
                        ground,
                        scale,
                        detail == Some(SimulationTier::Reduced),
                    );
                }
            } else if key.proxies {
                for p in canopies {
                    Placement {
                        ground_pos: p.center,
                        kind: p.species,
                        size: p.scale,
                        turn: (p.center[0].wrapping_mul(1237) ^ p.center[1].wrapping_mul(7477))
                            as u16,
                        cluster: Some(p.span),
                    }
                    .push(&mut batches, ground, scale, true);
                    proxies += 1;
                }
            }
        }
        let mut forest = Vec::new();
        for (group, mut instances) in batches {
            let model = if !group.1
                && let Some(custom) = key.overrides.get(&group.0)
            {
                // Normalize imported pivots and dimensions once per batch.
                // Rotate the offset by each placement's basis before translation.
                let bounds = custom.bounds();
                if !bounds.valid() {
                    return Err(io::Error::other("Foliage model has no visible geometry"));
                }
                let size = bounds.size();
                let unit = (size.x.max(size.y).max(size.z) as f32).max(1e-4);
                let center = bounds.center();
                let pivot = [center.x as f32, bounds.min().y as f32, center.z as f32];
                for matrix in &mut instances {
                    for row in &mut matrix[..3] {
                        for axis in 0..3 {
                            row[axis] /= unit;
                            row[3] -= pivot[axis] * row[axis];
                        }
                    }
                }
                custom
            } else {
                if let std::collections::btree_map::Entry::Vacant(entry) = self.meshes.entry(group)
                {
                    entry.insert(mesh::model(group.0, group.1)?);
                }
                &self.meshes[&group]
            };
            for part in instances.chunks(MAX_MESH_INSTANCES) {
                let table = InstanceTable3D::from_rows(part.iter().copied())
                    .ok_or_else(|| io::Error::other("Instance transform out of range"))?;
                forest.push(crate::studio_ui::Grove {
                    model: model.clone(),
                    table,
                });
            }
        }
        ui.set_forest(forest);
        ui.set_visible_plants(visible as i64);
        ui.set_proxy_count(proxies);
        ui.set_loaded_cells(resident);
        self.shown = Some(key);
        Ok(())
    }
}
