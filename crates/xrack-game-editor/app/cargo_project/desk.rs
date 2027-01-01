//! A dependency can advertise an editor panel without registering a game
//! module. Only a live host can confirm registration.
use super::{Project, inspect, invalid, search};
use cargo_ui::{CargoDesk, CargoPackage};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
    sync::mpsc,
};
use xrack_interpreter::{Program, ValueType};
use xrack_runtime::{ComponentExt, DynamicChildren, LocaleContext, SceneScope, Value};

#[derive(Clone)]
struct Item {
    name: String,
    version: String,
    alias: String,
    module: String,
    registered: bool,
    description: String,
    panel: Option<PathBuf>,
    assets: Vec<PathBuf>,
}
fn registry(text: &str) -> Vec<Item> {
    text.lines()
        .filter_map(|line| {
            let (name, tail) = line.split_once(" = \"")?;
            let (version, description) = tail.split_once('"')?;
            if !super::valid_name(name) || version.is_empty() {
                return None;
            }
            Some(Item {
                name: name.into(),
                alias: name.into(),
                module: String::new(),
                version: version.into(),
                registered: false,
                description: description.trim().trim_start_matches('#').trim().to_owned(),
                panel: None,
                assets: vec![],
            })
        })
        .take(30)
        .collect()
}
fn installed(project: &Project) -> io::Result<Output> {
    let build = project.resolve()?;
    let catalog = (|| {
        let exe = build.compile(true, false, None)?;
        let doc = xrack_game_editor::ProjectDocument::load(&build.content, None)?;
        crate::connected::cargo_probe(&doc, &exe, 0, false)
    })();
    // Keep the Cargo dependency list available even when the Rust program
    // fails to compile. An unverified host must never claim an active module.
    let items = build
        .extensions
        .into_iter()
        .map(|p| {
            let registered = catalog
                .as_ref()
                .is_ok_and(|c| c.modules.iter().any(|m| Some(&m.id) == p.id.as_ref()));
            Item {
                name: p.name,
                alias: p.alias,
                version: p.version,
                registered,
                module: p.id.unwrap_or_default(),
                description: format!("{}  ·  {}", p.description, p.license),
                panel: p.panel,
                assets: p.assets,
            }
        })
        .collect();
    Ok(Output::List(items, false, catalog.err()))
}

struct Panel {
    slot: Rc<DynamicChildren>,
    id: i64,
    _scope: SceneScope,
}
impl Drop for Panel {
    fn drop(&mut self) {
        self.slot.remove(self.id);
    }
}
fn mount(
    ui: &mut CargoDesk,
    locale: &LocaleContext,
    refresh: Rc<Cell<bool>>,
    row: &Item,
    path: &Path,
) -> io::Result<Panel> {
    let data = xrack_game::project::read_file(path, 256 * 1024)?;
    let source = std::str::from_utf8(&data).map_err(io::Error::other)?;
    let file = path
        .to_str()
        .ok_or_else(|| invalid("Expected a Unicode panel path"))?;
    let doc = xrack_compiler::parse_document(source, file, Some(&[])).map_err(io::Error::other)?;
    if !doc
        .components
        .iter()
        .any(|c| c.name == "PluginPanel" && c.exported && c.base != "Window" && c.base != "Object")
    {
        return Err(invalid("Expected an embeddable PluginPanel component"));
    }
    let (module, catalog) = xrack_compiler::prepare_runtime_module(&doc, file, Some(&row.assets))
        .map_err(io::Error::other)?;
    let (program, _) =
        Program::from_module_with_declared_resources(&module, file, catalog, Some(&row.assets))
            .map_err(io::Error::other)?;
    let instance = program.create("PluginPanel").map_err(io::Error::other)?;
    instance.set_locale_context(locale.clone());
    for (name, kind, value) in [
        ("active", ValueType::Bool, Value::Bool(row.registered)),
        (
            "module-id",
            ValueType::String,
            Value::String(row.module.clone()),
        ),
        (
            "version",
            ValueType::String,
            Value::String(row.version.clone()),
        ),
    ] {
        if !instance
            .properties()
            .any(|(key, ty, write)| key == name && ty == kind && write)
        {
            return Err(invalid(format!(
                "Expected a writable {name} input of type {kind:?}"
            )));
        }
        instance.set(name, value).map_err(io::Error::other)?;
    }
    let mut scope = SceneScope::new();
    if let Some((_, signature)) = instance.signals().find(|(name, _)| *name == "refresh") {
        if !signature.is_empty() {
            return Err(invalid("PluginPanel.refresh takes no arguments"));
        }
        scope.keep(
            instance
                .connect("refresh", move |_| refresh.set(true))
                .map_err(io::Error::other)?,
        );
    }
    let slot = ui
        .dynamic_container("cargo-panel")
        .ok_or_else(|| invalid("Missing plugin panel slot"))?;
    let handle = instance.as_weak();
    let id = slot.mount(instance, handle);
    Ok(Panel {
        slot,
        id,
        _scope: scope,
    })
}

enum Output {
    List(Vec<Item>, bool, Option<io::Error>),
    Checked,
    Opened,
}
struct Desk {
    project: Project,
    locale: LocaleContext,
    rows: Vec<Item>,
    keys: BTreeMap<String, i64>,
    panel: Option<Panel>,
    refresh: Rc<Cell<bool>>,
    task: Option<mpsc::Receiver<io::Result<Output>>>,
}

impl Desk {
    fn select(&mut self, ui: &mut CargoDesk, key: &str) -> io::Result<()> {
        let item = self.rows.iter().find(|e| e.alias == key);
        ui.set_selected(key.to_owned());
        ui.set_summary(item.map_or_else(String::new, |v| v.description.clone()));
        ui.set_version(item.map_or_else(String::new, |v| v.version.clone()));
        ui.set_module(item.is_some_and(|i| !i.module.is_empty()));
        ui.set_installed(item.is_some() && !ui.get_results());
        ui.set_registered(item.is_some_and(|v| v.registered));
        self.panel.take();
        ui.set_has_panel(false);
        if let Some(item) = item
            && let Some(path) = item.panel.as_deref()
        {
            self.panel = Some(mount(ui, &self.locale, self.refresh.clone(), item, path)?);
            ui.set_has_panel(true);
        }
        Ok(())
    }
    fn publish(&mut self, ui: &mut CargoDesk, output: Output) -> io::Result<()> {
        ui.set_failed(false);
        ui.set_status(String::new());
        match output {
            Output::Opened => ui.set_feedback(1),
            Output::Checked => ui.set_feedback(2),
            Output::List(rows, results, diagnostic) => {
                if let Some(e) = diagnostic {
                    fail(ui, e);
                }
                ui.set_feedback(0);
                self.rows = rows;
                ui.set_results(results);
                let old = ui.get_selected();
                let selected = self
                    .rows
                    .iter()
                    .find(|e| e.alias == old)
                    .or_else(|| self.rows.first())
                    .map(|e| e.alias.clone())
                    .unwrap_or_default();
                let entries = self
                    .rows
                    .iter()
                    .map(|e| {
                        let next = self.keys.len() as i64 + 1;
                        CargoPackage {
                            key: *self.keys.entry(e.alias.clone()).or_insert(next),
                            name: e.alias.clone(),
                            release: e.version.clone(),
                            active: e.registered,
                            extension: e.panel.is_some(),
                            detail: if results || e.module.is_empty() {
                                e.description.clone()
                            } else {
                                e.module.clone()
                            },
                        }
                    })
                    .collect::<Vec<_>>();
                ui.set_entries(entries);
                self.select(ui, &selected)?;
            }
        }
        Ok(())
    }
    fn request(&mut self, ui: &mut CargoDesk, verb: &str, value: &str) -> io::Result<()> {
        if self.task.is_some() {
            return Ok(());
        }
        if verb == "locale" {
            self.locale.set_locale(value).map_err(io::Error::other)?;
            return Ok(());
        }
        if verb == "trust" {
            self.project.trust = true;
            ui.set_trusted(true);
        }
        self.project.trusted()?;
        if verb == "select" {
            return self.select(ui, value);
        }
        let mut param = value.to_owned();
        if matches!(verb, "add" | "remove" | "update") {
            let item = self
                .rows
                .iter()
                .find(|i| i.alias == value && ui.get_selected() == value)
                .ok_or_else(|| invalid("Reselect a package"))?;
            if ui.get_results() != (verb == "add") {
                return Err(invalid("Invalid package action"));
            }
            param = if verb == "add" {
                format!("{}@{}", item.name, item.version)
            } else if verb == "remove" {
                item.alias.clone()
            } else {
                format!("{}@{}", item.name, item.version)
            };
        }
        let project = self.project.clone();
        let action = verb.to_owned();
        let (tx, rx) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("studio-plugin-command".into())
            .spawn(move || {
                let result = execute(&project, &action, &param);
                let _ = tx.send(result);
            })?;
        self.task = Some(rx);
        ui.set_busy(true);
        ui.set_failed(false);
        Ok(())
    }
    fn poll(&mut self, ui: &mut CargoDesk) -> io::Result<()> {
        let Some(rx) = &self.task else {
            if self.refresh.replace(false) {
                self.request(ui, "refresh", "")?;
            }
            return Ok(());
        };
        let result = match rx.try_recv() {
            Ok(v) => v,
            Err(mpsc::TryRecvError::Empty) => return Ok(()),
            Err(_) => Err(invalid("Cargo task interrupted")),
        };
        self.task = None;
        ui.set_busy(false);
        self.publish(ui, result?)
    }
}
fn execute(project: &Project, verb: &str, value: &str) -> io::Result<Output> {
    match verb {
        "trust" | "refresh" => {}
        "search" if !project.offline => {
            return Ok(Output::List(registry(&search(value, 24)?), true, None));
        }
        "check" => {
            project.check(5, true)?;
            return Ok(Output::Checked);
        }
        "open" => {
            let mut cmd = Command::new(std::env::current_exe()?);
            cmd.args(["cargo", "open"])
                .arg(&project.path)
                .args(["--watch", "--trust"]);
            if let Some(pkg) = &project.package {
                cmd.args(["--package", pkg]);
            }
            if let Some(bin) = &project.bin {
                cmd.args(["--bin", bin]);
            }
            if project.locked {
                cmd.arg("--locked");
            }
            if project.offline {
                cmd.arg("--offline");
            }
            let mut child = cmd.spawn()?;
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            return Ok(Output::Opened);
        }
        "add" | "remove" | "update" => project.change(verb, value)?,
        _ => return Err(invalid("Unknown or disabled plugin command")),
    }
    installed(project)
}

fn fail(ui: &mut CargoDesk, error: io::Error) {
    ui.set_failed(true);
    ui.set_status(error.to_string());
}
pub(super) fn open(
    project: Project,
    language: Option<&str>,
    capture: Option<&Path>,
) -> io::Result<()> {
    let review = inspect(&project.path)?;
    let names = |key: &str| {
        review
            .get(key)
            .and_then(|v| v.as_table())
            .map(|table| table.keys().cloned().collect::<Vec<_>>().join(", "))
            .unwrap_or_default()
    };
    let package = review
        .get("package")
        .and_then(|v| v.get("name"))
        .and_then(|v| v.as_str())
        .unwrap_or("[workspace]");
    let dependencies = names("dependencies");
    let build = names("build-dependencies");
    let mut ui = CargoDesk::new();
    let locale = LocaleContext::default();
    if let Some(tag) = language
        .map(str::to_owned)
        .or(xrack_game_editor::desktop_language()?)
    {
        locale.set_locale(&tag).map_err(io::Error::other)?;
    }
    ui.set_locale_context(locale.clone());
    ui.set_project(project.manifest()?.display().to_string());
    ui.set_review(format!(
        "{package}    [dependencies] {dependencies}    [build-dependencies] {build}"
    ));
    ui.set_trusted(project.trust);
    ui.set_locked(project.locked);
    ui.set_allow_search(!project.offline);
    let mut state = Desk {
        project,
        locale,
        rows: vec![],
        keys: Default::default(),
        panel: None,
        refresh: Rc::default(),
        task: None,
    };
    if let Some(out) = capture {
        if state.project.trust {
            let output = installed(&state.project)?;
            state.publish(&mut ui, output)?;
        }
        let mut view =
            xrack_platform_winit::offscreen_view(ui, [1880, 1228], 2.).map_err(io::Error::other)?;
        let image = view.snapshot().map_err(io::Error::other)?;
        return image
            .write_png(fs::File::create_new(out)?)
            .map_err(io::Error::other);
    }
    if state.project.trust {
        state.request(&mut ui, "refresh", "")?;
    }
    let state = Rc::new(RefCell::new(state));
    let mut scope = SceneScope::new();
    let weak = ui.as_weak();
    let commands = state.clone();
    scope.keep(ui.request().connect(move |(verb, value)| {
        if let Some(mut ui) = weak.upgrade()
            && let Ok(mut desk) = commands.try_borrow_mut()
            && let Err(error) = desk.request(&mut ui, verb, value)
        {
            fail(&mut ui, error);
        }
    }));
    let weak = ui.as_weak();
    ui.on_poll(move || {
        if let Some(mut ui) = weak.upgrade()
            && let Ok(mut desk) = state.try_borrow_mut()
            && let Err(error) = desk.poll(&mut ui)
        {
            fail(&mut ui, error);
        }
    });
    xrack_platform_winit::run(ui).map_err(io::Error::other)
}
