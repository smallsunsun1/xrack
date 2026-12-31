//! Discover the files owned by a cooked art/effect manifest. Game releases
//! and selected Studio packs follow the same dependency and validation rules.
use super::{digest, read};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::{Component, Path, PathBuf},
};
use xrack_assets::AssetDatabase;
use xrack_game::{
    art2d::{Book, LightMap, WorldIndex},
    vfx::{Archive, EffectGraph, Output},
};

type Result<T> = std::result::Result<T, String>;
fn extension(path: &Path) -> &str {
    path.extension().and_then(|s| s.to_str()).unwrap_or("")
}
fn supported(path: &Path) -> bool {
    matches!(
        extension(path),
        "xrworld"
            | "xratlas"
            | "xrsprite"
            | "xrsim"
            | "xrvfx"
            | "xrwater"
            | "xrstage"
            | "xrskill"
            | "xrfxtype"
    )
}

/// Work on a clone. A missing page, broken tile or escaped reference leaves
/// the caller's catalog untouched. Retain the exact source descriptors for Cook.
pub fn include(
    root: &Path,
    db: &mut AssetDatabase,
    documents: &mut BTreeMap<PathBuf, Vec<u8>>,
) -> io::Result<()> {
    let root = root.canonicalize()?;
    let mut next = db.clone();
    let mut frozen = BTreeMap::new();
    for (key, source) in db.iter().filter(|(_, s)| supported(&s.file)) {
        let mut files = Sources {
            root: &root,
            seen: BTreeSet::new(),
            frozen: &mut frozen,
        };
        files
            .visit(&source.file)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("Asset {key}: {e}")))?;
        let mut inputs = source.inputs.clone();
        inputs.extend(files.seen);
        if inputs != source.inputs {
            next.register(key, source.file.clone(), inputs)?;
        }
    }
    for (path, bytes) in &frozen {
        if documents.get(path).is_some_and(|old| old != bytes) {
            return Err(io::Error::other("Resource changed during packaging"));
        }
    }
    documents.extend(frozen);
    *db = next;
    Ok(())
}
struct Sources<'a> {
    root: &'a Path,
    seen: BTreeSet<PathBuf>,
    frozen: &'a mut BTreeMap<PathBuf, Vec<u8>>,
}
impl Sources<'_> {
    fn resolve(&mut self, path: &Path) -> Result<PathBuf> {
        if path
            .components()
            .any(|v| !matches!(v, Component::Normal(_)))
            || path.to_str().is_none_or(|s| s.contains(':'))
        {
            return Err(format!(
                "Expected a relative asset path, got {}",
                path.display()
            ));
        }
        let file = self.root.join(path);
        let real = file
            .canonicalize()
            .map_err(|e| format!("Missing input {}: {e}", file.display()))?;
        if !real.starts_with(self.root) || !file.is_file() || file.is_symlink() {
            return Err(format!("Expected a local asset file at {}", path.display()));
        }
        let key = PathBuf::from(
            path.to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "/"),
        );
        self.seen.insert(key);
        Ok(real)
    }
    fn page(&mut self, dir: &Path, key: &str, suffix: &str, cap: usize) -> Result<Vec<u8>> {
        let path = dir.join(key);
        let bytes = read(&self.resolve(&path)?, cap)?;
        if format!("{}.{}", digest(&bytes), suffix) != key {
            return Err(format!("Damaged {suffix} payload {}", path.display()));
        }
        Ok(bytes)
    }
    fn atlas(&mut self, dir: &Path, bytes: &[u8]) -> Result<Book> {
        let book = Book::decode(bytes)?;
        for meta in &book.pages {
            let image = self.page(dir, &meta.file, "png", 80 << 20)?;
            if xrack_assets::decode_png(&image)?.size != meta.size {
                return Err(format!("Mismatched page dimensions for {}", meta.file));
            }
        }
        Ok(book)
    }
    fn stage_input(&mut self, path: &Path) -> Result<()> {
        match extension(path) {
            "xrwater" | "xratlas" | "xrvfx" | "xrworld" | "xrfxtype" => self.visit(path),
            "xrskill" if !self.seen.contains(path) => self.visit(path),
            "xrskill" => Ok(()),
            "xra" => {
                let actual = self.resolve(path)?;
                let name = path
                    .file_name()
                    .and_then(|v| v.to_str())
                    .ok_or("Invalid mesh name")?;
                if !xrack_game::asset_id::matches(name, &read(&actual, 256 << 20)?) {
                    return Err(format!("Damaged stage geometry {name}"));
                }
                Ok(())
            }
            "xrstage" => Err("Nested stages are not supported".into()),
            _ => self.resolve(path).map(drop),
        }
    }
    fn visit(&mut self, entry: &Path) -> Result<()> {
        let path = self.resolve(entry)?;
        let dir = entry.parent().ok_or("Asset needs a directory")?;
        let bytes = read(&path, 64 << 20)?;
        match extension(entry) {
            "xrstage" => {
                let s = xrack_game::stage2d::Scene::decode(&bytes)?;
                for input in s.files() {
                    self.stage_input(&dir.join(input))?;
                }
                let plan = xrack_game::stage2d::Plan::prepare(
                    s,
                    xrack_game::vfx::DeviceTier::Desktop,
                    |name| read(&self.resolve(&dir.join(name))?, 64 << 20),
                )?;
                for (skill, cast) in plan.skills.iter().zip(&plan.scene.casts) {
                    for tier in xrack_game::vfx::DeviceTier::ALL {
                        skill
                            .graph
                            .compile(skill.class.limits(tier, cast.critical))?;
                    }
                }
            }
            "xrskill" => {
                let s = xrack_game::stage2d::Skill::decode(&bytes)?;
                for input in s.files() {
                    self.stage_input(&dir.join(input))?;
                }
            }
            "xrfxtype" => {
                xrack_game::vfx::EffectType::decode(&bytes)?;
            }
            "xrwater" => {
                xrack_game::liquid::Recipe::decode(&bytes)?;
            }
            "xratlas" => {
                self.atlas(dir, &bytes)?;
            }
            "xrworld" => {
                let index = WorldIndex::decode(&bytes)?;
                let mut map = index.world()?;
                index
                    .load_light_map(|file| self.page(dir, file, "xrlight", LightMap::MAX_BYTES))?;
                for sector in &index.irradiance {
                    let data = self.page(dir, &sector.file, "xrlight", LightMap::MAX_BYTES)?;
                    index.validate_page(sector, &data)?;
                }
                if let Some(key) = &index.atlas {
                    let metadata = self.page(dir, key, "xratlas", 64 << 20)?;
                    let atlas = self.atlas(dir, &metadata)?;
                    index.lights.validate(atlas.pages.len())?;
                    for tile in index.palette.values() {
                        for name in std::iter::once(&tile.frame)
                            .chain(tile.animation.iter().map(|(k, _)| k))
                        {
                            if !atlas.sprites.contains_key(name) {
                                return Err(format!("Missing map sprite '{name}'"));
                            }
                        }
                    }
                    self.pin(dir.join(key), metadata)?;
                }
                for (region, name) in index.chunks {
                    let data = self.page(dir, &name, "xrchunk", 1 << 20)?;
                    map.stream([region], &mut BTreeMap::from([(region, data)]))?;
                }
            }
            "xrsim" => {
                let (program, archive) =
                    Archive::open(&bytes, |name| self.page(dir, name, "xrspec", 32 << 20))?;
                for (tick, name) in archive.ticks {
                    let data = self.page(dir, &name, "xrstate", 128 << 20)?;
                    let state = xrack_game::vfx::Snapshot::decode(&program, &data)?;
                    if tick != state.tick {
                        return Err("Stale simulation frame".into());
                    }
                }
            }
            "xrsprite" => {
                let (project, image) = super::art::Project::open_document(&path)?;
                project.build()?;
                for f in project.material_files()? {
                    self.resolve(&dir.join(f.file_name().ok_or("Missing material name")?))?;
                }
                self.resolve(
                    dir.join(image.file_name().ok_or("Missing sprite source")?)
                        .as_path(),
                )?;
            }
            "xrvfx" => {
                let (graph, _) = EffectGraph::link(&bytes, |module| {
                    let key = dir.join(module);
                    let path = self.resolve(&key)?;
                    let data = read(&path, 32 << 20)?;
                    self.pin(key, data.clone())?;
                    Ok(data)
                })?;
                for output in graph.emitters.iter().flat_map(|l| &l.outputs) {
                    match output {
                        Output::Sprite {
                            sheet: Some(sheet), ..
                        } => {
                            let actual = self.resolve(&dir.join(&sheet.image))?;
                            let image = xrack_assets::decode_png(&read(&actual, 80 << 20)?)?;
                            sheet.check_size(image.size)?;
                        }
                        Output::Mesh { asset } => {
                            let actual = self.resolve(&dir.join(asset))?;
                            let directory = path.parent().ok_or("Missing graph directory")?;
                            let file =
                                xrack_scene_import::load_project_mesh(&actual, directory, &|_| {})?;
                            for item in file.inputs {
                                self.resolve(
                                    item.strip_prefix(self.root)
                                        .map_err(|_| "Mesh input outside project")?,
                                )?;
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => return Err("Unsupported workshop entry".into()),
        }
        self.pin(entry.to_path_buf(), bytes)
    }
    fn pin(&mut self, path: PathBuf, bytes: Vec<u8>) -> Result<()> {
        let path = PathBuf::from(
            path.to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "/"),
        );
        if self.frozen.get(&path).is_some_and(|old| old != &bytes) {
            return Err("Asset changed during import".into());
        }
        self.frozen.insert(path, bytes);
        Ok(())
    }
}
