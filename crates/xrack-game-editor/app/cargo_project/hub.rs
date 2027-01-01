//! Project picker and data-only asset browser. Recent paths never grant trust.
use super::{Project, content, create, inspect, invalid, studio};
use projects_ui::{GraphLink, ProjectHub, ProjectRow};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
    sync::mpsc,
};
use studio::game_content::Library;
use xrack_game::{map::WorldMap, project::Manifest};
use xrack_runtime::{ComponentExt, LocaleContext, SceneScope};

#[derive(Clone, clap::Args)]
pub(crate) struct Hub {
    /// Initial project directory. With no argument only the picker is opened.
    path: Option<PathBuf>,
    #[arg(long, requires = "path")]
    trust: bool,
    #[arg(long)]
    source: Option<PathBuf>,
    #[arg(long)]
    offline: bool,
    #[arg(long,value_parser=["en-US","zh-CN"])]
    locale: Option<String>,
    #[arg(long)]
    snapshot: Option<PathBuf>,
    #[arg(long)]
    assets: bool,
    /// Show the reference graph for the first selected item.
    #[arg(long, requires = "trust")]
    graph: bool,
}

struct Row {
    name: String,
    path: String,
    inputs: Vec<String>,
    used_by: Vec<String>,
    entry: bool,
}
struct Catalog {
    scenes: Vec<Row>,
    assets: Vec<Row>,
}
impl Catalog {
    fn read(root: &Path) -> io::Result<Self> {
        let manifest = Manifest::read(root)?;
        let library = Library::open(root)?;
        library.validate()?;
        let mut scenes = vec![];
        let mut links = BTreeMap::<String, Vec<String>>::new();
        for level in &manifest.levels {
            let doc = studio::ProjectDocument::load(root, Some(level))?;
            let map = WorldMap::from_tiled(&doc.bytes)?;
            let keys = library.references(&map)?;
            for key in &keys {
                links.entry(key.clone()).or_default().push(level.clone());
            }
            let actors = map
                .objects
                .iter()
                .map(|p| format!("#{}   {}", p.id, map.label(p.id).unwrap_or(&p.kind)))
                .collect();
            scenes.push(Row {
                name: level.clone(),
                entry: level == &manifest.entry,
                path: format!("{level}.tmj"),
                inputs: keys.into_iter().collect(),
                used_by: actors,
            });
        }
        let assets = library
            .db
            .iter()
            .map(|(key, src)| Row {
                name: key.to_owned(),
                entry: false,
                path: src.file.display().to_string(),
                inputs: src.inputs.iter().map(|p| p.display().to_string()).collect(),
                used_by: links.remove(key).unwrap_or_default(),
            })
            .collect();
        Ok(Self { scenes, assets })
    }
}

/// Copy only regular files. Preflight the entire drop before publishing any
/// names. Keep relative sidecar names intact for multi-file imports.
fn import(root: &Path, files: &[String]) -> io::Result<()> {
    if files.is_empty() || files.len() > 128 {
        return Err(invalid("Choose between 1 and 128 files"));
    }
    let folder = root.join("assets");
    if !folder.try_exists()? {
        fs::create_dir(&folder)?;
    }
    if !folder.symlink_metadata()?.is_dir() {
        return Err(invalid("Expected a local assets directory"));
    }
    let mut library = Library::open(root)?;
    let mut names = BTreeSet::new();
    let mut plan = vec![];
    for file in files {
        let src = Path::new(file);
        let name = src
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| !s.starts_with('.'))
            .ok_or_else(|| invalid("Invalid asset filename"))?;
        let dest = folder.join(name);
        if !src.symlink_metadata()?.is_file()
            || !names.insert(name.to_lowercase())
            || dest.try_exists()?
            || library.db.source(name).is_some()
        {
            return Err(invalid(format!(
                "Cannot import {name}. Select unique regular files."
            )));
        }
        let mut temp = tempfile::NamedTempFile::new_in(&folder)?;
        io::copy(&mut fs::File::open(src)?, &mut temp)?;
        temp.as_file().sync_all()?;
        library
            .db
            .register(name, Path::new("assets").join(name), Default::default())?;
        plan.push((temp, dest));
    }
    let mut pending = Vec::new();
    for (temp, dest) in plan {
        // A persisted path becomes part of the library only after save.
        temp.persist_noclobber(&dest).map_err(|e| e.error)?;
        pending.push(tempfile::TempPath::try_from_path(dest)?);
    }
    library.save()?;
    for path in pending {
        path.keep().map_err(|e| e.error)?;
    }
    Ok(())
}

fn recent_file() -> Option<PathBuf> {
    studio::settings_directory().map(|p| p.join("cargo-projects.json"))
}
fn recents() -> Vec<String> {
    recent_file()
        .and_then(|path| xrack_game::project::read_file(&path, 128 * 1024).ok())
        .and_then(|bytes| serde_json::from_slice::<Vec<String>>(&bytes).ok())
        .unwrap_or_default()
        .into_iter()
        .take(12)
        .collect()
}
fn remember(path: &Path) -> io::Result<()> {
    let Some(file) = recent_file() else {
        return Ok(());
    };
    let Some(dir) = file.parent() else {
        return Ok(());
    };
    fs::create_dir_all(dir)?;
    let current = path.display().to_string();
    let mut paths = recents();
    paths.retain(|s| s != &current);
    paths.insert(0, current);
    paths.truncate(12);
    let mut stage = tempfile::NamedTempFile::new_in(dir)?;
    stage.write_all(&serde_json::to_vec(&paths)?)?;
    stage.persist(&file).map_err(|e| e.error)?;
    Ok(())
}

enum ResultView {
    Library(Catalog),
    Checked,
}
struct State {
    options: Hub,
    project: Option<Project>,
    catalog: Option<Catalog>,
    pending: Option<mpsc::Receiver<io::Result<ResultView>>>,
    locale: LocaleContext,
}
impl State {
    fn select(&mut self, ui: &mut ProjectHub, path: &Path) -> io::Result<()> {
        let m = inspect(path)?;
        let dir = super::manifest(path)?
            .parent()
            .ok_or_else(|| invalid("Missing project folder"))?
            .to_owned();
        let name = m
            .get("package")
            .and_then(|p| p.get("name"))
            .and_then(|n| n.as_str())
            .unwrap_or("[workspace]");
        ui.set_package_name(name.to_owned());
        ui.set_location(dir.display().to_string());
        ui.set_review(
            ["dependencies", "build-dependencies"]
                .iter()
                .filter_map(|k| {
                    let entries = m
                        .get(*k)?
                        .as_table()?
                        .keys()
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", ");
                    Some(format!("[{k}]   {entries}"))
                })
                .collect::<Vec<_>>()
                .join("\n"),
        );
        ui.set_trusted(false);
        ui.set_graph(false);
        ui.set_query(String::new());
        ui.set_selected(0);
        self.catalog = None;
        self.project = Some(Project {
            path: dir,
            package: None,
            bin: None,
            trust: false,
            locked: false,
            offline: self.options.offline,
        });
        Ok(())
    }
    fn rows(&self, ui: &ProjectHub) -> &[Row] {
        match self.catalog.as_ref() {
            Some(c) if ui.get_assets() => &c.assets,
            Some(c) => &c.scenes,
            None => &[],
        }
    }
    fn display(&self, ui: &mut ProjectHub, selected: i64) {
        let query = ui.get_query().to_lowercase();
        let rows = self.rows(ui);
        let mut chosen = None;
        let shown = rows
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                r.name.to_lowercase().contains(&query) || r.path.to_lowercase().contains(&query)
            })
            .map(|(idx, r)| {
                let key = idx as i64 + 1;
                if chosen.is_none() || selected == key {
                    chosen = Some((r, key));
                }
                ProjectRow {
                    key,
                    label: r.name.clone(),
                    detail: r.path.clone(),
                    entry: r.entry,
                }
            })
            .collect::<Vec<_>>();
        ui.set_rows(shown);
        ui.set_selected(chosen.map_or(0, |(_, k)| k));
        ui.set_heading(chosen.map(|(r, _)| r.name.clone()).unwrap_or_default());
        ui.set_path(chosen.map(|(r, _)| r.path.clone()).unwrap_or_default());
        let details = |list: &[String]| {
            if list.is_empty() {
                "—".to_owned()
            } else {
                list.join("\n")
            }
        };
        ui.set_inputs(chosen.map(|(r, _)| details(&r.inputs)).unwrap_or_default());
        ui.set_uses(chosen.map(|(r, _)| details(&r.used_by)).unwrap_or_default());
    }
    fn graph(&self, ui: &mut ProjectHub, page: usize) -> io::Result<()> {
        const PAGE: usize = 6;
        let catalog = self
            .catalog
            .as_ref()
            .ok_or_else(|| invalid("Open a project first"))?;
        let row = self
            .rows(ui)
            .get(ui.get_selected().saturating_sub(1) as usize)
            .ok_or_else(|| invalid("Choose a scene or asset"))?;
        let links = if ui.get_assets() {
            &catalog.scenes
        } else {
            &catalog.assets
        };
        let pages = row
            .used_by
            .len()
            .max(row.inputs.len())
            .div_ceil(PAGE)
            .max(1);
        let page = page.min(pages - 1);
        let nodes = |list: &[String], navigable: bool| {
            list.iter()
                .enumerate()
                .skip(page * PAGE)
                .take(PAGE)
                .map(|(i, value)| {
                    let link = navigable
                        .then(|| links.iter().enumerate().find(|(_, r)| &r.name == value))
                        .flatten();
                    let (key, detail) = match link {
                        Some((idx, linked)) => (idx as i64 + 1, linked.path.clone()),
                        None => (
                            -(i as i64) - 1,
                            if ui.get_assets() {
                                std::path::Path::new(value)
                                    .extension()
                                    .and_then(|e| e.to_str())
                                    .unwrap_or("")
                                    .to_uppercase()
                            } else {
                                row.path.clone()
                            },
                        ),
                    };
                    GraphLink {
                        key,
                        label: value.clone(),
                        detail,
                        clickable: link.is_some(),
                    }
                })
                .collect::<Vec<_>>()
        };
        let upstream = nodes(&row.used_by, ui.get_assets());
        let downstream = nodes(&row.inputs, !ui.get_assets());
        ui.set_upstream(upstream);
        ui.set_downstream(downstream);
        ui.set_graph_page(page as i64);
        ui.set_graph_pages(pages as i64);
        ui.set_upstream_count(row.used_by.len() as i64);
        ui.set_downstream_count(row.inputs.len() as i64);
        ui.set_graph(true);
        Ok(())
    }
    fn request(
        &mut self,
        ui: &mut ProjectHub,
        cmd: &str,
        value: &str,
        paths: Vec<String>,
    ) -> io::Result<()> {
        if self.pending.is_some() {
            return Ok(());
        }
        ui.set_notice(String::new());
        ui.set_failed(false);
        match cmd {
            "locale" => {
                self.locale.set_locale(value).map_err(io::Error::other)?;
                return studio::remember_desktop_language(value);
            }
            "browse" => return self.select(ui, Path::new(value)),
            "create" => {
                let name = ui.get_name();
                let path = Path::new(value).join(&name);
                let source = self
                    .options
                    .source
                    .clone()
                    .or_else(|| std::env::var_os("XRACK_CARGO_SOURCE").map(PathBuf::from));
                create(&path, &name, source.as_deref())?;
                return self.select(ui, &path);
            }
            _ => {}
        }
        let mut project = self
            .project
            .clone()
            .ok_or_else(|| invalid("Choose a Cargo game"))?;
        if cmd == "trust" {
            project.trust = true;
        }
        project.trusted()?;
        match cmd {
            "graph" => return self.graph(ui, 0),
            "graph-close" => {
                ui.set_graph(false);
                return Ok(());
            }
            "graph-next" | "graph-prev" if ui.get_graph() => {
                let page = ui.get_graph_page() as usize;
                return self.graph(
                    ui,
                    if cmd == "graph-next" {
                        page + 1
                    } else {
                        page.saturating_sub(1)
                    },
                );
            }
            "graph-follow" if ui.get_graph() => {
                let key = value
                    .parse::<i64>()
                    .map_err(|_| invalid("Invalid graph link"))?;
                if key <= 0 {
                    return Err(invalid("Invalid graph target"));
                }
                let assets = !ui.get_assets();
                ui.set_assets(assets);
                ui.set_query(String::new());
                self.display(ui, key);
                return self.graph(ui, 0);
            }
            "assets" | "scenes" => {
                ui.set_assets(cmd == "assets");
                ui.set_query(String::new());
                self.display(ui, 0);
                return Ok(());
            }
            "filter" | "pick" => {
                self.display(ui, value.parse().unwrap_or(0));
                return Ok(());
            }
            "open" | "plugins" => {
                let mut process = Command::new(std::env::current_exe()?);
                process
                    .args(["cargo", if cmd == "open" { "open" } else { "manage" }])
                    .arg(&project.path)
                    .arg("--trust");
                if project.offline {
                    process.arg("--offline");
                }
                if cmd == "open" {
                    process.arg("--watch");
                    if !ui.get_assets() && ui.get_selected() > 0 {
                        process.arg("--level").arg(ui.get_heading());
                    }
                }
                let mut child = process.spawn()?;
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
                return Ok(());
            }
            _ => {}
        }
        let cmd = cmd.to_owned();
        let value = value.to_owned();
        let level = ui.get_heading();
        let (tx, rx) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("studio-library".into())
            .spawn(move || {
                let result = (|| {
                    if cmd == "check" {
                        project.check(12, true)?;
                        return Ok(ResultView::Checked);
                    }
                    let root = project.resolve()?.content;
                    match cmd.as_str() {
                        "copy" => content::create_level(&root, &value, Some(&level), false)?,
                        "import" => import(&root, &paths)?,
                        "scan" => {
                            let mut lib = Library::open(&root)?;
                            lib.scan()?;
                            lib.save()?;
                        }
                        "trust" | "refresh" => {}
                        _ => return Err(invalid("Unknown project operation")),
                    }
                    Ok(ResultView::Library(Catalog::read(&root)?))
                })();
                let _ = tx.send(result);
            })?;
        ui.set_busy(true);
        self.pending = Some(rx);
        Ok(())
    }
    fn poll(&mut self, ui: &mut ProjectHub) -> io::Result<()> {
        let Some(rx) = &self.pending else {
            return Ok(());
        };
        let result = match rx.try_recv() {
            Ok(v) => v,
            Err(mpsc::TryRecvError::Empty) => return Ok(()),
            Err(_) => Err(invalid("Project job interrupted")),
        };
        self.pending = None;
        ui.set_busy(false);
        match result? {
            ResultView::Checked => {
                ui.set_notice("GPU preview and checkpoint transfer passed".into())
            }
            ResultView::Library(catalog) => {
                let project = self
                    .project
                    .as_mut()
                    .ok_or_else(|| invalid("Missing project"))?;
                project.trust = true;
                ui.set_trusted(true);
                let history = remember(&project.path);
                ui.set_recent(recents());
                self.catalog = Some(catalog);
                let selected = ui.get_selected();
                self.display(ui, selected);
                if self.options.graph && ui.get_selected() > 0 {
                    self.options.graph = false;
                    self.graph(ui, 0)?;
                }
                history?;
            }
        }
        Ok(())
    }
}
fn report(ui: &mut ProjectHub, result: io::Result<()>) {
    if let Err(e) = result {
        ui.set_failed(true);
        ui.set_notice(e.to_string());
    }
}
impl Hub {
    pub(super) fn review(path: &Path) -> io::Result<()> {
        Self {
            path: Some(path.to_owned()),
            trust: false,
            offline: false,
            assets: false,
            graph: false,
            locale: None,
            source: None,
            snapshot: None,
        }
        .run()
    }

    pub(super) fn run(&self) -> io::Result<()> {
        let mut ui = ProjectHub::new();
        let locale = LocaleContext::default();
        if let Some(lang) = self.locale.clone().or(studio::desktop_language()?) {
            locale.set_locale(&lang).map_err(io::Error::other)?;
        }
        ui.set_locale_context(locale.clone());
        ui.set_recent(recents());
        ui.set_assets(self.assets);
        let mut state = State {
            options: self.clone(),
            locale,
            project: None,
            catalog: None,
            pending: None,
        };
        if let Some(path) = &self.path {
            state.select(&mut ui, path)?;
            if self.trust && self.snapshot.is_some() {
                let project = state
                    .project
                    .as_mut()
                    .ok_or_else(|| invalid("Choose a project"))?;
                project.trust = true;
                state.catalog = Some(Catalog::read(&project.resolve()?.content)?);
                ui.set_trusted(true);
                state.display(&mut ui, 0);
                if self.graph {
                    state.graph(&mut ui, 0)?;
                }
            } else if self.trust {
                state.request(&mut ui, "trust", "", vec![])?;
            }
        }
        if let Some(path) = &self.snapshot {
            let mut view = xrack_platform_winit::offscreen_view(ui, [2240, 1388], 2.)
                .map_err(io::Error::other)?;
            return view
                .snapshot()
                .map_err(io::Error::other)?
                .write_png(fs::File::create_new(path)?)
                .map_err(io::Error::other);
        }
        let state = Rc::new(RefCell::new(state));
        let mut scope = SceneScope::new();
        let weak = ui.as_weak();
        let actions = state.clone();
        scope.keep(ui.request().connect(move |(cmd, value)| {
            if let Some(mut ui) = weak.upgrade()
                && let Ok(mut state) = actions.try_borrow_mut()
            {
                let result = state.request(&mut ui, cmd, value, vec![]);
                report(&mut ui, result);
            }
        }));
        let weak = ui.as_weak();
        let dropped = state.clone();
        scope.keep(ui.dropped().connect(move |paths| {
            if let Some(mut ui) = weak.upgrade()
                && let Ok(mut state) = dropped.try_borrow_mut()
            {
                let result = state.request(&mut ui, "import", "", paths.clone());
                report(&mut ui, result);
            }
        }));
        let weak = ui.as_weak();
        ui.on_poll(move || {
            if let Some(mut ui) = weak.upgrade()
                && let Ok(mut state) = state.try_borrow_mut()
            {
                let result = state.poll(&mut ui);
                report(&mut ui, result);
            }
        });
        xrack_platform_winit::run(ui).map_err(io::Error::other)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn imports_keep_existing_assets_and_trust_does_not_follow_selection() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let a = temp.path().join("first");
        let b = temp.path().join("second");
        create(&a, "first", None)?;
        create(&b, "second", None)?;
        let src = temp.path().join("example.obj");
        fs::write(&src, "first")?;
        let files = vec![src.display().to_string()];
        let world = a.join("world");
        import(&world, &files)?;
        fs::write(&src, "second")?;
        assert!(import(&world, &files).is_err());
        assert_eq!(fs::read(world.join("assets/example.obj"))?, b"first");
        let mut state = State {
            options: Hub {
                path: None,
                source: None,
                trust: false,
                offline: true,
                locale: None,
                snapshot: None,
                assets: false,
                graph: false,
            },
            locale: Default::default(),
            project: None,
            catalog: None,
            pending: None,
        };
        let mut ui = ProjectHub::new();
        state.select(&mut ui, &a)?;
        state.project.as_mut().unwrap().trust = true;
        state.catalog = Some(Catalog::read(&world)?);
        assert_eq!(state.catalog.as_ref().unwrap().assets.len(), 1);
        state.select(&mut ui, &b)?;
        assert!(state.catalog.is_none() && !ui.get_trusted());
        assert!(state.request(&mut ui, "open", "", vec![]).is_err());
        Ok(())
    }
}
