use super::*;
use std::cmp::Reverse;

pub(super) fn size(bytes: u64) -> String {
    if bytes >= 1 << 30 {
        format!("{:.2} GiB", bytes as f64 / (1u64 << 30) as f64)
    } else if bytes >= 1 << 20 {
        format!("{:.1} MiB", bytes as f64 / (1u64 << 20) as f64)
    } else if bytes >= 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.)
    } else {
        format!("{bytes} B")
    }
}
fn path_title(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}
const FILTERS: [&str; 7] = [
    "documents",
    "all",
    "broken",
    "roots",
    "largest",
    "popular",
    "collection",
];
impl Session {
    pub(super) fn scan(&mut self, full: bool) -> Result<()> {
        let Some(root) = self.work.root.clone() else {
            return Ok(());
        };
        if self.work.worker.is_some() {
            return Ok(());
        }
        let prior = if full {
            None
        } else {
            self.work.catalog.clone()
        };
        let load = move || catalog::Index::scan(&root, prior.as_deref());
        if self.work.interactive {
            let (tx, rx) = mpsc::channel();
            std::thread::Builder::new()
                .name("atelier-assets".into())
                .spawn(move || {
                    let _ = tx.send(load());
                })
                .map_err(err)?;
            self.work.worker = Some(rx);
        } else {
            self.work.catalog = Some(Arc::new(load()?));
        }
        Ok(())
    }
    pub(in super::super) fn poll_catalog(&mut self) -> Result<bool> {
        let Some(rx) = &self.work.worker else {
            return Ok(false);
        };
        let result = match rx.try_recv() {
            Ok(v) => v,
            Err(mpsc::TryRecvError::Empty) => return Ok(false),
            Err(_) => Err("Project indexing stopped".into()),
        };
        self.work.worker = None;
        self.work.catalog = Some(Arc::new(result?));
        if self.work.tab == Some(Tab::Assets) {
            self.relist()?;
            return Ok(true);
        }
        Ok(false)
    }
    pub(in super::super) fn choose_folder(&mut self, file: &Path) -> Result<()> {
        if !file.is_dir() {
            return Err("Choose a project directory".into());
        }
        self.work.worker = None;
        self.work.catalog = None;
        self.work.checked.clear();
        self.work.asset_marks.clear();
        self.work.root = Some(file.into());
        self.work.maintenance = Default::default();
        self.begin_work(Tab::Assets as usize)
    }
    pub(super) fn asset_rows(&self) -> Vec<Row> {
        let w = &self.work;
        let Some(index) = &w.catalog else {
            return vec![];
        };
        let trace = w
            .anchor
            .as_ref()
            .map(|(key, users)| index.trace(key, *users));
        let mut entries = index
            .entries
            .iter()
            .filter(|(name, v)| {
                if let Some(map) = &trace {
                    return map.contains_key(*name);
                }
                match w.facet {
                    0 => {
                        v.manifest()
                            || matches!(
                                v.kind.as_str(),
                                "xrwater" | "xrfxtype" | "aseprite" | "psd" | "psb" | "ase"
                            )
                    }
                    2 => v.problem.is_some(),
                    3 => v.users.is_empty() && !v.missing,
                    6 => w.checked.contains(*name),
                    _ => true,
                }
            })
            .collect::<Vec<_>>();
        if let Some(map) = &trace {
            entries.sort_by_key(|(k, _)| map[*k].0);
        } else if w.facet == 4 {
            entries.sort_by_key(|(_, v)| Reverse(v.bytes));
        } else if w.facet == 5 {
            entries.sort_by_key(|(_, v)| Reverse(v.users.len()));
        }
        let largest = entries
            .iter()
            .map(|(_, v)| v.bytes)
            .max()
            .unwrap_or_default();
        entries
            .into_iter()
            .map(|(key, v)| {
                let detail = match &trace {
                    Some(map) => {
                        let (n, parent) = &map[key];
                        format!("{n}   ·   {parent}  →  {key}")
                    }
                    None => key.clone(),
                };
                let tone = if v.problem.is_some() {
                    WARM
                } else if v.manifest() {
                    MINT
                } else {
                    BLUE
                };
                let count = if v.missing {
                    "×".into()
                } else {
                    format!(
                        "↑{}   ↓{}    {}",
                        v.users.len(),
                        v.dependencies.len(),
                        size(v.bytes)
                    )
                };
                Row::new(key, path_title(key), detail, count, tone).meter(v.bytes, largest)
            })
            .collect()
    }
    pub(super) fn asset_sheet(&self, s: &mut Sheet) {
        let w = &self.work;
        s.facet = if let Some((_, users)) = w.anchor {
            if users { "used-by" } else { "deps" }
        } else {
            FILTERS[w.facet]
        }
        .into();
        let key = w.key().ok();
        s.action("folder", true);
        s.action("refresh", w.worker.is_none() && w.root.is_some());
        s.action("rescan", w.worker.is_none() && w.root.is_some());
        let entry = w
            .catalog
            .as_deref()
            .and_then(|c| key.and_then(|k| c.entries.get(k)));
        s.action("impact", entry.is_some_and(|v| !v.users.is_empty()));
        s.action(
            "dependencies",
            entry.is_some_and(|v| !v.dependencies.is_empty()),
        );
        s.action(
            "open-asset",
            entry.is_some_and(|v| !v.missing && v.kind != "json")
                && key.is_some_and(|k| Mode::source(Path::new(k)).is_ok()),
        );
        if let Some(folder) = &w.copied {
            s.line("copied", path_hint(folder), MINT);
        }
        if let Some(index) = w.catalog.as_ref()
            && !w.checked.is_empty()
        {
            match index.selection(&w.checked) {
                Ok(set) => s.line(
                    "bundle",
                    format!("{}    ·    {}", set.files.len(), size(set.bytes)),
                    MINT,
                ),
                Err(e) => s.line("problem", e, WARM),
            }
        }
        if let Some(root) = &w.root {
            s.pair("root", path_hint(root));
        }
        if let Some((origin, _)) = &w.anchor {
            s.line("origin", origin, PLUM);
        }
        let Some(index) = &w.catalog else { return };
        s.pair(
            "size",
            format!(
                "{}    ·    {}",
                index.entries.len(),
                size(index.total_bytes)
            ),
        );
        s.pair(
            "cache",
            format!(
                "{}  /  {}  /  {}",
                index.refreshed, index.reused, index.skipped
            ),
        );
        let errors = index
            .entries
            .values()
            .filter(|e| e.problem.is_some())
            .count();
        s.line("issues", errors, if errors > 0 { WARM } else { MINT });
        if let (Some(name), Some(e)) = (key, entry) {
            s.title = path_title(name).into();
            s.subtitle = name.into();
            if let Some(error) = &e.problem {
                s.line("problem", error, WARM);
            }
            s.pair("format", format!("{}    ·    {}", e.kind, size(e.bytes)));
            s.line("used-by", e.users.len(), MINT);
            s.line("deps", e.dependencies.len(), BLUE);
            let neighbors = |v: &BTreeSet<String>| {
                v.iter()
                    .take(4)
                    .map(|key| (path_title(key).to_string(), Some(Link::Asset(key.clone()))))
                    .collect()
            };
            if !e.users.is_empty() || !e.dependencies.is_empty() {
                s.diagram(
                    path_title(name).to_string(),
                    neighbors(&e.users),
                    neighbors(&e.dependencies),
                );
            }
            for k in e.users.iter().take(5) {
                s.reference("parent", k, BLUE, Link::Asset(k.clone()));
            }
            for k in e.dependencies.iter().take(5) {
                s.reference("child", k, PLUM, Link::Asset(k.clone()));
            }
        }
    }
    pub(super) fn manage_assets(&mut self, op: &str) -> Result<()> {
        let w = &mut self.work;
        match op {
            "work-facet" => {
                if w.anchor.take().is_none() {
                    w.facet = (w.facet + 1) % FILTERS.len();
                }
                w.page = 0;
                w.rows.clear();
                w.focus = None;
            }
            "work-impact" | "work-dependencies" => {
                w.anchor = Some((w.key()?.to_owned(), op == "work-impact"));
                w.query.clear();
                w.page = 0;
                w.focus = None;
            }
            "work-refresh" | "work-rescan" => self.scan(op == "work-rescan")?,
            "work-open-asset" => {
                let index = w.catalog.as_ref().ok_or("Choose a project")?;
                let file = index.file(w.key()?)?;
                self.open(&file)?;
                self.close_work()?;
            }
            _ => return Err("Unknown project command".into()),
        }
        Ok(())
    }
}
