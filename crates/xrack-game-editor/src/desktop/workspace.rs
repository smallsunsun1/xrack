//! Transactions that span scenes. Drafts stay separate from the project files.
use super::{Editor, History, MapFile, WorldMap, invalid, levels::Parked};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Read, Write},
    path::PathBuf,
};
use xrack_game::scenes::SceneCatalog;

#[derive(Default)]
pub(super) struct Workspace {
    pub recoverable: bool,
    observed: Option<DraftStamp>,
    pub helpers_hidden: bool,
    pub snap: bool,
    pub extension: usize,
    pub isolate: bool,
    pub hidden: std::collections::BTreeSet<u32>,
    owned: Option<Vec<u8>>,
    catalog: SceneCatalog,
}

pub(super) enum Command {
    Marquee { from: [f64; 2], to: [f64; 2] },
    Reparent { child: u32, parent: u32 },
    Snap,
    Align(usize),
    Isolate,
    Visibility(Option<u32>),
    ShowAll,
    Move([i64; 2]),
    Plugin { execute: bool, delta: i32 },
    Save { all: bool },
    SetEntry,
    Undo,
    Redo,
    Checkpoint,
    Recover,
    Discard,
}
impl Command {
    pub fn decode(name: &str, a: [f64; 2], b: [f64; 2]) -> io::Result<Option<Self>> {
        if a.into_iter().chain(b).any(|v| !v.is_finite()) {
            return Err(invalid("Invalid command argument"));
        }
        Ok(Some(match name {
            "plugin" | "plugin-run" => Self::Plugin {
                execute: name == "plugin-run",
                delta: a[0] as i32,
            },
            "rectangle" => Self::Marquee { from: a, to: b },
            "snap" => Self::Snap,
            "cell-focus" => Self::Isolate,
            "visibility" => Self::Visibility(Some(a[0] as u32)),
            "hide-selected" => Self::Visibility(None),
            "show-all" => Self::ShowAll,
            "align" if [0., 1., 2.].contains(&a[0]) => Self::Align(a[0] as usize),
            "move" => Self::Move(a.map(|v| v.clamp(-4294967295., 4294967295.) as i64)),
            "save" | "save-all" => Self::Save {
                all: name == "save-all",
            },
            "start-scene" => Self::SetEntry,
            "undo" => Self::Undo,
            "redo" => Self::Redo,
            "checkpoint" => Self::Checkpoint,
            "recover" => Self::Recover,
            "discard-recovery" => Self::Discard,
            _ => return Ok(None),
        }))
    }
}
#[derive(Serialize, Deserialize)]
struct Draft {
    version: u8,
    base: Option<String>,
    catalog: String,
    // Keep exact original bytes to detect another writer across restarts.
    scenes: Vec<(Option<String>, String)>,
}
fn utf8(bytes: &[u8]) -> io::Result<String> {
    String::from_utf8(bytes.to_vec()).map_err(io::Error::other)
}

// Recovery files are replaced atomically. Remember the file the user was
// offered so that a later action cannot discard another window's new draft.
#[derive(PartialEq)]
struct DraftStamp {
    bytes: u64,
    modified: std::time::SystemTime,
    #[cfg(unix)]
    identity: (u64, u64),
}
impl DraftStamp {
    fn read(path: &std::path::Path) -> io::Result<Self> {
        let meta = path.symlink_metadata()?;
        if !meta.is_file() {
            return Err(invalid("Expected a regular recovery file"));
        }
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

impl Editor {
    pub(super) fn draft_path(&self) -> PathBuf {
        if let Some(session) = self.file.cell_session()
            && let Some([x, z]) = session.cells().first()
        {
            return self
                .file
                .path()
                .with_added_extension(format!("{x}-{z}.recovery"));
        }
        self.levels.directory.as_ref().map_or_else(
            || self.file.path().with_added_extension("recovery"),
            |root| root.join(".xrack-recovery"),
        )
    }
    pub(super) fn open_workspace(&mut self) {
        self.work.catalog = self.levels.catalog.clone();
        self.work.recoverable = self.peer.is_none() && self.draft_path().is_file();
        self.work.observed = if self.work.recoverable {
            DraftStamp::read(&self.draft_path()).ok()
        } else {
            None
        };
    }
    fn lock_draft(&self) -> io::Result<fs::File> {
        let path = self.draft_path();
        let before = DraftStamp::read(&path)?;
        let file = fs::File::open(&path)?;
        file.try_lock().map_err(io::Error::other)?;
        if (self.work.recoverable && Some(&before) != self.work.observed.as_ref())
            || DraftStamp::read(&path)? != before
        {
            return Err(invalid(
                "Recovery changed in another window. Reopen the project to review it.",
            ));
        }
        Ok(file)
    }
    pub(super) fn pending_changes(&self) -> usize {
        usize::from(self.doc.dirty())
            + self
                .levels
                .parked
                .values()
                .filter(|d| d.doc.dirty())
                .count()
            + usize::from(self.work.catalog != self.levels.catalog)
            + usize::from(self.levels.imported)
    }
    fn read_draft(file: &fs::File) -> io::Result<Vec<u8>> {
        let meta = file.metadata()?;
        if !meta.is_file() || meta.len() > 280 * 1024 * 1024 {
            return Err(invalid("Invalid recovery file size or type"));
        }
        let mut v = Vec::new();
        file.take(meta.len()).read_to_end(&mut v)?;
        Ok(v)
    }
    pub(super) fn clear_owned(&mut self) -> io::Result<()> {
        if let Some(bytes) = &self.work.owned {
            let locked = self.lock_draft()?;
            if Self::read_draft(&locked)? != *bytes {
                return Err(invalid("Recovery file changed, Kept"));
            }
            fs::remove_file(self.draft_path())?;
            self.work.owned = None;
        }
        Ok(())
    }
    fn checkpoint(&mut self) -> io::Result<()> {
        if self.work.recoverable || self.peer.is_some() {
            return Ok(());
        }
        if self.pending_changes() == 0 {
            return self.clear_owned();
        }
        let draft = Draft {
            version: 1,
            base: self.levels.original.as_deref().map(utf8).transpose()?,
            catalog: utf8(&self.levels.catalog.encode()?)?,
            scenes: self
                .documents()
                .map(|(file, map)| {
                    Ok((
                        file.baseline().map(utf8).transpose()?,
                        utf8(&map.to_scene()?)?,
                    ))
                })
                .collect::<io::Result<_>>()?,
        };
        let bytes = serde_json::to_vec(&draft).map_err(io::Error::other)?;
        if self.work.owned.as_ref() == Some(&bytes) {
            let locked = self.lock_draft()?;
            if Self::read_draft(&locked)? != bytes {
                return Err(invalid("Recovery file changed in another window"));
            }
            return Ok(());
        }
        let path = self.draft_path();
        let mut tmp = tempfile::NamedTempFile::new_in(
            path.parent()
                .ok_or_else(|| invalid("No recovery directory"))?,
        )?;
        tmp.write_all(&bytes)?;
        tmp.as_file().sync_all()?;
        if let Some(old) = &self.work.owned {
            let locked = self.lock_draft()?;
            if *old != Self::read_draft(&locked)? {
                return Err(invalid("Recovery file changed in another window"));
            }
            tmp.persist(path).map_err(|e| e.error)?;
        } else {
            tmp.persist_noclobber(path).map_err(|e| e.error)?;
        }
        self.work.owned = Some(bytes);
        Ok(())
    }
    fn recover(&mut self) -> io::Result<()> {
        if !self.work.recoverable
            || self.levels.imported
            || self.work.catalog != self.levels.catalog
        {
            return Err(invalid("No restorable version or modified project"));
        }
        let locked = self.lock_draft()?;
        let raw = Self::read_draft(&locked)?;
        let d: Draft = serde_json::from_slice(&raw).map_err(io::Error::other)?;
        let catalog = SceneCatalog::decode(d.catalog.as_bytes())?;
        let current = self.levels.catalog.names().len();
        if d.version != 1
            || d.base.as_deref().map(str::as_bytes) != self.levels.original.as_deref()
            || !catalog.names().starts_with(self.levels.catalog.names())
            || d.scenes.len() != catalog.names().len()
            || (self.levels.directory.is_none() && catalog != self.levels.catalog)
        {
            return Err(invalid("Recovery file belongs to another revision"));
        }
        let mut docs = Vec::new();
        for (i, (base, bytes)) in d.scenes.into_iter().enumerate() {
            let map = WorldMap::from_scene(bytes.as_bytes())?;
            map.validate_components(self.inspector.registry())?;
            self.inspector.validate(&map)?;
            if i < current {
                let (file, doc) = if i == self.levels.index {
                    (&self.file, &self.doc)
                } else {
                    let p = &self.levels.parked[&i];
                    (&p.file, &p.doc)
                };
                if file.baseline() != base.as_deref().map(str::as_bytes)
                    || doc.can_undo()
                    || doc.can_redo()
                {
                    return Err(invalid("File or local draft changed. Keep recovery file"));
                }
                file.check_revision()?;
                docs.push((map, None));
            } else {
                let path = self
                    .levels
                    .directory
                    .as_ref()
                    .ok_or_else(|| invalid("Missing project directory"))?
                    .join(catalog.file(i)?);
                if base.is_some() || path.try_exists()? {
                    return Err(invalid("Restored scene filename conflict"));
                }
                docs.push((map, Some(MapFile::new(path))));
            }
        }
        for (i, (map, new)) in docs.into_iter().enumerate() {
            let selected = map.objects.first().map(|o| o.id);
            if let Some(file) = new {
                self.levels.pending.insert(i);
                self.levels.parked.insert(
                    i,
                    Parked {
                        view: None,
                        file,
                        doc: History::new(map, 64),
                        selected,
                    },
                );
            } else {
                let doc = if i == self.levels.index {
                    self.selected = selected;
                    &mut self.doc
                } else {
                    let slot = self
                        .levels
                        .parked
                        .get_mut(&i)
                        .ok_or_else(|| invalid("Scene closed"))?;
                    slot.selected = selected;
                    &mut slot.doc
                };
                doc.edit(|m| {
                    *m = map;
                    Ok::<_, io::Error>(())
                })?;
            }
        }
        self.levels.catalog = catalog;
        self.selected_set.clear();
        self.work.recoverable = false;
        self.work.observed = None;
        self.work.owned = Some(raw);
        Ok(())
    }
    pub(super) fn save_documents(&mut self, all: bool) -> io::Result<()> {
        // Detect known conflicts before publishing any of the files.
        for (i, (file, map)) in self.documents().enumerate() {
            if i == self.levels.index
                || self.levels.pending.contains(&i)
                || all && self.levels.parked.get(&i).is_some_and(|p| p.doc.dirty())
            {
                self.check_script_save(i, map)?;
                self.validate_plugins(map)?;
                file.check_revision()?;
                file.snapshot(map)?;
            }
        }
        self.save_level()?;
        if let Some(root) = self.levels.directory.as_deref() {
            // An optional editor cache must never turn a saved scene into a failed save.
            let _ = self.index_sources(root);
        }
        self.work.catalog = self.levels.catalog.clone();
        if let Some(watch) = &mut self.watch {
            watch.saved(self.file.path())
        }
        if all {
            for slot in self.levels.parked.values_mut().filter(|s| s.doc.dirty()) {
                slot.file.save(slot.doc.current())?;
                slot.doc.mark_saved();
            }
        }
        if self.pending_changes() == 0 {
            self.clear_owned()?
        } else if self.work.owned.is_some() {
            self.checkpoint()?
        }
        Ok(())
    }
    pub(super) fn execute(&mut self, command: Command) -> io::Result<&'static str> {
        use Command::*;
        if self.session.is_some() && !matches!(command, Discard) {
            return Err(invalid("Stop play to edit draft"));
        }
        match command {
            Save { .. } if self.peer.is_some() => {
                self.file.save(self.doc.current())?;
                Ok("Local copy saved, The server saves shared maps automatically")
            }
            Undo => {
                self.doc.undo();
                if self.pending_changes() == 0 {
                    self.clear_owned()?;
                }
                Ok("Undone")
            }
            Redo => {
                self.doc.redo();
                if self.pending_changes() == 0 {
                    self.clear_owned()?;
                }
                Ok("Redone")
            }
            Plugin { execute, delta } => self.plugin_action(execute, delta),
            Reparent { child, parent } => {
                self.doc.edit(|map| map.reparent(child, Some(parent)))?;
                self.selected = Some(child);
                self.selected_set.clear();
                self.multiple = false;
                Ok("Hierarchy updated")
            }
            Snap => {
                self.work.snap = !self.work.snap;
                Ok("Translation and rotation snapping toggled")
            }
            Align(axis) => {
                self.camera.align(axis);
                self.preview = true;
                Ok("View aligned")
            }
            ShowAll => {
                self.work.hidden.clear();
                Ok("All objects visible")
            }
            Visibility(id) => {
                let target = id
                    .or(self.selected)
                    .ok_or_else(|| invalid("Select an object first"))?;
                if !self.doc.current().objects.iter().any(|p| p.id == target) {
                    return Err(invalid("Object removed"));
                }
                let show = self.work.hidden.contains(&target);
                let keys = if id.is_some() {
                    vec![target]
                } else {
                    self.targets(target)
                };
                for key in keys {
                    if show {
                        self.work.hidden.remove(&key);
                    } else {
                        self.work.hidden.insert(key);
                    }
                }
                Ok(if show {
                    "Object visible"
                } else {
                    "Hidden in editor only, Visible in play and export"
                })
            }
            Isolate => {
                if !self.work.isolate && self.selected.is_none() {
                    return Err(invalid("Select an object first"));
                }
                self.work.isolate = !self.work.isolate;
                Ok("Neighbor preview toggled")
            }
            Marquee { from, to } => {
                let map = self.doc.current();
                let area = self.region();
                self.selected_set = map
                    .objects
                    .iter()
                    .filter(|p| area.contains(p.at) && !self.work.hidden.contains(&p.id))
                    .filter(|p| {
                        let xy = super::route_screen(
                            self.preview,
                            self.camera,
                            super::play::position(map, p),
                        );
                        (0..2).all(|i| xy[i] >= from[i].min(to[i]) && xy[i] <= from[i].max(to[i]))
                    })
                    .map(|p| p.id)
                    .collect();
                self.multiple = true;
                self.selected = self.selected_set.first().copied();
                Ok("Selection complete. Move or edit components in bulk")
            }
            Move(delta) => {
                let id = self
                    .selected
                    .ok_or_else(|| invalid("Select an object first"))?;
                let targets = self.targets(id);
                self.doc.translate(&targets, delta)?;
                Ok("Selected subtree moved")
            }
            _ if self.peer.is_some() => Err(invalid("Only the shared map is editable")),
            Save { all } => {
                self.save_documents(all)?;
                Ok(if all {
                    "All scenes and project settings saved"
                } else {
                    "Saved scene"
                })
            }
            SetEntry => {
                self.levels.catalog.set_entry(self.levels.index)?;
                Ok("Startup scene set. Save or export the project to apply")
            }
            Checkpoint => {
                self.checkpoint()?;
                Ok("Local recovery point saved")
            }
            Recover => {
                self.recover()?;
                Ok("Draft restored, Original untouched until save")
            }
            Discard => {
                if self.work.recoverable {
                    let locked = self.lock_draft()?;
                    Self::read_draft(&locked)?;
                    fs::remove_file(self.draft_path())?;
                    self.work.observed = None;
                    self.work.recoverable = false;
                } else {
                    self.clear_owned()?
                }
                Ok("Recovery point discarded")
            }
        }
    }
}
