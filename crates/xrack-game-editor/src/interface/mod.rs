//! A project-provided XRack HUD lives in the same prepared scene as the
//! player's viewport. The project carries source and data, never a host binary.
mod surface;
use crate::{invalid, play::GameProfile};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Read},
    path::{Component, Path, PathBuf},
    sync::Arc,
};
pub use surface::{GameSurface, Hud, HudAction, HudFrame};
use xrack_game::{campaign::GameSettings, scenes::SceneCatalog};
use xrack_interpreter::Program;

pub const SETTINGS: &str = "play.json";

#[derive(Default, Clone)]
pub struct ProjectInterface {
    files: BTreeMap<String, Arc<[u8]>>,
    #[cfg(feature = "desktop")]
    stamps: BTreeMap<String, (u64, Option<std::time::SystemTime>)>,
    settings: Option<Arc<GameSettings>>,
    program: Option<Program>,
    timeline: Option<Arc<xrack_game::view::ui_timeline::UiTimeline>>,
}

fn collect_ui(root: &Path, dir: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    if dir
        .strip_prefix(root)
        .map_err(io::Error::other)?
        .components()
        .count()
        > 24
    {
        return Err(invalid("Too many nested UI directories"));
    }
    if !dir.symlink_metadata()?.is_dir() {
        return Err(invalid("Expected a project UI directory"));
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let kind = entry.file_type()?;
        if kind.is_dir() {
            collect_ui(root, &path, files)?;
        } else if kind.is_file() {
            if files.len() >= 4096 {
                return Err(invalid("Too many project UI files"));
            }
            files.push(path);
        } else {
            return Err(invalid("UI sources must be regular project files"));
        }
    }
    Ok(())
}

fn read(file: &Path, limit: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    if !file.symlink_metadata()?.is_file() {
        return Err(invalid("Expected a regular interface file"));
    }
    fs::File::open(file)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(io::Error::other(format!(
            "Oversize interface input {}",
            file.display()
        )));
    }
    Ok(bytes)
}
fn portable(root: &Path, file: &Path) -> io::Result<String> {
    let path = file.strip_prefix(root).map_err(io::Error::other)?;
    let mut parts = Vec::new();
    for part in path.components() {
        let Component::Normal(word) = part else {
            return Err(invalid("Invalid interface path"));
        };
        let name = word
            .to_str()
            .ok_or_else(|| invalid("Expected UTF-8 file name"))?;
        if name.contains([':', '\\']) {
            return Err(invalid("Nonportable interface file name"));
        }
        parts.push(name);
    }
    Ok(parts.join("/"))
}

impl ProjectInterface {
    #[cfg(feature = "desktop")]
    fn stamp(file: &Path) -> io::Result<(u64, Option<std::time::SystemTime>)> {
        let m = file.symlink_metadata()?;
        if !m.is_file() {
            return Err(invalid("Expected a regular project file"));
        }
        Ok((m.len(), m.modified().ok()))
    }
    #[cfg(feature = "desktop")]
    pub(crate) fn changed(&self, root: &Path) -> io::Result<bool> {
        if self.files.is_empty() {
            return root.join(SETTINGS).try_exists();
        }
        if let Some(hud) = self.settings.as_ref().and_then(|s| s.hud.as_ref())
            && root
                .join(hud)
                .with_extension("timeline.json")
                .try_exists()?
                != self.timeline.is_some()
        {
            return Ok(true);
        }
        for (name, bytes) in &self.files {
            let file = root.join(name);
            let Ok(stamp) = Self::stamp(&file) else {
                return Ok(true);
            };
            if stamp.0 != bytes.len() as u64
                || name != SETTINGS && self.stamps.get(name) != Some(&stamp)
            {
                return Ok(true);
            }
            // Source edits can keep both length and modification time
            // unchanged on coarse file systems or a checkout.
            if (stamp.1.is_none()
                || name.ends_with(".xr")
                || name.ends_with(".ftl")
                || name.ends_with(".toml")
                || name.ends_with(".timeline.json")
                || name == SETTINGS)
                && read(&file, bytes.len())?.as_slice() != bytes.as_ref()
            {
                return Ok(true);
            }
        }
        Ok(false)
    }
    pub fn settings(&self) -> Option<&Arc<GameSettings>> {
        self.settings.as_ref()
    }
    pub fn has_hud(&self) -> bool {
        self.program.is_some()
    }
    pub fn documents(&self) -> impl Iterator<Item = (&str, &[u8])> {
        self.files.iter().map(|(k, v)| (k.as_str(), v.as_ref()))
    }
    pub fn export(&self, folder: &Path) -> io::Result<()> {
        use std::io::Write;
        for (key, bytes) in self.documents() {
            let path = folder.join(key);
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir)?;
            }
            fs::File::create_new(path)?.write_all(bytes)?;
        }
        Ok(())
    }
    pub fn load(root: &Path, catalog: &SceneCatalog, profile: &GameProfile) -> io::Result<Self> {
        let root = root.canonicalize()?;
        let config = root.join(SETTINGS);
        if let Err(e) = config.symlink_metadata() {
            if e.kind() == io::ErrorKind::NotFound {
                return Ok(Self::default());
            }
            return Err(e);
        }
        let bytes = read(&config, GameSettings::MAX_BYTES)?;
        Self::prepare(root, catalog, profile, bytes)
    }
    // Prepare both the UI and the project file set before a settings
    // transaction publishes play.json. The file may not exist yet.
    pub(crate) fn prepare(
        root: PathBuf,
        catalog: &SceneCatalog,
        profile: &GameProfile,
        bytes: Vec<u8>,
    ) -> io::Result<Self> {
        let settings = Arc::new(GameSettings::decode(&bytes, catalog)?);
        for player in &settings.players {
            for name in &player.carry {
                if !profile.can_carry(name) {
                    return Err(io::Error::other(format!(
                        "Component {name} has no registered cross-scene policy"
                    )));
                }
            }
        }
        let mut files: BTreeMap<_, Arc<[u8]>> =
            BTreeMap::from([(SETTINGS.to_string(), bytes.into())]);
        let mut timeline = None;
        let program = if let Some(key) = &settings.hud {
            let path = Path::new(key);
            if !key.starts_with("ui/")
                || !key.ends_with(".xr")
                || !path.components().all(|p| matches!(p, Component::Normal(_)))
                || key.contains([':', '\\'])
            {
                return Err(invalid("Use an XRack HUD path under ui/"));
            }
            let mut allowed = Vec::new();
            collect_ui(&root, &root.join("ui"), &mut allowed)?;
            let entry = root.join(path);
            if !allowed.contains(&entry) {
                return Err(invalid("Missing project HUD"));
            }
            let filename = entry
                .to_str()
                .ok_or_else(|| invalid("Expected UTF-8 HUD path"))?;
            let text = String::from_utf8(read(&entry, 1 << 20)?).map_err(io::Error::other)?;
            let sources = allowed
                .iter()
                .filter(|p| p.extension().is_some_and(|x| x == "xr"))
                .cloned()
                .collect::<Vec<_>>();
            // Only the files in the project UI package are available for
            // compilation. Imports, translations and images relocate together.
            let animation = entry.with_extension("timeline.json");
            let mut seen = BTreeSet::new();
            let mut budget: usize = 64 << 20;
            for file in &allowed {
                let name = portable(&root, file)?;
                if !seen.insert(name.to_lowercase()) {
                    return Err(invalid("Conflicting project UI paths"));
                }
                let limit = match file.extension().and_then(|s| s.to_str()) {
                    Some("xr" | "toml" | "ftl") => 1 << 20,
                    Some("json") if file == &animation => 1 << 20,
                    Some(
                        "png" | "webp" | "jpg" | "jpeg" | "svg" | "ttf" | "otf" | "woff" | "woff2",
                    ) => 16 << 20,
                    _ => continue,
                };
                let bytes = read(file, limit.min(budget))?;
                budget -= bytes.len();
                if file == &animation {
                    let tracks: xrack_game::view::ui_timeline::UiTimeline =
                        serde_json::from_slice(&bytes)?;
                    if tracks.inputs().any(|s| surface::field(s).is_some()) {
                        return Err(invalid("HUD animation cannot override a game-owned field"));
                    }
                    timeline = Some(Arc::new(tracks));
                }
                files.insert(name, bytes.into());
            }
            let assets = files
                .keys()
                .filter(|p| p.starts_with("ui/"))
                .map(|p| root.join(p))
                .collect::<Vec<_>>();
            let document = xrack_compiler::parse_document(&text, filename, Some(&sources))
                .map_err(io::Error::other)?;
            if !document.components.iter().any(|c| {
                c.name == "GameHud" && c.exported && c.base != "Object" && c.base != "Window"
            }) {
                return Err(invalid(
                    "The project HUD must export an embeddable GameHud component",
                ));
            }
            let (module, translations) =
                xrack_compiler::prepare_runtime_module(&document, filename, Some(&assets))
                    .map_err(io::Error::other)?;
            let (program, _) = Program::from_module_with_declared_resources(
                &module,
                &entry,
                translations,
                Some(&assets),
            )
            .map_err(io::Error::other)?;
            let hud = program.create("GameHud").map_err(io::Error::other)?;
            surface::validate(&hud)?;
            if let Some(tracks) = &timeline {
                tracks.validate_for(&hud)?;
            }
            Some(program)
        } else {
            None
        };
        Ok(Self {
            #[cfg(feature = "desktop")]
            stamps: files
                .keys()
                .filter(|key| key.as_str() != SETTINGS)
                .map(|key| Ok((key.clone(), Self::stamp(&root.join(key))?)))
                .collect::<io::Result<_>>()?,
            files,
            settings: Some(settings),
            timeline,
            program,
        })
    }
}
