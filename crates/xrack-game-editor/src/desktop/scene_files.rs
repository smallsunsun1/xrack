//! Scene names are gameplay identities. Only the catalog knows physical paths.
use super::{invalid, levels, project, relocate};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

#[derive(Default, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ScenePlan {
    pub paths: BTreeMap<String, String>,
    pub order: Vec<String>,
    pub entry: Option<String>,
}
#[derive(Serialize)]
pub struct SceneFiles {
    pub catalog: ScenePlan,
    pub applied: bool,
    pub retained: Vec<PathBuf>,
}

/// Stage all names before replacing the catalog. Existing files, symlinks and
/// stale editor buffers never become implicit overwrite instructions.
pub fn organize_scenes(project: &Path, plan: &ScenePlan, apply: bool) -> io::Result<SceneFiles> {
    let root = project.canonicalize()?;
    let manifest = root.join("scenes.json");
    let (before, raw) = levels::read_catalog(&root)?;
    let mut after = before.clone();
    if !plan.order.is_empty() {
        after.reorder(&plan.order)?;
    }
    if let Some(id) = &plan.entry {
        after.set_entry(after.index_of(id)?)?;
    }
    if !plan.paths.is_empty() {
        after.set_files(
            plan.paths
                .iter()
                .map(|(key, path)| (key.as_str(), path.as_str())),
        )?;
    }
    let mut moves = Vec::new();
    let paths = after
        .names()
        .iter()
        .enumerate()
        .map(|(i, id)| Ok((id.clone(), after.file(i)?)))
        .collect::<io::Result<BTreeMap<_, _>>>()?;
    for (i, id) in before.names().iter().enumerate() {
        let src = levels::scene_path(&root, &before, i)?;
        let file = paths.get(id).ok_or_else(|| invalid("Missing scene path"))?;
        if *file == before.file(i)? {
            continue;
        }
        let dest = PathBuf::from(file);
        relocate::destination(&root, &dest, false)?;
        let map = xrack_game::map::WorldMap::from_scene(&fs::read(&src)?)?;
        if map.scene.scenery.is_some()
            || root
                .join(format!("{}.xrcells", before.file(i)?))
                .try_exists()?
        {
            return Err(invalid(
                "Move the authored source scene, then rebuild its streaming archive",
            ));
        }
        moves.push((src, dest));
    }
    let mut report = SceneFiles {
        catalog: ScenePlan {
            paths,
            order: after.names().to_vec(),
            entry: Some(after.names()[after.entry()].clone()),
        },
        applied: false,
        retained: vec![],
    };
    if !apply || before == after {
        return Ok(report);
    }
    let original = raw.ok_or_else(|| invalid("Save the scene catalog before organizing files"))?;
    let mut lock = project::ManifestLock::acquire(&manifest, &original)?;
    let mut pending = tempfile::NamedTempFile::new_in(&root)?;
    pending.write_all(&after.encode()?)?;
    pending.as_file().sync_all()?;
    let mut staged = Vec::new();
    let publish = (|| {
        for (file, relative) in &moves {
            let stamp = project::FileStamp::read(file)?;
            let target = relocate::destination(&root, relative, true)?;
            fs::hard_link(file, &target)?;
            staged.push((file, target, stamp));
        }
        for (src, dest, stamp) in &staged {
            if project::FileStamp::read(src)? != *stamp || project::FileStamp::read(dest)? != *stamp
            {
                return Err(invalid("A scene changed while publishing the catalog"));
            }
        }
        lock.verify(&manifest, &original)?;
        pending.persist(&manifest).map_err(|e| e.error)?;
        Ok(())
    })();
    if let Err(e) = publish {
        for (_, path, stamp) in staged {
            if project::FileStamp::read(&path).ok() == Some(stamp) {
                let _ = fs::remove_file(path);
            }
        }
        return Err(e);
    }
    report.applied = true;
    for (old, new, stamp) in staged {
        if project::FileStamp::read(old).ok().as_ref() != Some(&stamp)
            || project::FileStamp::read(&new).ok().as_ref() != Some(&stamp)
            || fs::remove_file(old).is_err()
        {
            report
                .retained
                .push(old.strip_prefix(&root).unwrap_or(old).to_owned());
        }
    }
    Ok(report)
}

impl super::Editor {
    pub(super) fn scene_file_action(
        &mut self,
        ui: &mut super::Studio,
        action: &str,
    ) -> io::Result<&'static str> {
        let root = self
            .levels
            .directory
            .clone()
            .ok_or_else(|| invalid("Open a saved Studio project"))?;
        if self.session.is_some()
            || self.peer.is_some()
            || self.pending_import.is_some()
            || self.file.cell_session().is_some()
            || self.panels.mode != 1
        {
            return Err(invalid(
                "Organize scenes in a local project with Play stopped",
            ));
        }
        let current = self.levels.index;
        let catalog = self.levels.catalog.clone();
        let id = catalog.names()[current].clone();
        if action == "scene-file-open" {
            ui.set_scene_destination(catalog.file(current)?);
            ui.set_organizing_scene(true);
            return Ok("File paths and order can change without changing the scene ID");
        }
        if !ui.get_organizing_scene() {
            return Err(invalid("Open scene organization first"));
        }
        if self.pending_changes() != 0 || !self.levels.pending.is_empty() || self.work.recoverable {
            return Err(invalid(
                "Save all scenes and resolve any recovery before organizing files",
            ));
        }
        let (disk, bytes) = levels::read_catalog(&root)?;
        if disk != catalog || bytes != self.levels.original {
            return Err(invalid("Scene catalog changed outside Studio"));
        }
        for (file, _) in self.documents() {
            file.check_revision()?;
        }
        let mut plan = ScenePlan::default();
        let mut next = catalog.clone();
        match action {
            "scene-file-rename" => {
                let dest = ui.get_scene_destination().trim().to_owned();
                next.set_file(&id, &dest)?;
                plan.paths.insert(id.clone(), dest);
            }
            "scene-file-up" | "scene-file-down" => {
                let index = if action == "scene-file-up" {
                    current.checked_sub(1)
                } else {
                    current
                        .checked_add(1)
                        .filter(|&i| i < catalog.names().len())
                }
                .ok_or_else(|| invalid("Already at the end of the list"))?;
                plan.order = catalog.names().to_vec();
                plan.order.swap(index, current);
                next.reorder(&plan.order)?;
            }
            _ => return Err(invalid("Unknown scene file operation")),
        }
        let order = catalog
            .names()
            .iter()
            .map(|key| next.index_of(key))
            .collect::<io::Result<Vec<_>>>()?;
        let report = organize_scenes(&root, &plan, true)?;
        if !report.applied {
            return Ok("Scene catalog unchanged");
        }
        self.levels.parked = std::mem::take(&mut self.levels.parked)
            .into_iter()
            .map(|(i, p)| (order[i], p))
            .collect();
        self.levels.suspended = std::mem::take(&mut self.levels.suspended)
            .into_iter()
            .map(|(i, p)| (order[i], p))
            .collect();
        self.links.remap(&order);
        self.levels.index = order[current];
        self.panels.scene_page = self.levels.index / 7;
        let path = next.file(self.levels.index)?;
        self.levels.original = Some(next.encode()?);
        self.levels.catalog = next;
        self.inspector
            .configure_play(&self.levels.catalog, &self.levels.interface);
        if action == "scene-file-rename" {
            self.file.follow_move(root.join(&path))?;
            if self.watch.is_some() {
                self.watch = Some(super::watch::Watch::new(self.file.path(), &self.sources));
            }
        }
        self.open_workspace();
        ui.set_scene_destination(path);
        Ok(if report.retained.is_empty() {
            "Scene catalog updated"
        } else {
            "Scene moved. A changed source file was retained"
        })
    }
}
