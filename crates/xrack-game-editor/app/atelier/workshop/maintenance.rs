//! Staged edits stay independent from the current canvas undo history.
//! A preview contains a fixed list of files and byte-level revisions.
use super::*;
use catalog::Transaction;
use std::sync::atomic::{AtomicBool, AtomicUsize};
use std::thread::JoinHandle;

#[derive(Default)]
pub(super) struct Tasks {
    pub draft: Option<Transaction>,
    history: Option<Transaction>,
    task: Option<Active>,
}
enum Outcome {
    Preview(Transaction),
    Saved(Transaction, Result<()>, bool),
}
struct Active {
    handle: Option<JoinHandle<Result<Outcome>>>,
    done: Arc<AtomicUsize>,
    cancel: Arc<AtomicBool>,
}
impl Drop for Active {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}
impl Tasks {
    pub fn history_only(self) -> Self {
        Self {
            history: self.history,
            ..Default::default()
        }
    }
    pub fn busy(&self) -> bool {
        self.task.is_some()
    }
    pub fn stop(&self) {
        if let Some(t) = &self.task {
            t.cancel.store(true, Ordering::Relaxed);
        }
    }
    pub fn report(&self) -> serde_json::Value {
        let item = |op: &Transaction| json!({"root":op.root(),"summary":op.summary(),"applied":op.applied()});
        json!({"busy":self.busy(),"draft":self.draft.as_ref().map(item),"history":self.history.as_ref().map(item)})
    }
}

impl Session {
    pub(super) fn maintenance_rows(&self) -> Vec<Row> {
        let w = &self.work;
        let Some(idx) = &w.catalog else {
            return vec![];
        };
        idx.entries
            .iter()
            .filter(|(key, e)| match w.pane.as_str() {
                "repair" => e.missing,
                "recook" => {
                    e.kind == "xrsprite"
                        || e.users.iter().any(|k| idx.entries[k].kind == "xrsprite")
                        || w.checked.contains(*key)
                }
                "exchange" => !e.missing,
                _ => false,
            })
            .map(|(k, e)| {
                let hint = if e.missing {
                    format!("{}    ×{}", k, e.users.len())
                } else {
                    k.clone()
                };
                let note = if e.missing {
                    "×".into()
                } else {
                    format!(
                        "{}   ·  ↓{}",
                        super::assets::size(e.bytes),
                        e.dependencies.len()
                    )
                };
                Row::new(
                    k,
                    k.rsplit('/').next().unwrap_or(k),
                    hint,
                    note,
                    if e.problem.is_some() {
                        WARM
                    } else if e.manifest() {
                        MINT
                    } else {
                        BLUE
                    },
                )
            })
            .collect()
    }
    pub(super) fn maintenance_sheet(&self, s: &mut Sheet) {
        let w = &self.work;
        let jobs = &w.maintenance;
        s.title = w.root.as_deref().map(name).unwrap_or_default();
        let selected = w.current().map_or("", |r| &r.key);
        s.subtitle = selected.into();
        if let Some(t) = &jobs.task {
            s.pair("processed", t.done.load(Ordering::Relaxed));
            s.action("cancel", true);
            return;
        }
        let ready = w.worker.is_none() && w.catalog.is_some();
        let mut enabled = ready;
        match w.pane.as_str() {
            "repair" => {
                s.field = "fix-file".into();
                let map = serde_json::from_str::<BTreeMap<String, String>>(&w.code);
                s.action("auto-link", ready);
                s.action(
                    "pair-link",
                    ready && !selected.is_empty() && !w.value.is_empty(),
                );
                enabled &= map.as_ref().is_ok_and(|m| !m.is_empty());
                if let Err(e) = map {
                    s.line("problem", e, WARM);
                }
                if let Some(idx) = &w.catalog
                    && let Some(e) = idx.entries.get(selected)
                {
                    let mut candidates = idx.candidates(selected).unwrap_or_default();
                    candidates.truncate(8);
                    for next in candidates {
                        s.line("replacement", next, MINT);
                    }
                    for owner in e.users.iter().take(8) {
                        s.pair("dependent", owner);
                    }
                }
            }
            "exchange" => {
                s.field = "import-project".into();
                s.extra = "import-folder".into();
                s.action("import-target", true);
                enabled &= !w.value.is_empty() && !w.checked.is_empty();
            }
            "recook" => {
                enabled &= !w.checked.is_empty();
                if let Some(idx) = &w.catalog
                    && let Ok(projects) = idx.sprite_projects(&w.checked)
                {
                    s.pair("sprite-count", projects.len());
                }
            }
            _ => return,
        }
        let record = jobs.draft.as_ref().or(jobs.history.as_ref());
        if let Some(task) = record {
            let summary = task.summary();
            s.line(
                if jobs.draft.is_some() {
                    "planned"
                } else if task.applied() {
                    "committed"
                } else {
                    "rolled-back"
                },
                path_hint(task.root()),
                PLUM,
            );
            s.pair(
                "writes",
                format!(
                    "{}   ·   {}",
                    summary.changes(),
                    super::assets::size(summary.written_bytes)
                ),
            );
            for warning in summary.warnings.iter().take(12) {
                s.line("problem", warning, WARM);
            }
            for item in summary.files.iter().take(256) {
                let (key, color) = match item.kind {
                    catalog::WriteKind::Create => ("create-file", MINT),
                    catalog::WriteKind::Update => ("replace-file", WARM),
                    catalog::WriteKind::Reuse => ("reuse-file", BLUE),
                };
                s.line(
                    key,
                    format!("{}    ·    {}", item.key, super::assets::size(item.bytes)),
                    color,
                );
            }
            if summary.files.len() > 256 {
                s.pair("report-total", summary.files.len());
            }
        } else if let Some(idx) = &w.catalog
            && let Some(v) = idx.entries.get(selected)
        {
            for key in v.dependencies.iter().take(32) {
                s.pair("dependency", key);
            }
        }
        s.action("check-disk", enabled);
        s.action(
            "publish-disk",
            ready
                && jobs
                    .draft
                    .as_ref()
                    .is_some_and(|t| t.summary().changes() > 0),
        );
        let history = jobs.history.as_ref();
        s.action(
            if history.is_some_and(|t| !t.applied()) {
                "redo-disk"
            } else {
                "undo-disk"
            },
            ready && history.is_some() && jobs.draft.is_none(),
        );
        s.action("clear-draft", jobs.draft.is_some());
    }
    pub(super) fn maintenance_page(&mut self, name: &str) -> Result<()> {
        if !matches!(name, "exchange" | "repair" | "recook") {
            return Err("Choose a project operation".into());
        }
        self.work.reset(Some(Tab::Assets));
        self.work.pane = name.into();
        if name == "repair" {
            self.work.code = "{}".into();
            self.work.checked.clear();
        }
        if name == "exchange" {
            self.work.extra = "Imported".into();
        }
        if self.work.catalog.is_none() {
            self.scan(false)?;
        }
        self.relist()
    }
    pub(super) fn maintenance_command(&mut self, op: &str) -> Result<()> {
        let w = &mut self.work;
        if op == "work-clear-draft" {
            w.maintenance.draft = None;
            return Ok(());
        }
        let index = w
            .catalog
            .clone()
            .filter(|_| w.worker.is_none())
            .ok_or("Wait for the asset index")?;
        let marked = w.checked.clone();
        let pane = w.pane.clone();
        let path = w.value.clone();
        let prefix = w.extra.clone();
        let code = w.code.clone();
        let new_edit = op == "work-publish-disk";
        let task = match op {
            "work-auto-link" | "work-pair-link" if pane == "repair" => {
                let mut map: BTreeMap<String, String> = serde_json::from_str(&code).map_err(err)?;
                if op == "work-auto-link" {
                    let keys = if marked.is_empty() {
                        w.results.iter().map(|i| w.rows[*i].key.clone()).collect()
                    } else {
                        marked
                    };
                    for (old, next) in index.suggest(&keys)? {
                        map.entry(old).or_insert(next);
                    }
                } else {
                    map.insert(w.key()?.into(), path);
                }
                w.maintenance.draft = None;
                w.code = serde_json::to_string_pretty(&map).map_err(err)?;
                return Ok(());
            }
            "work-check-disk" => {
                w.maintenance.draft = None;
                None
            }
            "work-publish-disk" => Some(
                w.maintenance
                    .draft
                    .take()
                    .ok_or("Preview the asset changes first")?,
            ),
            "work-undo-disk" | "work-redo-disk" => {
                if w.maintenance.draft.is_some() {
                    return Err("Clear the pending preview before undo".into());
                }
                if !w
                    .maintenance
                    .history
                    .as_ref()
                    .is_some_and(|t| t.applied() == (op == "work-undo-disk"))
                {
                    return Err("No matching project history".into());
                }
                w.maintenance.history.take()
            }
            _ => return Err("Unknown project operation".into()),
        };
        let done = Arc::new(AtomicUsize::new(0));
        let count = done.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let run = move || -> Result<Outcome> {
            let progress = |n| {
                count.store(n, Ordering::Relaxed);
                if stop.load(Ordering::Relaxed) {
                    Err("Cancelled project operation".into())
                } else {
                    Ok(())
                }
            };
            if let Some(mut tx) = task {
                let outcome = if tx.applied() {
                    tx.undo(progress)
                } else {
                    tx.commit(progress)
                };
                Ok(Outcome::Saved(tx, outcome, new_edit))
            } else {
                let draft = match pane.as_str() {
                    "recook" => index.preview_reimport(&marked)?,
                    "repair" => index.preview_repair(&serde_json::from_str(&code).map_err(err)?)?,
                    "exchange" => {
                        if path.trim().is_empty() {
                            return Err("Choose an import project".into());
                        }
                        let dest = catalog::Index::scan(Path::new(&path), None)?;
                        dest.preview_import(&index, &marked, &prefix)?
                    }
                    _ => return Err("Invalid project tool".into()),
                };
                progress(draft.summary().files.len())?;
                Ok(Outcome::Preview(draft))
            }
        };
        if w.interactive {
            let h = std::thread::Builder::new()
                .name("atelier-maintenance".into())
                .spawn(run)
                .map_err(err)?;
            w.maintenance.task = Some(Active {
                handle: Some(h),
                done,
                cancel,
            });
            Ok(())
        } else {
            self.finish_assets(run()?)
        }
    }
    fn finish_assets(&mut self, out: Outcome) -> Result<()> {
        match out {
            Outcome::Preview(tx) => {
                self.work.maintenance.draft = Some(tx);
                self.work.message = "disk-ready".into();
            }
            Outcome::Saved(tx, status, new_edit) => {
                if new_edit && status.is_err() {
                    self.work.maintenance.draft = Some(tx);
                    return status;
                }
                let mut changed = false;
                if status.is_ok() {
                    self.work.message = if tx.applied() {
                        "disk-saved"
                    } else {
                        "disk-undone"
                    }
                    .into();
                    changed = self
                        .work
                        .catalog
                        .as_ref()
                        .is_some_and(|i| i.root == tx.root());
                    if self.work.pane == "repair" {
                        self.work.code = "{}".into();
                        self.work.checked.clear();
                    }
                }
                self.work.maintenance.history = Some(tx);
                status?;
                if changed {
                    self.scan(true)?;
                }
            }
        }
        Ok(())
    }
    pub(super) fn poll_assets(&mut self, ui: &mut AtelierDesk) -> Result<()> {
        let Some(t) = &mut self.work.maintenance.task else {
            return Ok(());
        };
        if !t.handle.as_ref().is_some_and(JoinHandle::is_finished) {
            return Ok(());
        }
        let result = t
            .handle
            .take()
            .ok_or("Project operation missing")?
            .join()
            .map_err(|_| "Project operation stopped".to_owned())
            .and_then(|out| out);
        let cancelled = t.cancel.load(Ordering::Relaxed);
        self.work.maintenance.task = None;
        let outcome = result.and_then(|v| self.finish_assets(v));
        self.relist()?;
        if cancelled && outcome.is_err() {
            self.work.message = "cancelled".into();
        }
        self.publish_work(ui)?;
        if cancelled { Ok(()) } else { outcome }
    }
}
