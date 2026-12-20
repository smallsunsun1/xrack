//! Data-only game manifests shared by embedded and isolated players.
//! Only the application chooses the executable, never a project file.
use crate::ipc::{self as wire, invalid};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use xrack_game::map::MapFile;
use xrack_game::map::WorldMap;

const FILE: &str = "game.json";
const MAX_MANIFEST: usize = 16384;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    game: String,
    entry: String,
    levels: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    requires: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    scene_schema: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    workspace: Option<u32>,
}

fn read_file(path: &Path, max: usize) -> io::Result<Vec<u8>> {
    if !fs::symlink_metadata(path)?.is_file() {
        return Err(invalid("Expected a regular project file"));
    }
    let mut bytes = Vec::new();
    File::open(path)?
        .take(max as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > max {
        return Err(invalid("Project file is too large"));
    }
    Ok(bytes)
}
fn valid_id(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}
impl Manifest {
    fn validate(&self) -> io::Result<()> {
        if self.version != 1 {
            return Err(invalid("Unsupported game manifest version"));
        }
        if !valid_id(&self.game) {
            return Err(invalid("Invalid game ID"));
        }
        let mut ids = BTreeSet::new();
        for name in &self.levels {
            if !valid_id(name) || !ids.insert(name.to_ascii_lowercase()) {
                return Err(invalid("Invalid or duplicate level ID"));
            }
        }
        if !(1..=64).contains(&ids.len()) || !self.levels.contains(&self.entry) {
            return Err(invalid("Invalid entry or level count in game.json"));
        }
        Ok(())
    }
    fn read(root: &Path) -> io::Result<Self> {
        let data = read_file(&root.join(FILE), MAX_MANIFEST)?;
        let manifest: Self = serde_json::from_slice(&data)?;
        manifest.validate()?;
        Ok(manifest)
    }
    fn level(&self, root: &Path, requested: Option<&str>) -> io::Result<(String, PathBuf)> {
        let id = requested.unwrap_or(&self.entry);
        if !self.levels.iter().any(|name| name == id) {
            return Err(invalid("Unknown project level"));
        }
        let path = root.join(format!("{id}.tmj"));
        if !path.symlink_metadata()?.is_file() {
            return Err(invalid("Expected a regular level file"));
        }
        Ok((id.to_owned(), path))
    }
    fn write(&self, root: &Path) -> io::Result<()> {
        self.validate()?;
        let bytes = serde_json::to_vec_pretty(self)?;
        if bytes.len() > MAX_MANIFEST {
            return Err(invalid("Game manifest is too large"));
        }
        let mut file = File::create_new(root.join(FILE))?;
        file.write_all(&bytes)?;
        file.sync_all()
    }
}

pub struct GameProject {
    pub game: &'static str,
    pub validate: fn(&WorldMap) -> io::Result<()>,
}

impl GameProject {
    /// Publish a new project only after all maps and the manifest validate.
    pub fn create(&self, root: &Path, levels: &[(&str, WorldMap)]) -> io::Result<()> {
        self.create_inner(root, levels, None)
    }
    /// The level files own gameplay data. The shared workspace only exposes
    /// the public projection and the sources required by all levels.
    pub fn create_linked(
        &self,
        root: &Path,
        levels: &[(&str, WorldMap)],
        private: &[&str],
    ) -> io::Result<()> {
        self.create_inner(root, levels, Some(private))
    }
    fn create_inner(
        &self,
        root: &Path,
        levels: &[(&str, WorldMap)],
        private: Option<&[&str]>,
    ) -> io::Result<()> {
        if root.try_exists()? || !(1..=64).contains(&levels.len()) {
            return Err(invalid("Choose a new project folder and 1 to 64 levels"));
        }
        let parent = root
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let staging = tempfile::tempdir_in(parent)?;
        let manifest = Manifest {
            requires: vec![],
            scene_schema: None,
            workspace: private.map(|_| 1),
            version: 1,
            game: self.game.into(),
            entry: levels[0].0.into(),
            levels: levels.iter().map(|(id, _)| id.to_string()).collect(),
        };
        manifest.write(staging.path())?;
        for (id, map) in levels {
            (self.validate)(map)?;
            MapFile::new(staging.path().join(format!("{id}.tmj"))).save(map)?;
        }
        if let Some(names) = private {
            let dir = staging.path().join("Studio");
            fs::create_dir(&dir)?;
            let dir = dir.canonicalize()?;
            let projection = crate::ipc::author::checkout(&levels[0].1, names)?;
            fs::write(dir.join("scene.xrscene"), projection.to_scene()?)?;
            fs::write(
                dir.join("scenes.json"),
                xrack_game::scenes::SceneCatalog::default().encode()?,
            )?;
            fs::write(
                dir.join("assets.json"),
                xrack_assets::AssetDatabase::default().manifest()?,
            )?;
            for (_, map) in levels {
                for (name, source) in crate::logic::files::groups(map)? {
                    crate::logic::source::Projection::parse(&source)?;
                    let file = crate::logic::files::path(&dir, &name, true)?;
                    if file.try_exists()? {
                        if crate::logic::files::read(&file)? != source {
                            return Err(invalid("Shared script differs between levels"));
                        }
                    } else {
                        File::create_new(file)?.write_all(source.as_bytes())?;
                    }
                }
            }
        }
        fs::rename(staging.path(), root)
    }

    pub fn level(&self, root: &Path, requested: Option<&str>) -> io::Result<PathBuf> {
        let root = root.canonicalize()?;
        let manifest = Manifest::read(&root)?;
        if manifest.game != self.game
            || !manifest.requires.is_empty()
            || manifest.scene_schema.is_some_and(|v| v != 1)
            || manifest.workspace.is_some_and(|v| v != 1)
        {
            return Err(invalid("Unexpected game, manifest version or extension"));
        }
        let (_, path) = manifest.level(&root, requested)?;
        MapFile::new(&path).load(self.validate)?;
        Ok(path)
    }
}

#[derive(Clone)]
pub struct ProjectDocument {
    pub workspace: Option<PathBuf>,
    pub path: PathBuf,
    pub game: String,
    pub level: String,
    pub schema: u32,
    pub requires: Vec<String>,
    pub bytes: Vec<u8>,
}
impl ProjectDocument {
    pub fn levels(root: &Path) -> io::Result<Vec<String>> {
        Ok(Manifest::read(&root.canonicalize()?)?.levels)
    }

    /// Select a trusted host's level and load its current authoring assets.
    pub fn game_level(root: &Path, requested: Option<&str>, game: &str) -> io::Result<Self> {
        let doc = Self::load(root, requested)?;
        if doc.game != game || doc.schema != 1 || !doc.requires.is_empty() {
            return Err(invalid("Game or scene schema mismatch"));
        }
        Ok(doc)
    }
    pub fn assets(&self) -> io::Result<std::rc::Rc<crate::assets::Assets>> {
        self.workspace
            .as_deref()
            .map(crate::assets::Assets::load)
            .transpose()
            .map(|v| std::rc::Rc::new(v.unwrap_or_default()))
    }

    pub fn load(root: &Path, requested: Option<&str>) -> io::Result<Self> {
        let dir = root.canonicalize()?;
        let m = Manifest::read(&dir)?;
        let (level, path) = m.level(&dir, requested)?;
        let bytes = read_file(&path, wire::MAX_SCENE)?;
        let workspace = match m.workspace {
            Some(1) => {
                let path = dir.join("Studio");
                if !fs::symlink_metadata(&path)?.is_dir() {
                    return Err(invalid("Missing local Studio project"));
                }
                Some(path)
            }
            Some(_) => return Err(invalid("Incompatible Studio workspace version")),
            None => None,
        };
        let bytes = match workspace.as_deref() {
            Some(root) if m.scene_schema.unwrap_or(1) == 1 => {
                let resolved = crate::logic::files::materialize(root, bytes)?;
                if resolved.len() > wire::MAX_SCENE {
                    return Err(invalid("Expanded scene exceeds the transfer limit"));
                }
                resolved
            }
            _ => bytes,
        };
        Ok(Self {
            workspace,
            game: m.game,
            level,
            path,
            schema: m.scene_schema.unwrap_or(1),
            requires: m.requires,
            bytes,
        })
    }
    /// Never overwrite a changed source or a previous export. Only the
    /// matching player serializes scene data, never an older editor parser.
    #[cfg(feature = "desktop")]
    pub fn save_copy(
        &self,
        bytes: &[u8],
        workspace: Option<(&Path, &[u8])>,
    ) -> io::Result<PathBuf> {
        if bytes.is_empty() || bytes.len() > wire::MAX_SCENE {
            return Err(invalid("Invalid export or read-only project"));
        }
        let dir = self
            .path
            .parent()
            .ok_or_else(|| invalid("No project directory"))?;
        let draft = tempfile::Builder::new()
            .prefix(&format!("{}-draft-", self.level))
            .tempdir_in(dir)?;
        let manifest = Manifest {
            version: 1,
            game: self.game.clone(),
            entry: self.level.clone(),
            levels: vec![self.level.clone()],
            requires: self.requires.clone(),
            scene_schema: (self.schema != 1).then_some(self.schema),
            workspace: workspace.is_some().then_some(1),
        };
        manifest.write(draft.path())?;
        let name = format!("{}.tmj", self.level);
        let mut scene = File::create_new(draft.path().join(&name))?;
        scene.write_all(bytes)?;
        scene.sync_all()?;
        if let Some((source, projection)) = workspace {
            crate::desktop::LinkedStudio::copy_project(
                source,
                &draft.path().join("Studio"),
                projection,
            )?;
        }
        Ok(draft.keep().join(name))
    }
}

/// Freeze the complete game, including host-owned components. The Studio
/// projection is an editable companion. Only manifest inputs are packaged.
pub fn cook_game(
    root: &Path,
    profile: &str,
    previous: Option<&Path>,
    out: &Path,
    mut validate: impl FnMut(&ProjectDocument) -> io::Result<()>,
) -> io::Result<usize> {
    use std::collections::BTreeMap;
    use xrack_assets::{AssetDatabase, cook::CookIndex};
    let root = root.canonicalize()?;
    let raw = read_file(&root.join(FILE), MAX_MANIFEST)?;
    let manifest: Manifest = serde_json::from_slice(&raw)?;
    manifest.validate()?;
    let mut frozen = BTreeMap::<PathBuf, Vec<u8>>::from([(FILE.into(), raw.clone())]);
    let mut db = AssetDatabase::default();
    let mut workspace = None;
    for level in &manifest.levels {
        let scene_error =
            |error: io::Error| io::Error::new(error.kind(), format!("{level}.tmj: {error}"));
        let doc = ProjectDocument::load(&root, Some(level)).map_err(scene_error)?;
        validate(&doc).map_err(scene_error)?;
        if doc.schema != 1 {
            return Err(invalid("Only WorldMap scenes can be cooked"));
        }
        let map = WorldMap::from_tiled(&doc.bytes).map_err(scene_error)?;
        if doc.workspace.is_some() {
            for (name, code) in crate::logic::files::groups(&map)? {
                let path = Path::new("Studio").join(name);
                if let Some(old) = frozen.insert(path, code.clone().into_bytes())
                    && old != code.as_bytes()
                {
                    return Err(invalid("Linked source changed during Cook"));
                }
            }
        }
        workspace = doc.workspace;
        frozen.insert(format!("{level}.tmj").into(), doc.bytes);
    }
    if raw != read_file(&root.join(FILE), MAX_MANIFEST)? {
        return Err(invalid("Manifest changed during Cook"));
    }
    if let Some(dir) = workspace {
        let assets = read_file(&dir.join("assets.json"), 16 * 1024 * 1024)?;
        let library = AssetDatabase::from_manifest(&assets)?;
        library.resolve(&dir)?;
        let prefix = Path::new("Studio");
        for (key, asset) in library.iter() {
            if !asset.inputs.iter().all(|p| p.starts_with("assets")) {
                return Err(invalid("All game asset inputs must be in Studio/assets"));
            }
            db.register(
                &format!("asset/{key}"),
                prefix.join(&asset.file),
                asset.inputs.iter().map(|p| prefix.join(p)).collect(),
            )?;
        }
        frozen.insert(prefix.join("assets.json"), assets);
        for name in [
            "debug.json",
            "blueprints.json",
            "materials.json",
            "scenes.json",
            "scene.xrscene",
        ] {
            let path = dir.join(name);
            if !path.try_exists()? {
                continue;
            }
            let mut bytes = read_file(
                &path,
                if name == "scene.xrscene" {
                    wire::MAX_SCENE
                } else {
                    8 * 1024 * 1024
                },
            )?;
            if name == "scene.xrscene" {
                bytes = crate::logic::files::materialize_scene(&dir, bytes)?;
                for (name, text) in crate::logic::files::groups(&WorldMap::from_scene(&bytes)?)? {
                    if let Some(old) = frozen.insert(prefix.join(name), text.clone().into_bytes())
                        && old != text.as_bytes()
                    {
                        return Err(invalid("Divergent shared source in workspace"));
                    }
                }
            }
            frozen.insert(prefix.join(name), bytes);
        }
    }
    for path in frozen.keys() {
        db.register(
            &format!("document/{}", path.display()),
            path.clone(),
            Default::default(),
        )?;
    }
    let base = previous.map(CookIndex::read).transpose()?;
    CookIndex::publish_snapshot(&db, &root, profile, &frozen, base.as_ref(), out)
}

/// Assemble and validate every level before publishing a new install.
pub fn install_game(
    bundle: &Path,
    base: Option<&Path>,
    out: &Path,
    player: Option<&Path>,
    mut validate: impl FnMut(&ProjectDocument) -> io::Result<()>,
) -> io::Result<usize> {
    if out.try_exists()? {
        return Err(invalid("Choose a new output directory"));
    }
    let parent = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let stage = tempfile::tempdir_in(parent)?;
    let payload = stage.path().join("build");
    let root = if let Some(exe) = player {
        fs::create_dir(&payload)?;
        fs::copy(
            exe,
            payload.join(format!("xrack-player{}", std::env::consts::EXE_SUFFIX)),
        )?;
        payload.join("content.xrgame")
    } else {
        payload.clone()
    };
    let count = xrack_assets::cook::CookIndex::install(bundle, base, &root)?;
    for level in ProjectDocument::levels(&root)? {
        ProjectDocument::load(&root, Some(&level))
            .and_then(|doc| validate(&doc))
            .map_err(|error| io::Error::new(error.kind(), format!("{level}.tmj: {error}")))?;
    }
    fs::rename(payload, out)?;
    Ok(count)
}
