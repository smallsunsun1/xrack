//! Transactional asset input moves. The project stays readable with its
//! previous manifest throughout staging. Publication swaps one manifest;
//! old files are retired only after the new dependency graph can be opened.
use super::{invalid, project};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Write},
    path::{Component, Path, PathBuf},
};
use xrack_assets::AssetDatabase;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AssetMove {
    /// A primary file, sidecar or directory containing declared inputs.
    pub from: PathBuf,
    pub to: PathBuf,
    /// The files have already been moved outside the editor.
    #[serde(default)]
    pub relink: bool,
}
#[derive(Serialize)]
pub struct AssetImpact {
    pub file: PathBuf,
    pub destination: PathBuf,
    pub keys: Vec<String>,
    pub existing: bool,
    /// Same extension, size and content. Multiple matches need a choice.
    pub candidates: Vec<PathBuf>,
    pub relink: bool,
}
#[derive(Serialize)]
pub struct AssetChanges {
    pub suggested: Vec<AssetMove>,
    pub inputs: Vec<AssetImpact>,
    pub affected: Vec<String>,
    /// Declared asset key -> stable level ID -> authored slot count.
    /// Includes unplaced prefab parts, even when the source file is missing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scene_references: Option<BTreeMap<String, BTreeMap<String, usize>>>,
    pub applied: bool,
    /// Nonfatal removals that could not be completed after publication.
    pub retained: Vec<PathBuf>,
}
pub(super) fn portable(p: &Path) -> bool {
    p.to_str().is_some_and(|s| {
        !s.is_empty()
            && !s.contains([':', '\\', '\0'])
            && s.split('/').all(|v| !v.is_empty() && v != "." && v != "..")
    }) && p
        .components()
        .all(|part| matches!(part, Component::Normal(_)))
}
pub(super) fn check_source(root: &Path, relative: &Path) -> io::Result<PathBuf> {
    let file = root.join(relative);
    if !file.symlink_metadata()?.is_file()
        || file.canonicalize()? != file
        || !file.starts_with(root)
    {
        return Err(invalid(
            "Asset inputs must be regular files inside this project",
        ));
    }
    Ok(file)
}
pub(super) fn destination(root: &Path, relative: &Path, create: bool) -> io::Result<PathBuf> {
    let parent = relative
        .parent()
        .ok_or_else(|| invalid("Invalid asset path"))?;
    let mut dir = root.to_owned();
    for component in parent.components() {
        dir.push(component);
        match dir.symlink_metadata() {
            Ok(m) if m.is_dir() => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                if create {
                    fs::create_dir(&dir)?;
                }
            }
            _ => return Err(invalid("Destination traverses a link or file")),
        }
    }
    let file = root.join(relative);
    match file.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(file),
        _ => Err(io::Error::other(format!(
            "Destination already exists: {}",
            relative.display()
        ))),
    }
}

pub fn relocate_assets(
    root: &Path,
    operations: &[AssetMove],
    apply: bool,
) -> io::Result<AssetChanges> {
    relocate_assets_with_usage(root, operations, apply, None)
}

/// Collect typed scene dependencies before staging any files. A repair
/// preview must work even when loading the asset database itself would fail.
pub fn relocate_assets_with_usage(
    root: &Path,
    operations: &[AssetMove],
    apply: bool,
    profile: Option<super::GameProfile>,
) -> io::Result<AssetChanges> {
    let root = root.canonicalize()?;
    let manifest = check_source(&root, Path::new("assets.json"))?;
    if manifest.metadata()?.len() > 16 << 20 || operations.len() > 4096 {
        return Err(invalid("Asset plan too large"));
    }
    let original = fs::read(&manifest)?;
    let db = AssetDatabase::from_manifest(&original)?;
    let graph = db.dependents();
    let mut changed = BTreeMap::new();
    let mut repair = BTreeSet::new();
    for action in operations {
        if !portable(&action.from) || !portable(&action.to) || action.from == action.to {
            return Err(invalid("Use distinct project-relative paths"));
        }
        let count = changed.len();
        for &file in graph.keys() {
            let Ok(suffix) = file.strip_prefix(&action.from) else {
                continue;
            };
            let path = if suffix.as_os_str().is_empty() {
                action.to.clone()
            } else {
                action.to.join(suffix)
            };
            if file == Path::new("assets.json") || changed.insert(file.to_owned(), path).is_some() {
                return Err(invalid("Overlapping or protected source paths"));
            }
            if action.relink {
                repair.insert(file.to_owned());
            }
        }
        if count == changed.len() {
            return Err(io::Error::other(format!(
                "No declared inputs under {}",
                action.from.display()
            )));
        }
    }
    let updated = db.relocated(&changed)?;
    let mut keys = BTreeSet::new();
    let mut inputs = Vec::new();
    for (file, owners) in graph {
        if !operations.is_empty() && !changed.contains_key(file) {
            continue;
        }
        let to = changed
            .get(file)
            .cloned()
            .unwrap_or_else(|| file.to_owned());
        let relink = repair.contains(file);
        let existing = check_source(&root, file).is_ok();
        if !operations.is_empty() {
            if relink {
                check_source(&root, &to)?;
            } else {
                check_source(&root, file)?;
                destination(&root, &to, false)?;
            }
            keys.extend(owners.iter().copied().map(String::from));
        }
        inputs.push(AssetImpact {
            file: file.into(),
            destination: to,
            existing,
            candidates: vec![],
            relink,
            keys: owners.into_iter().map(str::to_owned).collect(),
        });
    }
    let scene_references = if let Some(profile) = profile {
        let (catalog, _) = super::levels::read_catalog(&root)?;
        let registry = profile.resolve(&catalog)?;
        let mut usage: BTreeMap<String, BTreeMap<String, usize>> = inputs
            .iter()
            .flat_map(|input| input.keys.iter().cloned())
            .map(|key| (key, BTreeMap::new()))
            .collect();
        for (i, scene) in catalog.names().iter().enumerate() {
            let path = super::levels::scene_path(&root, &catalog, i)?;
            let (_, doc) = super::Editor::level_document(&path, false, &registry, false)?;
            for (key, count) in doc.current().asset_usage(&registry, ("Visual", "model"))? {
                if let Some(references) = usage.get_mut(&key) {
                    references.insert(scene.clone(), count);
                }
            }
        }
        Some(usage)
    } else {
        None
    };
    let mut report = AssetChanges {
        scene_references,
        suggested: vec![],
        inputs,
        affected: keys.into_iter().collect(),
        applied: false,
        retained: vec![],
    };
    if operations.is_empty() {
        super::fingerprints::suggest(&root, &original, &mut report)?;
        return Ok(report);
    }
    // Re-import the proposed paths, including sibling files referenced by
    // OBJ/glTF. An invalid relative URI fails before touching project files.
    let stage = tempfile::tempdir()?;
    let mut verified = BTreeSet::new();
    let inverse = changed
        .iter()
        .map(|(k, v)| (v, k))
        .collect::<BTreeMap<_, _>>();
    for (_, entry) in updated.iter() {
        for name in &entry.inputs {
            if !verified.insert(name) {
                continue;
            }
            let source = inverse
                .get(name)
                .copied()
                .filter(|p| !repair.contains(*p))
                .unwrap_or(name);
            let src = check_source(&root, source)?;
            let dest = destination(stage.path(), name, true)?;
            if fs::hard_link(&src, &dest).is_err() {
                fs::copy(src, dest)?;
            }
        }
    }
    let trial = updated.resolve(stage.path())?;
    project::models(&trial)?;
    project::images(&trial)?;
    project::sounds(&trial)?;
    if !apply {
        return Ok(report);
    }
    let mut guard = project::ManifestLock::acquire(&manifest, &original)?;
    let new = super::fingerprints::manifest(stage.path(), &updated)?;
    let mut pending = tempfile::NamedTempFile::new_in(&root)?;
    pending.write_all(&new)?;
    pending.as_file().sync_all()?;
    let mut staged = Vec::new();
    let publish = (|| -> io::Result<()> {
        for row in report.inputs.iter().filter(|i| !i.relink) {
            let src = check_source(&root, &row.file)?;
            let stamp = project::FileStamp::read(&src)?;
            let dest = destination(&root, &row.destination, true)?;
            // A link never overwrites a concurrent file. Cross-device moves
            // are rejected so that rollback never needs a half-written copy.
            fs::hard_link(&src, &dest)?;
            staged.push((row, dest, stamp));
        }
        let resolved = updated.resolve(&root)?;
        project::models(&resolved)?;
        project::images(&resolved)?;
        project::sounds(&resolved)?;
        for (row, path, stamp) in &staged {
            if project::FileStamp::read(&root.join(&row.file))? != *stamp
                || project::FileStamp::read(path)? != *stamp
            {
                return Err(invalid("An asset changed during relocation"));
            }
        }
        guard.verify(&manifest, &original)?;
        crate::game_content::replace_locked_manifest(pending, &manifest)?;
        Ok(())
    })();
    if let Err(error) = publish {
        for (_, file, stamp) in staged.iter().rev() {
            if project::FileStamp::read(file).is_ok_and(|v| v == *stamp) {
                let _ = fs::remove_file(file);
            }
        }
        return Err(error);
    }
    report.applied = true;
    for (row, dest, stamp) in staged {
        // Keep a new external edit at either name. The caller can inspect
        // the retained original and decide how to merge those changes.
        let origin = root.join(&row.file);
        if !project::FileStamp::read(&dest).is_ok_and(|v| v == stamp)
            || !project::FileStamp::read(&origin).is_ok_and(|v| v == stamp)
            || fs::remove_file(&origin).is_err()
        {
            report.retained.push(row.file.clone());
        }
    }
    Ok(report)
}
