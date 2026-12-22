//! Read only the spatial cells around the current observer. Gameplay and
//! collision remain in the main ECS world. Eviction only removes visuals.
use super::{PlayerSession, invalid};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::Path,
    sync::{Arc, Mutex},
};
use xrack_assets::{AssetDatabase, TerrainCell, TerrainStream};
use xrack_ecs::Reflect;
use xrack_game::{
    map::SceneArchive,
    partition::{Cell, CellPlan, StreamingSource, WorldPosition},
    scene::SceneTransform,
};
use xrack_runtime::{Color, MeshAsset3D};

const BUDGET: usize = 32 << 20;
#[derive(Debug, Clone, Copy, Default)]
pub struct CellUsage {
    pub total: usize,
    pub wanted: usize,
    pub observers: usize,
    pub missing_near: usize,
    pub prefetched: usize,
    pub active: usize,
    pub resident_bytes: usize,
    pub loading_bytes: usize,
    pub evictions: u64,
}
pub struct StaticVisual {
    pub id: u32,
    pub kind: String,
    pub pose: SceneTransform,
    pub tint: Option<Color>,
    pub model: MeshAsset3D,
}
type Batch = Vec<StaticVisual>;
pub(super) struct Pages {
    file: Arc<Mutex<SceneArchive>>,
    db: Arc<AssetDatabase>,
    charges: BTreeMap<Cell, usize>,
    stream: TerrainStream<Batch>,
    wanted: Vec<TerrainCell>,
    centers: Vec<Cell>,
    forecast: Vec<Cell>,
    near: usize,
    visible: usize,
    view_changed: bool,
}
fn cell(at: [f64; 3]) -> io::Result<Cell> {
    Ok(WorldPosition::new([0, 0], at)?.cell)
}
fn key(cell: TerrainCell) -> Cell {
    [cell.x, cell.z]
}

impl Pages {
    pub(super) fn open(root: &Path, scene: &str) -> io::Result<Option<Self>> {
        let file = root.join(format!("{scene}.xrcells"));
        if !file.try_exists()? {
            return Ok(None);
        }
        if file.canonicalize()? != file || !file.is_file() {
            return Err(invalid("Expected a local static scene archive"));
        }
        let archive = SceneArchive::open(&file)?;
        let db = AssetDatabase::from_manifest(&std::fs::read(root.join("assets.json"))?)?
            .resolve(root)?;
        let mut charges = BTreeMap::<Cell, usize>::new();
        for page in archive.pages() {
            let amount = charges.entry(page.cell).or_default();
            *amount = amount.saturating_add(page.bytes()).saturating_add(
                page.count
                    .saturating_mul(std::mem::size_of::<StaticVisual>()),
            );
            if *amount > BUDGET {
                return Err(invalid("Static cell exceeds the player working set"));
            }
        }
        Ok(Some(Self {
            file: Arc::new(Mutex::new(archive)),
            db: Arc::new(db),
            charges,
            stream: TerrainStream::with_workers(BUDGET, 2),
            wanted: Vec::new(),
            centers: Vec::new(),
            forecast: Vec::new(),
            near: 0,
            visible: 0,
            view_changed: false,
        }))
    }
    fn read(file: &Mutex<SceneArchive>, db: &AssetDatabase, at: Cell) -> io::Result<Batch> {
        // Pin the archive and parse its directory once. Release the cursor
        // before potentially expensive mesh imports on the two Tokio workers.
        let rows = file
            .lock()
            .map_err(|_| invalid("Cell archive lock failed"))?
            .read_cell(at)?;
        let mut objects = Vec::new();
        let mut selected = AssetDatabase::default();
        for row in rows {
            if row.parent.is_some()
                || row.local.is_none()
                || row
                    .components
                    .keys()
                    .any(|k| !matches!(k.as_str(), "Appearance" | "Visual"))
            {
                return Err(invalid(
                    "Static cell contains gameplay components or parent links",
                ));
            }
            let visual = if let Some(fields) = row.components.get("Visual") {
                let mut v = crate::play::Visual::default();
                for (name, value) in fields {
                    if name != "$version" {
                        v.write_field(name, value).map_err(io::Error::other)?;
                    }
                }
                Some(v)
            } else {
                None
            };
            let name = visual
                .as_ref()
                .and_then(|v| v.model.key())
                .or_else(|| db.source(&row.kind).map(|_| row.kind.as_str()))
                .map(str::to_owned);
            if let Some(name) = &name {
                let src = db
                    .source(name)
                    .ok_or_else(|| invalid("Missing static model"))?;
                selected.register(name, src.file.clone(), src.inputs.clone())?;
            }
            let tint =
                visual.map(|v| Color(u32::from_be_bytes([v.tint[0], v.tint[1], v.tint[2], 255])));
            objects.push((
                StaticVisual {
                    id: row.id,
                    kind: row.kind,
                    pose: row.world,
                    tint,
                    model: Default::default(),
                },
                name,
            ));
        }
        let models = crate::assets::models(&selected)?;
        objects
            .into_iter()
            .map(|(mut object, name)| {
                if let Some(name) = name {
                    object.model = models
                        .get(&name)
                        .ok_or_else(|| invalid("Static reference is not a model"))?
                        .clone();
                }
                Ok(object)
            })
            .collect()
    }
    fn plan(&mut self, observers: &[[f64; 3]], ahead: &[[f64; 3]]) -> io::Result<()> {
        if observers.is_empty() || observers.len() > 32 || ahead.len() > 32 {
            return Err(invalid(
                "Supply 1 to 32 cell observers and at most 32 forecast positions",
            ));
        }
        let canonical = |v: &[[f64; 3]]| -> io::Result<Vec<Cell>> {
            let mut cells = v
                .iter()
                .copied()
                .map(cell)
                .collect::<io::Result<Vec<_>>>()?;
            cells.sort_unstable();
            cells.dedup();
            Ok(cells)
        };
        let centers = canonical(observers)?;
        let forecast = canonical(ahead)?;
        if self.centers == centers && self.forecast == forecast {
            return Ok(());
        }
        let ring = |centers: &[Cell], radius: u8| {
            CellPlan::build(
                &centers
                    .iter()
                    .map(|&center| StreamingSource {
                        center,
                        full: 1,
                        reduced: radius,
                        background: radius,
                        retain: radius,
                    })
                    .collect::<Vec<_>>(),
                std::iter::empty(),
            )
        };
        let front = ring(&centers, 2)?;
        let predicted = ring(&forecast, 1)?;
        let mut remaining = BUDGET;
        let mut wanted = Vec::new();
        let mut near = 0;
        for &[x, z] in front.cells() {
            let coord = [x, z];
            let required = front.tier(coord) == Some(xrack_game::partition::SimulationTier::Full);
            if let Some(&bytes) = self.charges.get(&coord) {
                if bytes <= remaining {
                    wanted.push(TerrainCell { x, z, lod: 0 });
                    remaining -= bytes;
                    near += usize::from(required);
                } else if required {
                    return Err(invalid("Visible cells exceed the player working set"));
                }
            }
        }
        let visible = wanted.len();
        // Predicted content is lowest priority and stays outside the draw
        // list until the real observer reaches the corresponding region.
        for &[x, z] in predicted.cells() {
            if front.tier([x, z]).is_none()
                && let Some(&bytes) = self.charges.get(&[x, z])
                && bytes <= remaining
            {
                wanted.push(TerrainCell { x, z, lod: 0 });
                remaining -= bytes;
            }
        }
        self.view_changed |= self.wanted[..self.visible] != wanted[..visible];
        self.visible = visible;
        self.wanted = wanted;
        self.near = near;
        self.centers = centers;
        self.forecast = forecast;
        Ok(())
    }
    fn showing(&self, tile: TerrainCell) -> bool {
        self.centers
            .iter()
            .any(|p| tile.x.abs_diff(p[0]) <= 2 && tile.z.abs_diff(p[1]) <= 2)
    }
    pub(super) fn prime(&mut self, at: &[[f64; 3]]) -> io::Result<()> {
        self.plan(at, &[])?;
        let visible = &self.wanted[..self.near];
        self.stream
            .update(visible, visible.len(), |tile| {
                let batch =
                    Self::read(&self.file, &self.db, key(tile)).map_err(|e| e.to_string())?;
                Ok((batch, self.charges[&key(tile)]))
            })
            .map_err(io::Error::other)?;
        Ok(())
    }
    fn advance(&mut self, observers: &[[f64; 3]], ahead: &[[f64; 3]]) -> io::Result<bool> {
        self.plan(observers, ahead)?;
        let db = self.db.clone();
        let file = self.file.clone();
        let charges = &self.charges;
        let changed = self
            .stream
            .update_async(
                &self.wanted,
                2,
                |tile| charges[&key(tile)],
                move |tile, token| {
                    if !token.is_alive() {
                        return Err("Cell request expired".into());
                    }
                    Self::read(&file, &db, key(tile)).map_err(|e| e.to_string())
                },
            )
            .map_err(io::Error::other)?;
        Ok(std::mem::take(&mut self.view_changed) || changed)
    }
    pub(super) fn verify(&self, mut ids: BTreeSet<u32>) -> io::Result<()> {
        for &at in self.charges.keys() {
            for row in Self::read(&self.file, &self.db, at)? {
                if !ids.insert(row.id) {
                    return Err(invalid("Duplicate static object ID"));
                }
            }
        }
        Ok(())
    }
}
impl PlayerSession {
    pub(super) fn local_centers(&self) -> Vec<[f64; 3]> {
        let s = &self.simulation.session;
        let mut centers = Vec::new();
        if let Some(c) = s.campaign() {
            for player in &c.config.players {
                if let Some(p) = c.actor(&player.id).and_then(|id| s.position(id)) {
                    centers.push(p);
                }
            }
        }
        if centers.is_empty() {
            centers.push(self.focus_position());
        }
        centers
    }
    pub fn focus_position(&self) -> [f64; 3] {
        let session = &self.simulation.session;
        if let Some(c) = session.campaign()
            && let Some(anchor) = c
                .config
                .players
                .iter()
                .find_map(|p| c.actor(&p.id).and_then(|id| session.position(id)))
        {
            return anchor;
        }
        session
            .scene
            .objects
            .iter()
            .find(|p| p.kind == "spawn")
            .and_then(|p| session.position(p.id))
            .unwrap_or_default()
    }
    pub fn update_cells(&mut self, observer: [f64; 3]) -> io::Result<bool> {
        self.update_cell_views(&[observer], &[])
    }
    pub fn update_local_cells(&mut self) -> io::Result<bool> {
        if self.pages.is_none() {
            return Ok(false);
        }
        let centers = self.local_centers();
        let s = &self.simulation.session;
        let mut ahead = Vec::new();
        if let Some(c) = s.campaign() {
            let t = s.runtime.app.time();
            for seat in &c.config.players {
                if let Some(e) = c.actor(&seat.id).and_then(|id| s.entity(id))
                    && let Some(m) = s
                        .runtime
                        .app
                        .world
                        .get::<xrack_game::transform::GlobalTransform>(e)
                    && m.interpolates(t.tick)
                {
                    let a = m.sample(t.tick, 0.).origin();
                    let b = m.current.origin();
                    let look = 0.5 / t.delta.as_secs_f64();
                    ahead.push([
                        b.x + ((b.x - a.x) * look).clamp(-256., 256.),
                        b.y,
                        b.z + ((b.z - a.z) * look).clamp(-256., 256.),
                    ]);
                }
            }
        }
        self.update_cell_views(&centers, &ahead)
    }
    pub fn update_cell_views(
        &mut self,
        observers: &[[f64; 3]],
        ahead: &[[f64; 3]],
    ) -> io::Result<bool> {
        match &mut self.pages {
            Some(p) => p.advance(observers, ahead),
            None => Ok(false),
        }
    }
    pub fn cell_usage(&self) -> CellUsage {
        let Some(p) = &self.pages else {
            return CellUsage::default();
        };
        let u = p.stream.usage();
        CellUsage {
            total: p.charges.len(),
            wanted: p.wanted.len(),
            active: p
                .stream
                .cells()
                .filter(|(tile, _)| p.showing(*tile))
                .count(),
            observers: p.centers.len(),
            prefetched: p
                .stream
                .cells()
                .filter(|(tile, _)| !p.showing(*tile))
                .count(),
            missing_near: p.wanted[..p.near]
                .iter()
                .filter(|&&tile| p.stream.token(tile).is_none())
                .count(),
            resident_bytes: u.resident_bytes,
            loading_bytes: u.loading_bytes,
            evictions: u.evictions,
        }
    }
    pub fn static_visuals(&self) -> impl Iterator<Item = &StaticVisual> {
        self.pages.iter().flat_map(|p| {
            p.stream
                .cells()
                .filter(|(tile, _)| p.showing(*tile))
                .flat_map(|(_, b)| b.iter())
        })
    }
    pub fn verify_cells(&self) -> io::Result<()> {
        if let Some(p) = &self.pages {
            p.verify(
                self.simulation
                    .session
                    .scene
                    .objects
                    .iter()
                    .map(|row| row.id)
                    .collect(),
            )?;
        }
        Ok(())
    }
}
