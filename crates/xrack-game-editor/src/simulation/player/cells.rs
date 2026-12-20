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
    center: Option<Cell>,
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
            center: None,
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
    fn plan(&mut self, at: [f64; 3]) -> io::Result<()> {
        let center = cell(at)?;
        if self.center == Some(center) {
            return Ok(());
        }
        let plan = CellPlan::build(
            &[StreamingSource {
                center,
                full: 1,
                reduced: 2,
                background: 2,
                retain: 2,
            }],
            std::iter::empty(),
        )?;
        let mut remaining = BUDGET;
        let mut wanted = Vec::new();
        for &[x, z] in plan.cells() {
            if let Some(&bytes) = self.charges.get(&[x, z]) {
                if bytes <= remaining {
                    wanted.push(TerrainCell { x, z, lod: 0 });
                    remaining -= bytes;
                } else if x.abs_diff(center[0]) <= 1 && z.abs_diff(center[1]) <= 1 {
                    return Err(invalid("Visible cells exceed the player working set"));
                }
            }
        }
        self.center = Some(center);
        self.wanted = wanted;
        Ok(())
    }
    pub(super) fn prime(&mut self, at: [f64; 3]) -> io::Result<()> {
        self.plan(at)?;
        let center = cell(at)?;
        let visible: Vec<_> = self
            .wanted
            .iter()
            .copied()
            .filter(|c| c.x.abs_diff(center[0]) <= 1 && c.z.abs_diff(center[1]) <= 1)
            .collect();
        self.stream
            .update(&visible, visible.len(), |tile| {
                let batch =
                    Self::read(&self.file, &self.db, key(tile)).map_err(|e| e.to_string())?;
                Ok((batch, self.charges[&key(tile)]))
            })
            .map_err(io::Error::other)?;
        Ok(())
    }
    fn advance(&mut self, at: [f64; 3]) -> io::Result<bool> {
        self.plan(at)?;
        let db = self.db.clone();
        let file = self.file.clone();
        let charges = &self.charges;
        self.stream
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
            .map_err(io::Error::other)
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
    pub fn focus_position(&self) -> [f64; 3] {
        let session = &self.simulation.session;
        session
            .scene
            .objects
            .iter()
            .find(|p| p.kind == "spawn")
            .and_then(|p| session.position(p.id))
            .unwrap_or_default()
    }
    pub fn update_cells(&mut self, observer: [f64; 3]) -> io::Result<bool> {
        match &mut self.pages {
            Some(p) => p.advance(observer),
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
            active: p.stream.cells().count(),
            resident_bytes: u.resident_bytes,
            loading_bytes: u.loading_bytes,
            evictions: u.evictions,
        }
    }
    pub fn static_visuals(&self) -> impl Iterator<Item = &StaticVisual> {
        self.pages
            .iter()
            .flat_map(|p| p.stream.cells().flat_map(|(_, b)| b.iter()))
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
