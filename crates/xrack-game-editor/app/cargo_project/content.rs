//! Cargo projects keep stable asset keys in world/assets.json. Only explicit
//! catalog edits write it. Check, play and export never silently index files.
use super::{invalid, studio};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use studio::{ProjectDocument, game_content::Library};
use xrack_game::{
    map::WorldMap,
    project::{FILE, MAX_MANIFEST, Manifest, read_file},
};

#[derive(clap::Args)]
pub(crate) struct Options {
    /// Register regular files beneath world/assets using relative names.
    #[arg(long,conflicts_with_all=["key","relink_from"])]
    scan: bool,
    /// Stable key for an imported file. Paths are relative to world/.
    #[arg(long, requires = "file", conflicts_with = "relink_from")]
    key: Option<String>,
    #[arg(long, requires = "key")]
    file: Option<PathBuf>,
    /// Additional inputs, for example external geometry buffers.
    #[arg(long, requires = "key")]
    input: Vec<PathBuf>,
    /// Update a moved source and all sidecar references without changing its key.
    #[arg(long, requires = "relink_to")]
    relink_from: Option<PathBuf>,
    #[arg(long, requires = "relink_from")]
    relink_to: Option<PathBuf>,
}

impl Options {
    pub fn execute(&self, root: &Path) -> io::Result<()> {
        let mut library = Library::open(root)?;
        if self.scan {
            library.scan()?;
        } else if let (Some(key), Some(file)) = (&self.key, &self.file) {
            if library.db.source(key).is_some() {
                return Err(invalid(
                    "Key already exists. Use --relink-from to move a source.",
                ));
            }
            library
                .db
                .register(key, file.clone(), self.input.iter().cloned().collect())?;
        } else if let (Some(from), Some(to)) = (&self.relink_from, &self.relink_to) {
            library.db = library.db.relocated(&[(from.clone(), to.clone())].into())?;
        }
        if self.scan || self.key.is_some() || self.relink_from.is_some() {
            library.save()?;
        }
        println!("{}", serde_json::to_string_pretty(&inventory(root)?)?);
        Ok(())
    }
}
pub(super) fn inventory(root: &Path) -> io::Result<serde_json::Value> {
    let library = Library::open(root)?;
    library.validate()?;
    let mut scenes = BTreeMap::new();
    let mut used = BTreeSet::new();
    for id in ProjectDocument::levels(root)? {
        let doc = ProjectDocument::load(root, Some(&id))?;
        let map = WorldMap::from_tiled(&doc.bytes)?;
        let references = library
            .references(&map)
            .map_err(|e| invalid(format!("{id}: {e}")))?;
        used.extend(references.iter().cloned());
        scenes.insert(
            id,
            serde_json::json!({"objects":map.objects.len(),"references":references}),
        );
    }
    let files=library.db.iter().map(|(key,src)|serde_json::json!({"key":key,"file":src.file,"inputs":src.inputs,"revision":src.revision,"referenced_in_document":used.contains(key)})).collect::<Vec<_>>();
    Ok(serde_json::json!({"scenes":scenes,"assets":files}))
}

/// Publish the manifest last. A failed update can never truncate an existing map.
pub(super) fn create_level(
    root: &Path,
    name: &str,
    from: Option<&str>,
    entry: bool,
) -> io::Result<()> {
    let file = root.join(FILE);
    let before = read_file(&file, MAX_MANIFEST)?;
    let mut manifest = Manifest::decode(&before)?;
    let doc = ProjectDocument::game_level(root, from, &manifest.game)?;
    if doc.workspace.is_some() {
        return Err(invalid("Expected standalone scene"));
    }
    WorldMap::from_tiled(&doc.bytes)?;
    manifest.levels.push(name.to_owned());
    if entry {
        manifest.entry = name.to_owned();
    }
    manifest.validate()?;
    let bytes = serde_json::to_vec_pretty(&manifest)?;
    if bytes.len() > MAX_MANIFEST {
        return Err(invalid("Manifest too large"));
    }
    let mut updated = tempfile::NamedTempFile::new_in(root)?;
    updated.write_all(&bytes)?;
    updated.as_file().sync_all()?;
    let mut scene = tempfile::NamedTempFile::new_in(root)?;
    scene.write_all(&doc.bytes)?;
    scene.as_file().sync_all()?;
    let target = root.join(format!("{name}.tmj"));
    let current = std::fs::File::options()
        .read(true)
        .write(true)
        .open(&file)?;
    current.try_lock().map_err(io::Error::other)?;
    // Windows denies reads from another handle while the manifest is locked.
    let mut locked = Vec::new();
    std::io::Read::take(&current, MAX_MANIFEST as u64 + 1).read_to_end(&mut locked)?;
    if locked != before || read_file(&doc.path, studio::ipc::MAX_SCENE)? != doc.bytes {
        return Err(invalid("Project changed during scene creation"));
    }
    scene.persist_noclobber(&target).map_err(|e| e.error)?;
    studio::game_content::replace_locked_manifest(updated, &file)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scene_and_asset_catalog_survive_relocation_and_desktop_cooking() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("game");
        super::super::create(&root, "orbit", None)?;
        let root = root.join("world");
        create_level(&root, "lab", Some("main"), true)?;
        assert!(create_level(&root, "LAB", None, false).is_err());
        assert!(create_level(&root, "../bad", None, false).is_err());
        assert_eq!(ProjectDocument::load(&root, None)?.level, "lab");
        std::fs::write(root.join("assets/test.txt"), "level data")?;
        let mut lib = Library::open(&root)?;
        assert_eq!(lib.scan()?, 1);
        let mut stale = Library::open(&root)?;
        lib.save()?;
        assert!(stale.save().is_err());
        std::fs::rename(root.join("assets/test.txt"), root.join("assets/new.txt"))?;
        assert!(inventory(&root).is_err());
        lib.db = lib.db.relocated(
            &[(
                PathBuf::from("assets/test.txt"),
                PathBuf::from("assets/new.txt"),
            )]
            .into(),
        )?;
        lib.save()?;
        let bundle = dir.path().join("bundle");
        studio::cook_game(&root, "desktop", None, &bundle, |_| Ok(()))?;
        let out = dir.path().join("install");
        studio::install_game(&bundle, None, &out, None, |_| Ok(()))?;
        assert_eq!(std::fs::read(out.join("assets/new.txt"))?, b"level data");
        assert_eq!(inventory(&out)?, inventory(&root)?);
        assert!(Library::open(&out)?.db.source("test.txt").is_some());
        Ok(())
    }
}
