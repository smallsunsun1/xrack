//! Workspace-local contributions. A manifest may bind existing host commands
//! and offer XRack source for review. It cannot load a dynamic library.
use super::{Editor, Studio, Tools, arguments, inputs, invalid};
use crate::studio_ui::Entry;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, Read},
    path::Path,
};

const LIMIT: usize = 48 * 1024;
const HISTORY: usize = 4;
pub const EXTENSION_API: u16 = 1;
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Requirement {
    pub min: [u16; 3],
    pub before: [u16; 3],
}
fn legacy_api() -> u16 {
    1
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Package {
    pub format: u8,
    pub id: String,
    pub title: String,
    pub version: [u16; 3],
    #[serde(default = "legacy_api")]
    pub api: u16,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub requires: BTreeMap<String, Requirement>,
    pub entries: Vec<Contribution>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Contribution {
    Tool {
        title: String,
        host: String,
        command: String,
        #[serde(default)]
        values: BTreeMap<String, i32>,
    },
    Blueprint {
        title: String,
        source: String,
    },
}
impl Contribution {
    fn title(&self) -> &str {
        match self {
            Self::Tool { title, .. } | Self::Blueprint { title, .. } => title,
        }
    }
}
impl Package {
    fn description(&self) -> String {
        let [a, b, c] = self.version;
        format!("{}   v{a}.{b}.{c}", self.title)
    }
    pub fn read(path: &Path) -> io::Result<Self> {
        let f = std::fs::File::open(path)?;
        if !f.metadata()?.is_file() {
            return Err(invalid("Select a local extension manifest"));
        }
        let mut data = Vec::new();
        f.take((LIMIT + 1) as u64).read_to_end(&mut data)?;
        if data.len() > LIMIT {
            return Err(invalid("Package cannot exceed 48 KiB"));
        }
        Ok(serde_json::from_slice(&data)?)
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Installed {
    active: Package,
    enabled: bool,
    previous: Vec<Package>,
}
fn order(installed: &BTreeMap<String, Installed>) -> io::Result<Vec<String>> {
    let mut pending = BTreeMap::new();
    for (key, pkg) in installed {
        let p = &pkg.active;
        if !pkg.enabled {
            continue;
        }
        if key != &p.id || p.api != EXTENSION_API || p.requires.len() > 16 {
            return Err(invalid(&format!(
                "Incompatible API or dependencies for {key}"
            )));
        }
        let mut needs = BTreeSet::new();
        for (name, r) in &p.requires {
            let Some(dep) = installed.get(name).filter(|d| d.enabled) else {
                return Err(invalid(&format!(
                    "{key} requires an enabled installation of {name}"
                )));
            };
            if dep.active.version < r.min || dep.active.version >= r.before {
                return Err(invalid(&format!(
                    "{key} Requires {name} version from {:?} to {:?} (exclusive)",
                    r.min, r.before
                )));
            }
            needs.insert(name.as_str());
        }
        pending.insert(key.as_str(), needs);
    }
    let mut result = vec![];
    while !pending.is_empty() {
        let Some((&key, _)) = pending.iter().find(|(_, r)| r.is_empty()) else {
            return Err(invalid(&format!(
                "Cyclic extension dependency  {}",
                pending.keys().copied().collect::<Vec<_>>().join(" → ")
            )));
        };
        pending.remove(key);
        result.push(key.to_owned());
        for r in pending.values_mut() {
            r.remove(key);
        }
    }
    Ok(result)
}

/// Inspect an extension against the active project's actual host commands,
/// dependency versions and XRack compiler. Never execute its contributions.
pub fn inspect_extension(root: &Path, path: &Path) -> io::Result<String> {
    inspect_extension_with_profile(root, path, crate::GameProfile::new()?)
}
pub fn inspect_extension_with_profile(
    root: &Path,
    path: &Path,
    profile: crate::GameProfile,
) -> io::Result<String> {
    let mut editor = Editor::project_levels(root, profile, false)?;
    let mut ui = Studio::new();
    editor.read_layout(&mut ui);
    let p = Package::read(path)?;
    let plan = editor.plan_install(&p)?;
    Ok(format!(
        "{}  ·  API {}  ·  {}",
        p.description(),
        EXTENSION_API,
        plan.join(" → ")
    ))
}

pub fn extension_catalog() -> io::Result<String> {
    use super::EditorPlugin;
    let host = super::Align;
    let commands=host.commands().iter().map(|cmd|{
        let params=inputs(&host,cmd).into_iter().map(|a|{
            let p=a.input;
            serde_json::json!({"key":a.key,"label":p.label,"min":p.min,"max":p.max,"default":p.initial})
        }).collect::<Vec<_>>();
        serde_json::json!({"key":cmd.key,"title":cmd.title,"parameters":params})
    }).collect::<Vec<_>>();
    Ok(serde_json::to_string_pretty(
        &serde_json::json!({"format":1,"api":EXTENSION_API,
        "hosts":[{"id":host.id(),"commands":commands}],"contributions":["tool","blueprint"],"max_bytes":LIMIT}),
    )?)
}

#[derive(Default)]
pub(crate) struct Manager {
    selection: String,
    pending: Option<Package>,
    removing: bool,
}
impl Editor {
    fn find_command(
        &self,
        host: &str,
        key: &str,
        values: &BTreeMap<String, i32>,
    ) -> io::Result<(usize, Tools)> {
        let (owner, p) = self
            .plugins
            .iter()
            .enumerate()
            .find(|(_, p)| p.id() == host)
            .ok_or_else(|| invalid("Required host extension not registered"))?;
        let (slot, cmd) = p
            .commands()
            .iter()
            .enumerate()
            .find(|(_, c)| c.key == key)
            .ok_or_else(|| invalid("Host command not found"))?;
        let params = inputs(p.as_ref(), cmd);
        if values
            .keys()
            .any(|k| !params.iter().any(|arg| arg.key == k))
        {
            return Err(invalid("Unknown command parameter in package"));
        }
        let values = arguments(p.as_ref(), cmd, values)?;
        Ok((
            owner,
            Tools {
                command: slot,
                values,
                ..Default::default()
            },
        ))
    }
    fn plan_install(&self, p: &Package) -> io::Result<Vec<String>> {
        self.validate_package(p)?;
        let mut next = self.prefs.packages.clone();
        if next
            .get(&p.id)
            .is_some_and(|old| old.active.version >= p.version)
        {
            return Err(invalid(
                "Install a newer version, use rollback to downgrade",
            ));
        }
        next.insert(
            p.id.clone(),
            Installed {
                active: p.clone(),
                enabled: true,
                previous: vec![],
            },
        );
        order(&next)
    }
    fn validate_package(&self, package: &Package) -> io::Result<()> {
        if package.api != EXTENSION_API {
            return Err(invalid(&format!(
                "Extension requires API {}. Current API version is {}.",
                package.api, EXTENSION_API
            )));
        }
        if package.requires.len() > 16
            || package.requires.iter().any(|(name, r)| {
                name == &package.id || name.len() > 64 || name.is_empty() || r.min >= r.before
            })
        {
            return Err(invalid("Invalid dependency declaration"));
        }
        if package.format != 1
            || package.version == [0; 3]
            || package.id.is_empty()
            || package.id.len() > 64
            || !package
                .id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
            || package.title.trim().is_empty()
            || package.title.len() > 120
            || !(1..=24).contains(&package.entries.len())
        {
            return Err(invalid(
                "Check the format, name, ID, version and number of entries.",
            ));
        }
        let mut seen = BTreeSet::new();
        for entry in &package.entries {
            let name = entry.title();
            if name.trim().is_empty() || name.len() > 128 || !seen.insert(name) {
                return Err(invalid("Extension titles must be nonempty and unique"));
            }
            match entry {
                Contribution::Tool {
                    host,
                    command,
                    values,
                    ..
                } => {
                    self.find_command(host, command, values)?;
                }
                Contribution::Blueprint { source, .. } => {
                    crate::desktop::logic::validate_template(source, self.inspector.registry())?
                }
            }
        }
        Ok(())
    }
    pub(crate) fn show_packages(&self, ui: &mut Studio) {
        if !ui.get_packages_open() {
            return;
        }
        let selected = self.prefs.packages.get(&self.packages.selection);
        let staged = self.packages.pending.as_ref();
        let bundle = staged.or_else(|| selected.map(|p| &p.active));
        ui.set_package_pending(staged.is_some());
        ui.set_package_remove_armed(self.packages.removing);
        ui.set_package_enabled(selected.is_some_and(|p| p.enabled));
        ui.set_package_rollback(selected.is_some_and(|p| !p.previous.is_empty()));
        ui.set_package_name(bundle.map_or_else(
            || "No local extensions installed".into(),
            Package::description,
        ));
        ui.set_package_hint(if let Some(p) = staged {
            format!(
                "{}    ·    {} items validated    ·    Local workspace only",
                p.id,
                p.entries.len()
            )
        } else if let Some(p) = selected {
            format!(
                "{}    ·    {}    ·    Prior versions {}",
                p.active.id,
                if p.enabled { "Enabled" } else { "Disabled" },
                p.previous.len()
            )
        } else {
            "Choose a JSON manifest with Rust tool presets or XRack templates.".into()
        });
        if let Some(p) = bundle {
            let mut details = format!("API {}  ·  Dependencies {}", p.api, p.requires.len());
            for (id, range) in &p.requires {
                let [a, b, c] = range.min;
                let [x, y, z] = range.before;
                details.push_str(&format!("\n{id}   ≥ {a}.{b}.{c}   < {x}.{y}.{z}"));
            }
            for (id, other) in &self.prefs.packages {
                if other.enabled && other.active.requires.contains_key(&p.id) {
                    details.push_str(&format!("\n by {id} Use"));
                }
            }
            ui.set_package_dependencies(details);
        } else {
            ui.set_package_dependencies(String::new());
        }
        ui.set_packages(
            self.prefs
                .packages
                .iter()
                .enumerate()
                .map(|(i, (key, p))| Entry {
                    slot: i as i64,
                    key: i as i64,
                    label: p.active.description(),
                    chosen: key == &self.packages.selection,
                })
                .collect(),
        );
        ui.set_package_entries(
            bundle
                .into_iter()
                .flat_map(|p| &p.entries)
                .enumerate()
                .map(|(i, e)| Entry {
                    slot: i as i64,
                    key: i as i64,
                    chosen: false,
                    label: match e {
                        Contribution::Tool { host, command, .. } => {
                            format!("{}   /   {host}.{command}", e.title())
                        }
                        Contribution::Blueprint { .. } => format!("{}   /   .xr", e.title()),
                    },
                })
                .collect(),
        );
    }
    pub(crate) fn package_action(
        &mut self,
        ui: &mut Studio,
        verb: &str,
        index: usize,
    ) -> io::Result<&'static str> {
        if self.session.is_some()
            || self.peer.is_some()
            || self.panels.mode != 8
            || self.levels.directory.is_none()
        {
            return Err(invalid("Open extensions in a local project"));
        }
        if verb != "package-remove" {
            self.packages.removing = false;
        }
        if verb == "package-open" {
            ui.set_packages_open(true);
            if !self.prefs.packages.contains_key(&self.packages.selection) {
                self.packages.selection = self
                    .prefs
                    .packages
                    .keys()
                    .next()
                    .cloned()
                    .unwrap_or_default();
            }
            return Ok("Select a local extension or inspect a package");
        }
        if !ui.get_packages_open() {
            return Err(invalid("Open extension manager first"));
        }
        if verb == "package-close" || verb == "package-cancel" {
            self.packages.pending = None;
            if verb == "package-close" {
                ui.set_packages_open(false);
            }
            return Ok("Install preview closed");
        }
        if verb == "package-check" {
            self.packages.pending = None;
            let package = Package::read(Path::new(&ui.get_package_path()))?;
            self.plan_install(&package)?;
            self.packages.pending = Some(package);
            return Ok("Validation complete · Review the source and entries before installing");
        }
        let mut prefs = self.prefs.clone();
        if verb == "package-install" {
            let p = self
                .packages
                .pending
                .clone()
                .ok_or_else(|| invalid("Inspect package first"))?;
            self.plan_install(&p)?;
            let key = p.id.clone();
            if let Some(old) = prefs.packages.get_mut(&key) {
                if p.version <= old.active.version {
                    return Err(invalid("Version changed. Check again"));
                }
                old.previous.push(std::mem::replace(&mut old.active, p));
                if old.previous.len() > HISTORY {
                    old.previous.remove(0);
                }
            } else {
                prefs.packages.insert(
                    key.clone(),
                    Installed {
                        active: p,
                        enabled: true,
                        previous: vec![],
                    },
                );
            }
            self.persist(prefs)?;
            self.packages.pending = None;
            self.packages.selection = key;
            return Ok("Installed in workspace · No commands executed");
        }
        if self.packages.pending.is_some() {
            return Err(invalid("Finish or cancel installation"));
        }
        if verb == "package-pick" {
            self.packages.selection = prefs
                .packages
                .keys()
                .nth(index)
                .cloned()
                .ok_or_else(|| invalid("Installed packages changed"))?;
            return Ok("Extension selected");
        }
        let key = self.packages.selection.clone();
        if verb == "package-use" {
            order(&prefs.packages)?;
        }
        let installed = prefs
            .packages
            .get_mut(&key)
            .ok_or_else(|| invalid("No installed extension selected"))?;
        let note = match verb {
            "package-toggle" => {
                if !installed.enabled {
                    self.validate_package(&installed.active)?;
                }
                installed.enabled = !installed.enabled;
                "Extension status updated"
            }
            "package-rollback" => {
                let old = installed
                    .previous
                    .pop()
                    .ok_or_else(|| invalid("No previous version"))?;
                self.validate_package(&old)?;
                installed.active = old;
                "Previous version restored"
            }
            "package-remove" => {
                if !self.packages.removing {
                    self.packages.removing = true;
                    return Ok(
                        "Click Uninstall again to remove this extension and its history. Scene edits will remain.",
                    );
                }
                prefs.packages.remove(&key);
                "Workspace extension removed"
            }
            "package-use" if installed.enabled => {
                let entry = installed
                    .active
                    .entries
                    .get(index)
                    .ok_or_else(|| invalid("Extension entry not found"))?;
                match entry {
                    Contribution::Tool {
                        host,
                        command,
                        values,
                        ..
                    } => {
                        let (owner, tools) = self.find_command(host, command, values)?;
                        self.tools = tools;
                        self.plugin = owner;
                        ui.set_plugin_query(String::new());
                    }
                    Contribution::Blueprint { source, .. } => {
                        crate::desktop::logic::validate_template(
                            source,
                            self.inspector.registry(),
                        )?;
                        self.xr_action(ui, "xr-open", [0.; 2], [0.; 2])?;
                        self.draw(ui, false);
                        ui.set_xr_buffer(source.clone());
                        ui.set_xr_code(true);
                    }
                }
                ui.set_packages_open(false);
                return Ok("Entry opened · Check before applying");
            }
            _ => return Err(invalid("Enable the extension and choose an entry")),
        };
        order(&prefs.packages)?;
        self.persist(prefs)?;
        self.packages.removing = false;
        if !self.prefs.packages.contains_key(&key) {
            self.packages.selection = self
                .prefs
                .packages
                .keys()
                .next()
                .cloned()
                .unwrap_or_default();
        }
        Ok(note)
    }
}
