//! Explicit Cargo workspaces only. Arbitrary connected players keep the
//! copy-only policy. No path is ever accepted from a player process.
use super::{Client, ConnectedPlayer, Document, Workspace, invalid, scene::Outliner, wire};
use std::{
    collections::BTreeMap,
    io::{self, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use xrack_game::{
    map::{MapFile, WorldMap},
    project::{self, Manifest},
};

pub(super) struct Book {
    root: PathBuf,
    pub levels: Vec<String>,
    files: BTreeMap<String, MapFile>,
    parked: BTreeMap<String, (Document, Outliner)>,
    checkpoint: Option<(u64, Instant)>,
    last: Option<u64>,
}

impl Book {
    pub fn open(root: &Path, doc: &Document) -> io::Result<Self> {
        let root = root.canonicalize()?;
        let mut book = Self {
            levels: Document::levels(&root)?,
            root,
            files: BTreeMap::new(),
            parked: BTreeMap::new(),
            checkpoint: None,
            last: None,
        };
        book.track(doc)?;
        Ok(book)
    }
    fn track(&mut self, doc: &Document) -> io::Result<()> {
        if doc.schema != 1
            || doc.workspace.is_some()
            || doc.path.parent() != Some(self.root.as_path())
        {
            return Err(invalid(
                "Only a local WorldMap project can be edited in place",
            ));
        }
        let mut file = MapFile::new(doc.path.clone());
        file.load(|_| Ok(()))?;
        if file.baseline() != Some(doc.bytes.as_slice()) {
            return Err(invalid("Scene changed while opening"));
        }
        self.files.insert(doc.level.clone(), file);
        Ok(())
    }
    fn preflight(&self, doc: &Document) -> io::Result<WorldMap> {
        let manifest = Manifest::read(&self.root)?;
        let (_, path) = manifest.level(&self.root, Some(&doc.level))?;
        let file = self
            .files
            .get(&doc.level)
            .ok_or_else(|| invalid("No local scene baseline"))?;
        if path != doc.path
            || path != file.path()
            || manifest.game != doc.game
            || manifest.workspace.is_some()
            || manifest.scene_schema.unwrap_or(1) != 1
            || manifest.requires != doc.requires
        {
            return Err(invalid(
                "Project changed. Review the manifest before saving.",
            ));
        }
        file.check_revision()?;
        let map = WorldMap::from_tiled(&doc.bytes)?;
        let library = xrack_game_editor::game_content::Library::open(&self.root)?;
        library.validate()?;
        library.references(&map)?;
        let snapshot = file.snapshot(&map)?;
        if snapshot.len() > wire::MAX_SCENE {
            return Err(invalid("Scene exceeds Studio's size limit"));
        }
        Ok(map)
    }
    fn save(&mut self, doc: &Document, active: &mut Outliner, all: bool) -> io::Result<usize> {
        let mut plan = Vec::new();
        if active.dirty() {
            plan.push((doc.level.clone(), self.preflight(doc)?));
        }
        if all {
            for (id, (other, tree)) in &self.parked {
                if tree.dirty() {
                    plan.push((id.clone(), self.preflight(other)?));
                }
            }
        }
        let count = plan.len();
        for (id, map) in plan {
            let file = self
                .files
                .get_mut(&id)
                .ok_or_else(|| invalid("No scene file"))?;
            file.save(&map)?;
            if id == doc.level {
                active.mark_saved();
                self.checkpoint = None;
                self.last = None;
            } else if let Some((_, tree)) = self.parked.get_mut(&id) {
                tree.mark_saved();
            }
        }
        Ok(count)
    }
    fn recovery_path(&self, id: &str) -> PathBuf {
        self.root.join(format!(".{id}.xrack-draft"))
    }
    pub(super) fn baseline(&self, level: &str) -> io::Result<&[u8]> {
        self.files
            .get(level)
            .and_then(MapFile::baseline)
            .ok_or_else(|| invalid("Missing recovery baseline"))
    }
    fn backup(&mut self, doc: &Document, tree: &Outliner, flush: bool) -> io::Result<()> {
        let cursor = tree.cursor();
        if !tree.dirty() {
            self.last = None;
            self.checkpoint = None;
            return Ok(());
        }
        if self.last == Some(cursor) {
            return Ok(());
        }
        let now = Instant::now();
        if self.checkpoint.is_none_or(|(point, _)| point != cursor) {
            self.checkpoint = Some((cursor, now));
        }
        if !flush
            && self
                .checkpoint
                .is_some_and(|(_, at)| now.duration_since(at) < Duration::from_secs(2))
        {
            return Ok(());
        }
        let baseline = self.baseline(&doc.level)?;
        let mut temp = tempfile::NamedTempFile::new_in(&self.root)?;
        temp.write_all(&(baseline.len() as u64).to_le_bytes())?;
        temp.write_all(baseline)?;
        temp.write_all(&doc.bytes)?;
        temp.as_file().sync_all()?;
        temp.persist(self.recovery_path(&doc.level))
            .map_err(|e| e.error)?;
        self.last = Some(cursor);
        self.checkpoint = None;
        Ok(())
    }
    fn recover(&self, doc: &Document) -> io::Result<Vec<u8>> {
        let bytes = project::read_file(&self.recovery_path(&doc.level), wire::MAX_SCENE * 2 + 8)?;
        let baseline = self.baseline(&doc.level)?;
        if bytes.get(..8) != Some(&(baseline.len() as u64).to_le_bytes()[..])
            || bytes.get(8..8 + baseline.len()) != Some(baseline)
        {
            return Err(invalid(
                "Recovery belongs to another revision. The source was left untouched.",
            ));
        }
        let draft = &bytes[8 + baseline.len()..];
        if draft.len() > wire::MAX_SCENE {
            return Err(invalid("Recovery is too large"));
        }
        WorldMap::from_tiled(draft)?;
        Ok(draft.to_vec())
    }
}
impl Workspace {
    pub(super) fn project_error(&self, ui: &mut ConnectedPlayer, error: io::Error) {
        ui.set_failed(true);
        ui.set_notice(error.to_string());
        ui.set_switching(false);
        if let Some(book) = &self.book {
            ui.set_level_index(
                book.levels
                    .iter()
                    .position(|v| v == &self.document.level)
                    .unwrap_or(0) as i64,
            );
        }
    }
    pub(super) fn save_levels(&mut self, ui: &mut ConnectedPlayer, all: bool) -> io::Result<()> {
        if !self.panel_ready() || !ui.get_paused() || ui.get_live() {
            return Err(invalid("Pause and finish scene edits before saving"));
        }
        let book = self
            .book
            .as_mut()
            .ok_or_else(|| invalid("No writable project"))?;
        let result = book.save(&self.document, &mut self.outliner, all);
        ui.set_dirty(self.outliner.dirty());
        ui.set_other_dirty(book.parked.values().any(|(_, o)| o.dirty()));
        let count = result?;
        ui.set_notice(String::new());
        ui.set_saved(String::new());
        ui.set_written(count as i64);
        ui.set_failed(false);
        Ok(())
    }
    pub(super) fn switch_level(&mut self, ui: &mut ConnectedPlayer, id: &str) -> io::Result<()> {
        if id == self.document.level {
            return Ok(());
        }
        if !self.panel_ready() || self.pending.is_some() || !ui.get_paused() || ui.get_live() {
            return Err(invalid("Finish scene edits before switching levels"));
        }
        let book = self
            .book
            .as_mut()
            .ok_or_else(|| invalid("No open Cargo project"))?;
        if !book.levels.iter().any(|v| v == id) {
            return Err(invalid("Unknown project level"));
        }
        book.backup(&self.document, &self.outliner, true)?;
        let doc = if let Some((d, _)) = book.parked.get(id) {
            d.clone()
        } else {
            let d = Document::game_level(&book.root, Some(id), &self.document.game)?;
            book.track(&d)?;
            d
        };
        self.start_switch(ui, doc)
    }
    pub(super) fn start_switch(
        &mut self,
        ui: &mut ConnectedPlayer,
        doc: Document,
    ) -> io::Result<()> {
        let exe = self.exe.clone();
        let transport = self.transport;
        let draft = doc.clone();
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("studio-level".into())
            .spawn(move || {
                let _ = tx.send(Client::connect(&draft, &exe, transport));
            })?;
        if let Some(watch) = &mut self.watch
            && watch.pending.take().is_some()
        {
            watch.seen = None;
        }
        ui.set_switching(true);
        self.changing = Some((doc, rx));
        Ok(())
    }
    pub(super) fn finish_switch(&mut self, ui: &mut ConnectedPlayer) -> io::Result<()> {
        let Some((doc, rx)) = self.changing.take() else {
            return Ok(());
        };
        let (client, reply) = match rx.try_recv() {
            Ok(v) => v?,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                self.changing = Some((doc, rx));
                return Ok(());
            }
            Err(_) => return Err(invalid("Scene startup interrupted")),
        };
        if client.catalog.is_none() {
            return Err(invalid("Missing game registry"));
        }
        let book = self
            .book
            .as_mut()
            .ok_or_else(|| invalid("No open Cargo project"))?;
        if let Some(file) = self.rebase.take() {
            if doc.level != self.document.level || file.path() != doc.path {
                return Err(invalid("Scene changed during review"));
            }
            file.check_revision()?;
            let clean = file.baseline().is_some_and(|b| b == doc.bytes);
            self.outliner.rebase(&doc.bytes, clean)?;
            book.files.insert(doc.level.clone(), file);
            book.last = None;
            book.checkpoint = None;
            self.document = doc;
            ui.set_switching(false);
            ui.set_written(0);
            ui.set_saved(String::new());
            *self.display.borrow_mut() = Default::default();
            return self.attach(ui, client, reply);
        }
        let tree = book
            .parked
            .remove(&doc.level)
            .map(|(_, t)| t)
            .unwrap_or_else(|| Outliner::new(&doc));
        let prev = std::mem::replace(&mut self.document, doc);
        let tree = std::mem::replace(&mut self.outliner, tree);
        book.parked.insert(prev.level.clone(), (prev, tree));
        book.checkpoint = None;
        book.last = None;
        ui.set_switching(false);
        ui.set_other_dirty(book.parked.values().any(|(_, o)| o.dirty()));
        ui.set_written(0);
        ui.set_saved(String::new());
        *self.display.borrow_mut() = Default::default();
        self.attach(ui, client, reply)
    }
    pub(super) fn autosave(&mut self, ui: &mut ConnectedPlayer) {
        if let Some(book) = self.book.as_mut()
            && let Err(e) = book.backup(&self.document, &self.outliner, false)
        {
            book.checkpoint = None;
            self.project_error(ui, e);
        }
    }
    pub(super) fn recover_draft(&mut self) -> io::Result<()> {
        let book = self
            .book
            .as_ref()
            .ok_or_else(|| invalid("No local project"))?;
        let bytes = book.recover(&self.document)?;
        self.outliner.record(&bytes, None)?;
        self.document.bytes = bytes;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_scenes_check_disk_revisions_before_writing_and_recover_only_the_matching_draft()
    -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        Manifest {
            version: 1,
            game: "demo".into(),
            entry: "one".into(),
            levels: vec!["one".into(), "two".into()],
            requires: vec![],
            workspace: None,
            scene_schema: None,
        }
        .write(&root)?;
        let mut map = WorldMap::new([10, 10], [32, 32])?;
        let original = map.to_tiled()?;
        for id in ["one", "two"] {
            std::fs::write(root.join(format!("{id}.tmj")), &original)?;
        }
        let mut first = Document::load(&root, None)?;
        let mut book = Book::open(&root, &first)?;
        let mut second = Document::load(&root, Some("two"))?;
        book.track(&second)?;
        let mut a = Outliner::new(&first);
        let mut b = Outliner::new(&second);
        map.place("actor", [1, 1])?;
        first.bytes = map.to_tiled()?;
        a.record(&first.bytes, None)?;
        book.backup(&first, &a, true)?;
        assert_eq!(book.recover(&first)?, first.bytes);
        map.place("actor", [2, 2])?;
        second.bytes = map.to_tiled()?;
        b.record(&second.bytes, None)?;
        std::fs::write(&second.path, b"external")?;
        book.parked.insert("two".into(), (second, b));
        assert!(book.save(&first, &mut a, true).is_err());
        assert_eq!(std::fs::read(&first.path)?, original);
        assert!(a.dirty());
        std::fs::write(root.join("two.tmj"), &original)?;
        assert_eq!(book.save(&first, &mut a, true)?, 2);
        assert!(!a.dirty());
        assert!(!book.parked["two"].1.dirty());
        assert!(book.recover(&first).is_err());
        assert_eq!(
            WorldMap::from_tiled(&Document::load(&root, Some("two"))?.bytes)?
                .objects
                .len(),
            2
        );
        Ok(())
    }
}
