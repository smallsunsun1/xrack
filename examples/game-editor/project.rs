use super::{Editor, invalid};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};
use xrack_assets::AssetDatabase;
use xrack_runtime::MeshAsset3D;

pub(super) type Images = BTreeMap<String, xrack_runtime::TextureData2D>;
pub(super) fn image_key(key: &str) -> bool {
    key.ends_with(".xrtex")
}
pub(super) fn image(path: &Path) -> io::Result<xrack_runtime::TextureData2D> {
    use std::io::Read;
    let mut raw = Vec::new();
    let f = fs::File::open(path)?;
    if !f.metadata()?.is_file() {
        return Err(invalid("Select PNG File"));
    }
    f.take(xrack_assets::MAX_ASSET_BYTES + 1)
        .read_to_end(&mut raw)?;
    if raw.len() as u64 > xrack_assets::MAX_ASSET_BYTES {
        return Err(invalid("Texture exceeds size limit"));
    }
    let raster = xrack_assets::decode_png(&raw).map_err(io::Error::other)?;
    let [w, h] = raster.size;
    let data = xrack_runtime::TextureData2D::from_rgba8(w.into(), h.into(), raster.rgba);
    if !data.is_valid() {
        return Err(invalid("Invalid texture size"));
    }
    Ok(data)
}
pub(super) fn images(db: &AssetDatabase) -> io::Result<Images> {
    db.iter()
        .filter(|(key, _)| image_key(key))
        .map(|(key, s)| {
            if s.inputs.len() != 1 || !s.inputs.contains(&s.file) {
                return Err(invalid("Texture missing from manifest"));
            }
            Ok((key.to_owned(), image(&s.file)?))
        })
        .collect()
}
pub(super) fn import_images(
    files: &[PathBuf],
    existing: &AssetDatabase,
    mut progress: impl FnMut(usize) -> io::Result<()>,
) -> io::Result<(AssetDatabase, Images)> {
    let mut db = AssetDatabase::default();
    let mut textures = Images::new();
    let mut seen: std::collections::BTreeSet<_> = existing
        .iter()
        .filter(|(key, _)| image_key(key))
        .map(|(_, s)| s.file.clone())
        .collect();
    for (i, file) in files.iter().enumerate() {
        progress(i)?;
        let path = file.canonicalize()?;
        if !seen.insert(path.clone()) {
            return Err(invalid("Texture imported"));
        }
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| invalid("Invalid texture name"))?;
        let key = (1..=65536)
            .map(|n| {
                if n == 1 {
                    format!("{name}.xrtex")
                } else {
                    format!("{n}-{name}.xrtex")
                }
            })
            .find(|key| existing.source(key).is_none() && !textures.contains_key(key))
            .ok_or_else(|| invalid("Texture name conflict"))?;
        if key.len() > 96 || xrack_ecs::AssetRef::new(&key).is_err() {
            return Err(invalid("Texture name too long or invalid"));
        }
        let data = image(&path)?;
        db.register(&key, path.clone(), [path].into_iter().collect())?;
        textures.insert(key, data);
    }
    Ok((db, textures))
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

pub(super) fn models(db: &AssetDatabase) -> io::Result<BTreeMap<String, MeshAsset3D>> {
    db.iter()
        .filter(|(key, _)| !image_key(key))
        .map(|(key, s)| {
            let loaded =
                xrack_scene_import::load_declared_mesh(&s.file, Default::default(), &s.inputs)
                    .map_err(io::Error::other)?;
            Ok((key.to_owned(), loaded.asset))
        })
        .collect()
}
pub(super) fn read(dir: &Path) -> io::Result<Editor> {
    read_with(dir, super::play::registry()?)
}
pub(super) fn read_with(dir: &Path, registry: xrack_ecs::Registry) -> io::Result<Editor> {
    Editor::project_levels(dir, registry, false)
}
pub(super) fn read_assets(
    dir: &Path,
) -> io::Result<(AssetDatabase, BTreeMap<String, MeshAsset3D>)> {
    let manifest = dir.join("assets.json").canonicalize()?;
    if !manifest.starts_with(dir)
        || !manifest.is_file()
        || manifest.metadata()?.len() > 16 * 1024 * 1024
    {
        return Err(invalid("Invalid asset manifest"));
    }
    let db = AssetDatabase::from_manifest(&fs::read(manifest)?)?.resolve(dir)?;
    let assets = models(&db)?;
    Ok((db, assets))
}
impl Editor {
    /// Only create new destinations. Publish the manifest last, after a
    /// restricted re-import so an incomplete package cannot be opened.
    pub(super) fn export(&self, output: &Path) -> io::Result<()> {
        self.write_project(output, false)
    }
    fn write_project(&self, output: &Path, stream: bool) -> io::Result<()> {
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
            images(&resolved)?;
            for (index, (file, map)) in self.documents().enumerate() {
                let registry = self.inspector.registry();
                self.validate_plugins(map)?;
                self.inspector.validate(map)?;
                super::workbench::motion::validate(map, &exported)?;
                super::play::Session::start(map, registry)?;
                let target = output.join(self.levels.catalog.file(index)?);
                let bytes = if stream {
                    let packed = stream_map(map, registry, &target)?;
                    file.snapshot(&packed)?
                } else {
                    file.snapshot(map)?
                };
                fs::write(target, bytes)?;
            }
            self.levels.blueprints.export(output)?;
            self.levels.materials.export(output)?;
            fs::write(output.join("scenes.json"), self.levels.catalog.encode()?)?;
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
    fs::create_dir(dir)?;
    let target = dir.join(format!("xrack-player{}", std::env::consts::EXE_SUFFIX));
    let result = editor
        .write_project(&dir.join("content.xrgame"), true)
        .and_then(|_| fs::copy(executable, target))
        .map(|_| ());
    if result.is_err() {
        let _ = fs::remove_dir_all(dir);
    }
    result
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

/// Create a self-contained project. Assets are embedded into the editor
/// binary so templates work outside Bazel runfiles as well.
pub fn create(output: &Path, template: &str) -> io::Result<()> {
    use xrack_game::{map::WorldMap, scenes::SceneCatalog};
    if !matches!(template, "empty" | "patrol" | "arena") {
        return Err(invalid("Unknown project template"));
    }
    fs::create_dir(output)?;
    let result = (|| -> io::Result<()> {
        let mut db = AssetDatabase::default();
        let mut catalog = SceneCatalog::default();
        if template == "empty" {
            let mut map = WorldMap::new([32, 20], [32, 32])?;
            map.place("spawn", [512, 320])?;
            fs::write(output.join("scene.tmj"), map.to_tiled()?)?;
        } else {
            fs::create_dir(output.join("assets"))?;
            fs::write(
                output.join("assets/beacon.obj"),
                include_bytes!("samples/beacon.obj"),
            )?;
            fs::write(
                output.join("assets/beacon.mtl"),
                include_bytes!("samples/beacon.mtl"),
            )?;
            db.register(
                "beacon.obj",
                "assets/beacon.obj".into(),
                ["assets/beacon.mtl".into()].into(),
            )?;
            fs::write(
                output.join("scene.tmj"),
                include_bytes!("samples/patrol.tmj"),
            )?;
            if template == "arena" {
                fs::write(
                    output.join("assets/prism.gltf"),
                    include_bytes!("samples/prism.gltf"),
                )?;
                db.register("prism.gltf", "assets/prism.gltf".into(), Default::default())?;
                fs::write(
                    output.join("arena.tmj"),
                    include_bytes!("samples/arena.tmj"),
                )?;
                let index = catalog.add("arena")?;
                catalog.set_entry(index)?;
            }
        }
        fs::write(output.join("scenes.json"), catalog.encode()?)?;
        fs::write(output.join("assets.json"), db.manifest()?)?;
        super::check_project(output, 1)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(output);
    }
    result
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
/// New imports live in a fresh directory until every referenced file can
/// be decoded. Never replace a project manifest changed by another editor.
pub(super) fn save_imports(
    root: &Path,
    sources: &AssetDatabase,
    original: &mut Vec<u8>,
    remapped: &std::collections::BTreeSet<String>,
) -> io::Result<AssetDatabase> {
    use io::Write;
    let path = root.join("assets.json");
    let mut db = AssetDatabase::from_manifest(original)?;
    let folder = destination(&root.join("import"), "models")?;
    let rel = folder.strip_prefix(root).map_err(io::Error::other)?;
    let copies = plan(sources, &mut db, rel, remapped)?;
    let bytes = db.manifest()?;
    fs::create_dir(&folder)?;
    let result = (|| {
        copy_assets(root, copies)?;
        let resolved = db.resolve(root)?;
        models(&resolved)?;
        images(&resolved)?;
        let tmp = folder.join("pending.json");
        let mut file = fs::File::create_new(&tmp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        if fs::read(&path)? != *original {
            return Err(invalid("Another process changed the asset manifest"));
        }
        fs::rename(tmp, &path)?;
        *original = bytes;
        Ok(resolved)
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(folder);
    }
    result
}

/// Build a dependency-complete whole-project bundle, including every scene.
pub fn cook(root: &Path, profile: &str, previous: Option<&Path>, out: &Path) -> io::Result<usize> {
    use xrack_assets::cook::CookIndex;
    let editor = read(root)?;
    let mut db = AssetDatabase::from_manifest(&fs::read(root.join("assets.json"))?)?;
    let mut add = |file: &str| -> io::Result<()> {
        let key = format!("document/{file}");
        if db.source(&key).is_some() {
            return Err(invalid("Project and asset files share a name"));
        }
        db.register(&key, file.into(), Default::default())
    };
    add("assets.json")?;
    if root.join(crate::materials::catalog::FILE).try_exists()? {
        add(crate::materials::catalog::FILE)?;
    }
    if root.join(crate::logic::assets::FILE).try_exists()? {
        add(crate::logic::assets::FILE)?;
    }
    if root.join("scenes.json").try_exists()? {
        add("scenes.json")?;
    }
    for (i, (_, map)) in editor.documents().enumerate() {
        editor.inspector.validate(map)?;
        super::workbench::motion::validate(map, &editor.assets)?;
        super::play::Session::start(map, editor.inspector.registry())?;
        add(&editor.levels.catalog.file(i)?)?;
    }
    let base = previous.map(CookIndex::read).transpose()?;
    CookIndex::build(&db, root, profile)?.publish(root, base.as_ref(), out)
}
pub fn install(bundle: &Path, base: Option<&Path>, out: &Path) -> io::Result<usize> {
    let files = xrack_assets::cook::CookIndex::install(bundle, base, out)?;
    if let Err(e) = super::check_project(out, 0) {
        let _ = fs::remove_dir_all(out);
        return Err(e);
    }
    Ok(files)
}

pub fn merge(base: &Path, local: &Path, other: &Path, output: &Path) -> io::Result<()> {
    let registry = super::play::registry()?;
    xrack_game::map::MapFile::merge_into(base, local, other, output, &registry, |map| {
        super::play::Session::start(map, &registry).map(|_| ())
    })
}

pub(super) fn load_replacement(
    db: &mut AssetDatabase,
    key: &str,
    file: &Path,
) -> io::Result<MeshAsset3D> {
    if image_key(key) {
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
