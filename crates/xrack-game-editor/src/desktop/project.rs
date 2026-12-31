use super::{Editor, invalid};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};
use xrack_assets::AssetDatabase;
use xrack_runtime::MeshAsset3D;

pub(super) use crate::assets::{
    Images, Sounds, image, image_key, images, model_key, models, sound, sound_key, sounds,
};
/// Images and sounds use the same single-file transaction and logical keys.
pub(super) fn import_single<T>(
    files: &[PathBuf],
    existing: &AssetDatabase,
    mut progress: impl FnMut(usize) -> io::Result<()>,
    suffix: &str,
    mut load: impl FnMut(&Path) -> io::Result<T>,
) -> io::Result<(AssetDatabase, BTreeMap<String, T>)> {
    let mut db = AssetDatabase::default();
    let mut decoded = BTreeMap::new();
    let mut seen: std::collections::BTreeSet<_> = existing
        .iter()
        .filter(|(key, _)| key.ends_with(suffix))
        .map(|(_, s)| s.file.clone())
        .collect();
    for (i, file) in files.iter().enumerate() {
        progress(i)?;
        let path = file.canonicalize()?;
        if !seen.insert(path.clone()) {
            return Err(invalid("Asset already imported"));
        }
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| invalid("Invalid asset name"))?;
        let key = (1..=65536)
            .map(|n| {
                if n == 1 {
                    format!("{name}{suffix}")
                } else {
                    format!("{n}-{name}{suffix}")
                }
            })
            .find(|key| existing.source(key).is_none() && !decoded.contains_key(key))
            .ok_or_else(|| invalid("Asset name conflict"))?;
        if key.len() > 96 || xrack_ecs::AssetRef::new(&key).is_err() {
            return Err(invalid("Asset name too long or invalid"));
        }
        let data = load(&path)?;
        db.register(&key, path.clone(), [path].into_iter().collect())?;
        decoded.insert(key, data);
    }
    Ok((db, decoded))
}

pub fn import(files: &[PathBuf]) -> io::Result<(AssetDatabase, BTreeMap<String, MeshAsset3D>)> {
    decode(files, &AssetDatabase::default(), |_| Ok(()))
}
pub(super) fn decode(
    files: &[PathBuf],
    existing: &AssetDatabase,
    mut progress: impl FnMut(usize) -> io::Result<()>,
) -> io::Result<(AssetDatabase, BTreeMap<String, MeshAsset3D>)> {
    let mut db = AssetDatabase::default();
    let mut models = BTreeMap::new();
    let mut seen: std::collections::BTreeSet<_> =
        existing.iter().map(|(_, s)| s.file.clone()).collect();
    for (done, path) in files.iter().enumerate() {
        progress(done)?;
        let canonical = path.canonicalize()?;
        if !seen.insert(canonical.clone()) {
            return Err(invalid("Model already imported"));
        }
        let key = path
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| invalid("Invalid asset name"))?;
        // A persisted manifest key survives moves, reimports and packaging.
        let key = (1..=65536)
            .map(|i| {
                if i == 1 {
                    key.to_owned()
                } else {
                    format!("{i}-{key}")
                }
            })
            .find(|k| !models.contains_key(k) && existing.source(k).is_none())
            .ok_or_else(|| invalid("No available asset key"))?;
        if key.len() > 96 {
            return Err(invalid("Model filename too long"));
        }
        let loaded = xrack_scene_import::load_mesh_file(path, Default::default())
            .map_err(|e| io::Error::other(format!("{} · {e}", path.display())))?;
        db.register(&key, canonical, loaded.inputs)?;
        models.insert(key, loaded.asset);
    }
    Ok((db, models))
}

pub(super) fn read_manifest(dir: &Path) -> io::Result<AssetDatabase> {
    use std::io::Read;
    let dir = dir.canonicalize()?;
    let manifest = dir.join("assets.json").canonicalize()?;
    if !manifest.starts_with(&dir) || !manifest.is_file() {
        return Err(invalid("Invalid asset manifest"));
    }
    let mut data = Vec::new();
    fs::File::open(manifest)?
        .take(16 * 1024 * 1024 + 1)
        .read_to_end(&mut data)?;
    if data.len() > 16 * 1024 * 1024 {
        return Err(invalid("Invalid asset manifest"));
    }
    AssetDatabase::from_manifest(&data)
}
pub(super) fn read_assets(
    dir: &Path,
) -> io::Result<(AssetDatabase, BTreeMap<String, MeshAsset3D>)> {
    let db = read_manifest(dir)?.resolve(dir)?;
    let assets = models(&db)?;
    Ok((db, assets))
}
impl Editor {
    /// Only create new destinations. Publish the manifest last, after a
    /// restricted re-import so an incomplete package cannot be opened.
    pub(super) fn export(&self, output: &Path) -> io::Result<()> {
        self.write_project(output, false)
    }
    pub(super) fn write_project(&self, output: &Path, stream: bool) -> io::Result<()> {
        let mut db = AssetDatabase::default();
        let copies = plan(
            &self.sources,
            &mut db,
            Path::new("assets"),
            &Default::default(),
        )?;
        let manifest = db.manifest()?;
        fs::create_dir(output)?;
        let result = (|| {
            copy_assets(output, copies)?;
            let resolved = db.resolve(output)?;
            let exported = models(&resolved)?;
            let textures = images(&resolved)?;
            let audio = sounds(&resolved)?;
            for (index, (_, map)) in self.documents().enumerate() {
                let registry = self.inspector.registry();
                self.validate_plugins(map)?;
                for plugin in &self.plugins {
                    plugin
                        .check_export(map)
                        .map_err(|e| io::Error::other(format!("{} · {e}", plugin.title())))?;
                }
                self.inspector.validate(map)?;
                crate::board::validate(map, &textures)?;
                crate::play::validate_audio(map, &audio)?;
                super::workbench::motion::validate(map, &exported)?;
                let file = self.levels.catalog.file(index)?;
                self.inspector
                    .profile()
                    .start_level(&self.levels.catalog.names()[index], map, Default::default())
                    .map_err(|e| io::Error::new(e.kind(), format!("{file}: {e}")))?;
                let target = output.join(file);
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent)?;
                }
                let bytes = if stream {
                    let packed = stream_map(map, registry, &target)?;
                    packed.to_scene()?
                } else {
                    map.to_scene()?
                };
                fs::write(target, bytes)?;
                crate::desktop::logic::files::export(output, map)?;
            }
            if !stream {
                if let Some(root) = &self.levels.directory {
                    super::kits::copy_lock(root, output)?;
                }
                self.index_sources(output)?;
            }
            self.levels.blueprints.export(output)?;
            self.levels.materials.export(output)?;
            self.levels.interface.export(output)?;
            let mut catalog = self.levels.catalog.clone();
            catalog.set_modules(self.inspector.profile().modules())?;
            fs::write(output.join("scenes.json"), catalog.encode()?)?;
            fs::write(output.join("assets.json"), manifest)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_dir_all(output);
        }
        result
    }
}

pub(super) fn stream_map(
    map: &xrack_game::map::WorldMap,
    registry: &xrack_ecs::Registry,
    target: &Path,
) -> io::Result<xrack_game::map::WorldMap> {
    use xrack_game::partition::scenery::{Index, cache_for};
    let mut packed = Index::bake(
        map,
        registry,
        &cache_for(target),
        |p| {
            super::world::eligible(map, p).then(|| {
                let kind = match p.kind.as_str() {
                    "oak" | "wood" => 1,
                    "camp" => 2,
                    _ => 0,
                };
                (
                    kind,
                    super::play::appearance(map, p.id).scale.clamp(25, 300) as u16,
                )
            })
        },
        super::texture_patch,
    )?;
    if let Some(directory) = &mut packed.scene.scenery {
        let names = map
            .objects
            .iter()
            .map(|p| (p.id, p.kind.as_str()))
            .collect::<std::collections::BTreeMap<_, _>>();
        directory.bake_models(|id| {
            let kind = *names.get(&id)?;
            let visual = super::play::visual(map, id);
            let key = visual
                .as_ref()
                .and_then(|v| v.model.key())
                .or_else(|| kind.contains('.').then_some(kind))?;
            let look = super::play::appearance(map, id);
            Some(xrack_game::partition::scenery::FarModel {
                key: key.into(),
                euler: [look.pitch as i16, look.yaw as i16, look.roll as i16],
                tint: visual.map_or([255; 3], |v| v.tint),
            })
        });
        packed.validate()?;
    }
    if !map.scene.foliage.is_empty() {
        let (directory, data) = map.scene.foliage.pack(
            map.extent()
                .ok_or_else(|| invalid("Invalid map dimensions"))?,
        )?;
        packed.scene.foliage = directory;
        fs::write(target.with_extension("xrf"), data)?;
    }
    Ok(packed)
}
pub(super) fn bundle(editor: &Editor, dir: &Path) -> io::Result<()> {
    let executable = std::env::current_exe()?;
    if dir.try_exists()? {
        return Err(invalid("Choose a new output directory"));
    }
    let parent = dir
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let staging = tempfile::tempdir_in(parent)?;
    let payload = staging.path().join("build");
    fs::create_dir(&payload)?;
    let target = payload.join(format!("xrack-player{}", std::env::consts::EXE_SUFFIX));
    editor.write_project(&payload.join("content.xrgame"), true)?;
    crate::player_runtime::stage_player(&executable, &target)?;
    fs::rename(payload, dir)
}
pub(super) fn destination(path: &Path, extension: &str) -> io::Result<PathBuf> {
    let stem = path
        .file_stem()
        .ok_or_else(|| invalid("Invalid project path"))?
        .to_string_lossy();
    for i in 0..1000 {
        let suffix = if i == 0 {
            String::new()
        } else {
            format!("-{i}")
        };
        let output = path.with_file_name(format!("{stem}{suffix}.{extension}"));
        if !output.try_exists()? {
            return Ok(output);
        }
    }
    Err(invalid("Select a new output folder"))
}

/// A trusted host supplies sample data. An opened project cannot register
/// executable callbacks or choose files from another project.
pub struct ProjectTemplate {
    pub id: &'static str,
    pub populate:
        fn(&Path, &mut xrack_game::scenes::SceneCatalog, &mut AssetDatabase) -> io::Result<()>,
}

/// A compiled-in directory recipe. Scene projects are validated and can
/// replace a Studio session. Source projects only write a new directory.
#[derive(Clone, Copy)]
pub struct ProjectStarter {
    pub id: &'static str,
    pub entry: &'static str,
    pub scene: bool,
    pub populate: fn(&Path, &str) -> io::Result<()>,
}

impl crate::GameProfile {
    pub fn with_project_starters(
        mut self,
        starters: impl IntoIterator<Item = ProjectStarter>,
    ) -> io::Result<Self> {
        for starter in starters {
            if starter.id.is_empty()
                || !starter
                    .id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                || self.starters.iter().any(|s| s.id == starter.id)
            {
                return Err(invalid("Invalid or duplicate project starter"));
            }
            self.starters.push(starter);
        }
        Ok(self)
    }
    pub(super) fn starter(&self, id: &str) -> Option<&ProjectStarter> {
        // Native hosts can supply their own implementation for a named scene.
        if self.templates.iter().any(|t| t.id == id) {
            return None;
        }
        self.starters.iter().find(|s| s.id == id)
    }
    pub(super) fn starter_ids(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.templates.iter().map(|t| t.id).chain(
            self.starters
                .iter()
                .filter(|s| s.id != "empty" && self.starter(s.id).is_some())
                .map(|s| s.id),
        )
    }
    pub fn with_project_templates(
        mut self,
        entries: &'static [ProjectTemplate],
    ) -> io::Result<Self> {
        let mut ids = std::collections::BTreeSet::new();
        for entry in entries {
            if entry.id.is_empty()
                || entry.id == "empty"
                || !entry
                    .id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                || !ids.insert(entry.id)
            {
                return Err(invalid("Invalid or duplicate project template"));
            }
        }
        self.templates = entries;
        Ok(self)
    }
    pub fn create_project(&self, output: &Path, template: &str) -> io::Result<()> {
        use xrack_game::{map::WorldMap, scenes::SceneCatalog};
        if output.symlink_metadata().is_ok() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "Choose a new project directory",
            ));
        }
        let parent = output
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        if template != "empty"
            && self.starter(template).is_none()
            && !self.templates.iter().any(|t| t.id == template)
        {
            return Err(invalid("Unknown project template"));
        }
        fs::create_dir_all(parent)?;
        let stage = tempfile::tempdir_in(parent)?;
        let dir = stage.path();
        if let Some(starter) = self.starter(template) {
            (starter.populate)(dir, starter.id)?;
            if starter.scene {
                super::fingerprints::index_asset_inputs(dir)?;
                super::check_project_with_profile(dir, 1, self.clone())?;
            }
            return fs::rename(dir, output);
        }
        let mut db = AssetDatabase::default();
        let mut catalog = SceneCatalog::default();
        if template == "empty" {
            let mut map = WorldMap::new_scene()?;
            map.place_3d("spawn", None, xrack_game::scene::SceneTransform::default())?;
            fs::write(dir.join("scene.xrscene"), map.to_scene()?)?;
        } else {
            let example = self
                .templates
                .iter()
                .find(|t| t.id == template)
                .ok_or_else(|| invalid("Unknown project template"))?;
            (example.populate)(dir, &mut catalog, &mut db)?;
        }
        fs::write(dir.join("scenes.json"), catalog.encode()?)?;
        fs::write(
            dir.join("assets.json"),
            super::fingerprints::manifest(dir, &db)?,
        )?;
        super::check_project_with_profile(dir, 1, self.clone())?;
        fs::rename(dir, output)
    }
}

pub fn create(output: &Path, template: &str) -> io::Result<()> {
    crate::GameProfile::new()?.create_project(output, template)
}

fn plan<'a>(
    sources: &'a AssetDatabase,
    db: &mut AssetDatabase,
    base_dir: &Path,
    remapped: &std::collections::BTreeSet<String>,
) -> io::Result<BTreeMap<PathBuf, &'a PathBuf>> {
    let mut copies = BTreeMap::new();
    for (i, (key, src)) in sources.iter().enumerate() {
        let base = src
            .file
            .parent()
            .ok_or_else(|| invalid("Invalid asset path"))?;
        if db.source(key).is_some() && !remapped.contains(key) {
            continue;
        }
        let prefix = base_dir.join(format!("{i:04}"));
        let mut inputs = std::collections::BTreeSet::new();
        for input in &src.inputs {
            let rel = input
                .strip_prefix(base)
                .map_err(|_| invalid("Model dependencies must stay inside the model directory"))?;
            let target = prefix.join(rel);
            inputs.insert(target.clone());
            copies.insert(target, input);
        }
        db.register(
            key,
            prefix.join(
                src.file
                    .file_name()
                    .ok_or_else(|| invalid("Invalid filename"))?,
            ),
            inputs,
        )?;
    }

    Ok(copies)
}
fn copy_assets(output: &Path, copies: BTreeMap<PathBuf, &PathBuf>) -> io::Result<()> {
    for (dest, src) in copies {
        let target = output.join(dest);
        if let Some(p) = target.parent() {
            fs::create_dir_all(p)?;
        }
        let mut dest = fs::File::create_new(target)?;
        io::copy(&mut fs::File::open(src)?, &mut dest)?;
    }

    Ok(())
}
// Atomic replacement can leave a handle pointing to an old file. Track
// both file identity and content revisions for edits to existing files.
#[derive(PartialEq)]
pub(super) struct FileStamp {
    bytes: u64,
    modified: std::time::SystemTime,
    #[cfg(unix)]
    identity: (u64, u64),
}
impl FileStamp {
    pub(super) fn read(path: &std::path::Path) -> io::Result<Self> {
        let meta = path.symlink_metadata()?;
        if !meta.is_file() {
            return Err(invalid("Expected a regular project file"));
        }
        Self::from_meta(&meta)
    }
    fn from_meta(meta: &fs::Metadata) -> io::Result<Self> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Ok(Self {
            bytes: meta.len(),
            modified: meta.modified()?,
            #[cfg(unix)]
            identity: (meta.dev(), meta.ino()),
        })
    }
}

pub(super) struct ManifestLock {
    file: fs::File,
    stamp: FileStamp,
}
impl ManifestLock {
    pub(super) fn acquire(path: &Path, expected: &[u8]) -> io::Result<Self> {
        let file = fs::File::open(path)?;
        file.try_lock()
            .map_err(|_| invalid("Another process is updating the project manifest"))?;
        let stamp = FileStamp::from_meta(&file.metadata()?)?;
        let mut guard = Self { file, stamp };
        guard.verify(path, expected)?;
        Ok(guard)
    }
    pub(super) fn verify(&mut self, path: &Path, expected: &[u8]) -> io::Result<()> {
        use std::io::{Read, Seek};
        let mut bytes = Vec::new();
        self.file.rewind()?;
        (&mut self.file)
            .take(expected.len() as u64 + 1)
            .read_to_end(&mut bytes)?;
        if bytes != expected || FileStamp::read(path)? != self.stamp {
            return Err(invalid("Another process changed the project manifest"));
        }
        Ok(())
    }
}

/// New imports live in a fresh directory until every referenced file can
/// be decoded. Never replace a project manifest changed by another editor.
pub(super) fn save_imports(
    root: &Path,
    sources: &AssetDatabase,
    original: &mut Vec<u8>,
    remapped: &std::collections::BTreeSet<String>,
) -> io::Result<AssetDatabase> {
    save_project_imports(root, sources, original, remapped, &Default::default())
}

pub(super) fn save_project_imports(
    root: &Path,
    sources: &AssetDatabase,
    original: &mut Vec<u8>,
    remapped: &std::collections::BTreeSet<String>,
    watched: &super::watch::WatchedInputs,
) -> io::Result<AssetDatabase> {
    use io::Write;
    let path = root.join("assets.json");
    let mut guard = ManifestLock::acquire(&path, original)?;
    let mut db = AssetDatabase::from_manifest(original)?;
    watched.update(root, &mut db, remapped)?;
    let folder = destination(&root.join("import"), "models")?;
    let rel = folder.strip_prefix(root).map_err(io::Error::other)?;
    let copies = plan(sources, &mut db, rel, remapped)?;
    let copy = !copies.is_empty();
    if copy {
        fs::create_dir(&folder)?;
    }
    let result = (|| {
        copy_assets(root, copies)?;
        let resolved = db.resolve(root)?;
        models(&resolved)?;
        images(&resolved)?;
        sounds(&resolved)?;
        let bytes = super::fingerprints::manifest(root, &db)?;
        let mut file = tempfile::NamedTempFile::new_in(root)?;
        file.write_all(&bytes)?;
        file.as_file().sync_all()?;
        watched.verify(remapped)?;
        guard.verify(&path, original)?;
        crate::game_content::replace_locked_manifest(file, &path)?;
        *original = bytes;
        Ok(resolved)
    })();
    if copy && result.is_err() {
        let _ = fs::remove_dir_all(folder);
    }
    result
}

/// Build a dependency-complete whole-project bundle, including every scene.
pub fn cook(root: &Path, profile: &str, previous: Option<&Path>, out: &Path) -> io::Result<usize> {
    cook_with_profile(root, profile, previous, out, crate::GameProfile::new()?)
}
pub fn cook_with_profile(
    root: &Path,
    profile: &str,
    previous: Option<&Path>,
    out: &Path,
    game: crate::GameProfile,
) -> io::Result<usize> {
    cook_content(root, profile, previous, out, game, false)
}
pub(super) fn cook_content(
    root: &Path,
    profile: &str,
    previous: Option<&Path>,
    out: &Path,
    game: crate::GameProfile,
    mobile: bool,
) -> io::Result<usize> {
    use xrack_assets::cook::CookIndex;
    let editor = Editor::project_levels(root, game, false)?;
    let mut db = AssetDatabase::from_manifest(&editor.levels.asset_manifest)?;
    let mut documents = BTreeMap::from([(
        PathBuf::from("assets.json"),
        editor.levels.asset_manifest.clone(),
    )]);
    let mut add = |file: &str| -> io::Result<()> {
        let key = format!("document/{file}");
        if db.source(&key).is_some() {
            return Err(invalid("Project and asset files share a name"));
        }
        db.register(&key, file.into(), Default::default())
    };
    add("assets.json")?;
    for (key, bytes) in editor.levels.interface.documents() {
        add(key)?;
        documents.insert(key.into(), bytes.to_vec());
    }
    if root
        .join(crate::desktop::materials::catalog::FILE)
        .try_exists()?
    {
        add(crate::desktop::materials::catalog::FILE)?;
    }
    if root
        .join(crate::desktop::logic::assets::FILE)
        .try_exists()?
    {
        add(crate::desktop::logic::assets::FILE)?;
    }
    if editor.levels.catalog.modules() != editor.inspector.profile().modules() {
        let mut catalog = editor.levels.catalog.clone();
        catalog.set_modules(editor.inspector.profile().modules())?;
        add("scenes.json")?;
        documents.insert("scenes.json".into(), catalog.encode()?);
    } else if let Some(raw) = &editor.levels.original {
        add("scenes.json")?;
        documents.insert("scenes.json".into(), raw.clone());
    }
    for (i, (file, map)) in editor.documents().enumerate() {
        for (name, source) in crate::desktop::logic::files::groups(map)? {
            let path = PathBuf::from(&name);
            if let Some(previous) = documents.get(&path) {
                if previous.as_slice() != source.as_bytes() {
                    return Err(invalid("Divergent linked sources"));
                }
            } else {
                add(&name)?;
                documents.insert(path, source.into_bytes());
            }
        }
        editor.inspector.validate(map)?;
        super::workbench::motion::validate(map, &editor.assets)?;
        let name = editor.levels.catalog.file(i)?;
        editor
            .inspector
            .profile()
            .start_level(&editor.levels.catalog.names()[i], map, Default::default())
            .map_err(|e| io::Error::new(e.kind(), format!("{name}: {e}")))?;
        add(&name)?;
        if mobile
            && let Some((core, archive)) =
                map.separate_static_cells(editor.inspector.profile(), |p| {
                    !matches!(p.kind.as_str(), "spawn" | "goal" | "actor")
                        && !map
                            .scene
                            .cinematic
                            .as_ref()
                            .is_some_and(|c| c.actors.contains_key(&p.id))
                        && super::play::appearance(map, p.id).spin == 0
                })?
        {
            let cells = format!("{name}.xrcells");
            if root.join(&cells).try_exists()? {
                return Err(invalid("Reserved mobile cell archive path"));
            }
            add(&cells)?;
            documents.insert(cells.into(), archive);
            documents.insert(name.into(), core.to_scene()?);
            continue;
        }
        // Preserve the authored scene bytes when no link or
        // component upgrade changed the effective snapshot.
        let bytes = match file.baseline() {
            Some(raw) if xrack_game::map::WorldMap::from_scene(raw)? == *map => raw.to_vec(),
            _ => file.snapshot(map)?,
        };
        documents.insert(name.into(), bytes);
    }
    let base = previous.map(CookIndex::read).transpose()?;
    CookIndex::publish_snapshot(&db, root, profile, &documents, base.as_ref(), out)
}
pub fn install(bundle: &Path, base: Option<&Path>, out: &Path) -> io::Result<usize> {
    install_with_profile(bundle, base, out, crate::GameProfile::new()?)
}
pub fn install_with_profile(
    bundle: &Path,
    base: Option<&Path>,
    out: &Path,
    profile: crate::GameProfile,
) -> io::Result<usize> {
    let files = xrack_assets::cook::CookIndex::install(bundle, base, out)?;
    if let Err(e) = super::check_project_with_profile(out, 0, profile) {
        let _ = fs::remove_dir_all(out);
        return Err(e);
    }
    Ok(files)
}

pub fn merge(base: &Path, local: &Path, other: &Path, output: &Path) -> io::Result<()> {
    let profile = crate::GameProfile::new()?;
    xrack_game::map::MapFile::merge_into(base, local, other, output, &profile, |map| {
        profile.start(map, Default::default()).map(|_| ())
    })
}

pub(super) fn load_replacement(
    db: &mut AssetDatabase,
    key: &str,
    file: &Path,
) -> io::Result<MeshAsset3D> {
    if !model_key(key) {
        return Err(invalid("Select a mesh"));
    }
    let canonical = file.canonicalize()?;
    let loaded = xrack_scene_import::load_mesh_file(&canonical, Default::default())
        .map_err(io::Error::other)?;
    if loaded
        .inputs
        .iter()
        .any(|p| !p.starts_with(canonical.parent().unwrap_or(&canonical)))
    {
        return Err(invalid(
            "Keep model dependencies in the source folder or its subfolders",
        ));
    }
    db.register(key, canonical, loaded.inputs)?;
    Ok(loaded.asset)
}
/// Recover the project manifest without trying to load the missing source.
/// Reuse the editor's checked, non-overwriting import transaction.
pub fn repair_model(root: &Path, key: &str, file: &Path) -> io::Result<()> {
    let root = root.canonicalize()?;
    let mut manifest = fs::read(root.join("assets.json"))?;
    let db = AssetDatabase::from_manifest(&manifest)?;
    if db.source(key).is_none() {
        return Err(invalid("Asset key not found in project"));
    }
    let mut updates = AssetDatabase::default();
    load_replacement(&mut updates, key, file)?;
    save_imports(&root, &updates, &mut manifest, &[key.into()].into())?;
    Ok(())
}
