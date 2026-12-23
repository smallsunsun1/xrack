//! A merge is only a proposal until another game process accepts the whole
//! map. Its source revision remains pinned across the asynchronous open.
use super::{ConnectedPlayer, Workspace, invalid, wire};
use std::io;
use xrack_game::{
    authoring::{OverrideKey, PrefabOverride},
    map::{EditChoice, EditConflict, MapFile, WorldMap},
};

pub(super) enum Review {
    Merge(Box<Merge>),
    Instance {
        member: u32,
        rows: Vec<PrefabOverride>,
        index: usize,
    },
}
pub(super) struct Merge {
    file: MapFile,
    base: WorldMap,
    local: WorldMap,
    disk: WorldMap,
    answers: Vec<EditChoice>,
    conflict: Option<EditConflict>,
    ready: Option<WorldMap>,
}
impl Merge {
    fn advance(&mut self) -> io::Result<()> {
        let mut choices = self.answers.iter();
        let mut next = None;
        let candidate = self.base.merge_candidate(&self.local, &self.disk, |row| {
            if let Some(answer) = choices.next() {
                return Ok(*answer);
            }
            next = Some(row);
            Err(invalid("Waiting for a field decision"))
        });
        self.ready = if next.is_none() {
            Some(candidate?)
        } else {
            None
        };
        self.conflict = next;
        Ok(())
    }
}
impl Review {
    fn show(&self, ui: &mut ConnectedPlayer) {
        ui.set_review_open(true);
        ui.set_review_instance(matches!(self, Self::Instance { .. }));
        ui.set_notice(String::new());
        ui.set_failed(false);
        let (at, heading, base, left, right, back, next) = match self {
            Self::Merge(m) => {
                let row = m.conflict.as_ref();
                ui.set_review_ready(m.ready.is_some());
                (
                    m.answers.len(),
                    row.map(|r| format!("#{}   {}", r.actor, r.path))
                        .unwrap_or_default(),
                    row.map(|r| r.base.clone()).unwrap_or_default(),
                    row.map(|r| r.local.clone()).unwrap_or_default(),
                    row.map(|r| r.remote.clone()).unwrap_or_default(),
                    !m.answers.is_empty(),
                    false,
                )
            }
            Self::Instance { rows, index, .. } => {
                ui.set_review_ready(false);
                let r = &rows[*index];
                let field = match &r.key {
                    OverrideKey::Field { component, field } => format!("{component}.{field}"),
                    OverrideKey::Component(c) => c.clone(),
                    OverrideKey::Kind => "kind".into(),
                    OverrideKey::OffsetX => "offset.x".into(),
                    OverrideKey::OffsetZ => "offset.z".into(),
                };
                (
                    *index,
                    format!(
                        "#{}   {field}     ·     {}/{}",
                        r.member,
                        index + 1,
                        rows.len()
                    ),
                    String::new(),
                    r.local.clone(),
                    r.inherited.clone(),
                    *index > 0,
                    index + 1 < rows.len(),
                )
            }
        };
        ui.set_review_at(at as i64);
        ui.set_review_path(heading);
        ui.set_review_base(base);
        ui.set_review_local(left);
        ui.set_review_disk(right);
        ui.set_review_back(back);
        ui.set_review_next(next);
    }
}
impl Workspace {
    pub(super) fn review_action(&mut self, ui: &mut ConnectedPlayer, cmd: &str) -> io::Result<()> {
        if self.review.is_none() {
            if !ui.get_cargo_project()
                || !self.panel_ready()
                || self.pending.is_some()
                || !ui.get_paused()
                || ui.get_live()
            {
                return Err(invalid("Pause and finish pending edits first"));
            }
            let local = WorldMap::from_tiled(&self.document.bytes)?;
            self.review = Some(if cmd == "review-instance" {
                let member = self
                    .outliner
                    .selected()
                    .ok_or_else(|| invalid("Select a prefab instance"))?;
                let rows = local.prefab_overrides(member)?;
                if rows.is_empty() {
                    return Err(invalid("No instance overrides"));
                }
                Review::Instance {
                    member,
                    rows,
                    index: 0,
                }
            } else {
                let book = self
                    .book
                    .as_ref()
                    .ok_or_else(|| invalid("Missing project"))?;
                let baseline = book.baseline(&self.document.level)?;
                let mut file = MapFile::new(self.document.path.clone());
                let disk = file.load(|_| Ok(()))?;
                if file.baseline() == Some(baseline) {
                    return Err(invalid("The source file has not changed"));
                }
                let mut merge = Merge {
                    file,
                    base: WorldMap::from_tiled(baseline)?,
                    disk,
                    local,
                    answers: vec![],
                    conflict: None,
                    ready: None,
                };
                merge.advance()?;
                Review::Merge(Box::new(merge))
            });
        } else if let Some(mut review) = self.review.take() {
            ui.set_review_open(false);
            if cmd == "review-cancel" {
                return Ok(());
            }
            match &mut review {
                Review::Instance {
                    rows,
                    index,
                    member,
                } => match cmd {
                    "review-back" => *index = index.saturating_sub(1),
                    "review-next" => *index = (*index + 1).min(rows.len() - 1),
                    "review-local" | "review-disk" => {
                        let op = wire::scene::Action::ResolveOverride {
                            index: *index,
                            member: *member,
                            promote: cmd == "review-local",
                        };
                        if let Some(request) = self.outliner.author(ui, op) {
                            self.commands.push_back(request);
                        }
                        return Ok(());
                    }
                    _ => {}
                },
                Review::Merge(m) => match cmd {
                    "review-back" => {
                        m.answers.pop();
                        m.advance()?;
                    }
                    "review-local" | "review-disk" if m.conflict.is_some() => {
                        m.answers.push(if cmd == "review-local" {
                            EditChoice::Local
                        } else {
                            EditChoice::Remote
                        });
                        m.advance()?;
                    }
                    "review-merge" if m.ready.is_some() => {
                        let merged = m.ready.take().ok_or_else(|| invalid("Unresolved merge"))?;
                        m.file.check_revision()?;
                        let mut doc = self.document.clone();
                        doc.bytes = if merged == m.disk {
                            m.file
                                .baseline()
                                .ok_or_else(|| invalid("Missing source"))?
                                .to_vec()
                        } else {
                            m.file.snapshot(&merged)?
                        };
                        if doc.bytes.len() > wire::MAX_SCENE {
                            return Err(invalid("Merged document is too large"));
                        }
                        let library = xrack_game_editor::game_content::Library::open(
                            doc.path
                                .parent()
                                .ok_or_else(|| invalid("No project directory"))?,
                        )?;
                        library.validate()?;
                        library.references(&merged)?;
                        self.start_switch(ui, doc)?;
                        if let Review::Merge(m) = review {
                            self.rebase = Some(m.file);
                        }
                        return Ok(());
                    }
                    _ => {}
                },
            }
            self.review = Some(review);
        }
        if let Some(review) = &self.review {
            review.show(ui);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn user_choices_can_be_revisited_and_source_is_not_written_by_review() -> io::Result<()> {
        let mut base = WorldMap::new([20, 20], [32, 32])?;
        let id = base.place("actor", [50, 60])?;
        let mut local = base.clone();
        local.set_label(id, "editor")?;
        let mut disk = base.clone();
        disk.set_label(id, "external")?;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("main.tmj");
        std::fs::write(&path, disk.to_tiled()?)?;
        let mut file = MapFile::new(path.clone());
        file.load(|_| Ok(()))?;
        let mut review = Merge {
            base,
            local,
            disk,
            file,
            conflict: None,
            ready: None,
            answers: vec![],
        };
        review.advance()?;
        assert_eq!(review.conflict.as_ref().unwrap().actor, id);
        review.answers.push(EditChoice::Local);
        review.advance()?;
        assert_eq!(review.ready.as_ref().unwrap().label(id), Some("editor"));
        review.answers.clear();
        review.advance()?;
        assert!(review.ready.is_none());
        review.answers.push(EditChoice::Remote);
        review.advance()?;
        assert_eq!(review.ready.as_ref().unwrap().label(id), Some("external"));
        review.file.check_revision()?;
        std::fs::write(path, "another revision")?;
        assert!(review.file.check_revision().is_err());
        Ok(())
    }
}
