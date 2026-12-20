//! Per-scene vegetation residency and instance batches shared by all viewports.
use super::{Region, Studio, WorldMap, dimensions};
use std::{collections::BTreeMap, io, path::Path};
use xrack_assets::{TerrainCell, TerrainStream};
use xrack_game::{
    foliage::{Foliage, Ground, PageFile, Plant, Proxy, Species, cell},
    partition::{Cell, CellPlan, SimulationTier},
};
use xrack_runtime::MeshAsset3D;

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
use crate::scenery::{Placement, Rows, build_batches};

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
        let forest = build_batches(batches, &key.overrides, &mut self.meshes)?
            .into_iter()
            .map(|(model, table)| crate::studio_ui::Grove { model, table })
            .collect();
        ui.set_forest(forest);
        ui.set_visible_plants(visible as i64);
        ui.set_proxy_count(proxies);
        ui.set_loaded_cells(resident);
        self.shown = Some(key);
        Ok(())
    }
}
