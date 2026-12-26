//! One speculative scene per installation. Workers only touch immutable
//! scene inputs. Save files, live ECS state and UI bindings stay on the host.
use super::{Assets, PlayerProject, SceneCatalog, invalid, read_map};
use std::{cell::RefCell, collections::BTreeSet, fs, io, path::Path, rc::Rc, sync::Arc};
use xrack_assets::{AssetDatabase, AssetKey, AssetServer, AssetStatus};
use xrack_ecs::Registry;
use xrack_game::map::WorldMap;
use xrack_runtime::SceneScope;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadStatus {
    Cold,
    Pending,
    Ready,
}

// Limit speculative input bytes, including the scene and distinct companions.
// Actual decoded CPU and GPU memory are independent of compressed file sizes.
const PREFETCH_BYTES: usize = 64 * 1024 * 1024;

struct Level {
    map: WorldMap,
    assets: Assets,
}
pub(super) struct Levels {
    db: Arc<AssetDatabase>,
    pool: RefCell<AssetServer<Level>>,
    keys: Vec<AssetKey<Level>>,
    imports: Arc<crate::assets::SharedImports>,
    scope: SceneScope,
}
impl Levels {
    pub(super) fn open(root: &Path, catalog: &SceneCatalog) -> io::Result<Self> {
        let manifest = root.join("assets.json");
        if !manifest.symlink_metadata()?.is_file() || manifest.metadata()?.len() > 16 * 1024 * 1024
        {
            return Err(invalid("Invalid player asset manifest"));
        }
        let db = AssetDatabase::from_manifest(&fs::read(manifest)?)?.resolve(root)?;
        let mut manifest = AssetDatabase::default();
        for (i, name) in catalog.names().iter().enumerate() {
            manifest.register(name, root.join(catalog.file(i)?), Default::default())?;
        }
        let pool = AssetServer::new(manifest, PREFETCH_BYTES, 1);
        let keys = catalog
            .names()
            .iter()
            .map(|name| pool.key(name).ok_or_else(|| invalid("Missing scene key")))
            .collect::<io::Result<_>>()?;
        Ok(Self {
            db: Arc::new(db),
            pool: RefCell::new(pool),
            keys,
            imports: Arc::default(),
            scope: SceneScope::new(),
        })
    }
    fn decode(
        root: &Path,
        catalog: &SceneCatalog,
        index: usize,
        registry: &Registry,
        db: &AssetDatabase,
        imports: &crate::assets::SharedImports,
        mut remaining: u64,
    ) -> io::Result<Level> {
        let mut charge = |path: &Path| -> io::Result<()> {
            remaining = remaining
                .checked_sub(path.metadata()?.len())
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::FileTooLarge,
                        "Level exceeds the prefetch budget",
                    )
                })?;
            Ok(())
        };
        charge(&root.join(catalog.file(index)?))?;
        let map = read_map(root, catalog, index)?;
        let mut keys = BTreeSet::new();
        map.validate_assets(registry, |name| {
            keys.insert(name.to_owned());
            db.source(name).is_some()
        })?;
        for p in &map.objects {
            if db.source(&p.kind).is_some() {
                keys.insert(p.kind.clone());
            }
            if let Some(graph) = crate::materials::effective(&map, p.id)? {
                let program = graph.surface_program().map_err(invalid)?;
                keys.extend(program.textures);
                if let Some((key, _)) = program.normal {
                    keys.insert(key);
                }
            }
        }
        let mut inputs = BTreeSet::new();
        let mut selected = AssetDatabase::default();
        let keys = db.dependency_closure(keys.iter().map(String::as_str))?;
        for key in keys {
            let source = db
                .source(&key)
                .ok_or_else(|| io::Error::other(format!("Missing scene input {key}")))?;
            for path in &source.inputs {
                if inputs.insert(path) {
                    charge(path)?;
                }
            }
            selected.register(&key, source.file.clone(), source.inputs.clone())?;
        }
        let assets = Assets::from_shared(root, &selected, Default::default(), imports)?;
        Ok(Level { map, assets })
    }
    pub(super) fn get(
        &self,
        root: &Path,
        catalog: &SceneCatalog,
        index: usize,
        registry: &Registry,
    ) -> io::Result<(WorldMap, Rc<Assets>)> {
        let mut pool = self.pool.borrow_mut();
        pool.poll();
        let handle = pool
            .resolve(
                self.keys
                    .get(index)
                    .ok_or_else(|| invalid("Unknown scene index"))?,
            )
            .ok_or_else(|| invalid("Missing scene"))?;
        if let Some(level) = pool.get(&handle) {
            let result = (level.map.clone(), Rc::new(level.assets.clone()));
            drop(level);
            pool.trim();
            return Ok(result);
        }
        let data = Self::decode(
            root,
            catalog,
            index,
            registry,
            &self.db,
            &self.imports,
            u64::MAX,
        )?;
        Ok((data.map, Rc::new(data.assets)))
    }
}
impl PlayerProject {
    pub fn preload(&self, index: usize) -> io::Result<LoadStatus> {
        self.catalog.file(index)?;
        let Some(stream) = &self.stream else {
            return Ok(LoadStatus::Cold);
        };
        let status = self.load_status(index);
        if status != LoadStatus::Cold {
            return Ok(status);
        }
        let db = stream.db.clone();
        let imports = stream.imports.clone();
        let root = self.root.clone();
        let catalog = self.catalog.clone();
        let registry = (*self.profile).clone();
        stream
            .pool
            .borrow_mut()
            .request(
                stream.keys[index].key(),
                PREFETCH_BYTES,
                stream.scope.token(),
                move |_, _| {
                    Levels::decode(
                        &root,
                        &catalog,
                        index,
                        &registry,
                        &db,
                        &imports,
                        PREFETCH_BYTES as u64,
                    )
                    .map_err(|e| e.to_string())
                },
            )
            .map_err(io::Error::other)?;
        Ok(LoadStatus::Pending)
    }
    pub fn asset_status(&self, index: usize) -> AssetStatus {
        let Some(stream) = &self.stream else {
            return AssetStatus::Cold;
        };
        let mut pool = stream.pool.borrow_mut();
        pool.poll();
        let Some(key) = stream.keys.get(index) else {
            return AssetStatus::Stale;
        };
        let Some(handle) = pool.resolve(key) else {
            return AssetStatus::Stale;
        };
        pool.status(&handle)
    }
    pub fn load_status(&self, index: usize) -> LoadStatus {
        match self.asset_status(index) {
            AssetStatus::Ready => LoadStatus::Ready,
            AssetStatus::Pending => LoadStatus::Pending,
            _ => LoadStatus::Cold,
        }
    }
}
