//! Trusted, statically linked Rust extensions. No project file can load code.
pub(crate) mod packages;
mod process;
use super::{Editor, Registry, SceneScope, Studio, WorldMap, invalid};
pub use process::ProcessPlugin;
use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
};

/// A host extension owns its configuration. The editor lends the scene only
/// for this operation and validates one candidate before committing history.
pub trait EditorPlugin {
    fn title(&self) -> &str;
    /// Process plugins can provide owned inspector descriptions without
    /// leaking their strings into static storage.
    fn external_inspectors(&self) -> &[crate::plugin_api::Inspector] {
        &[]
    }
    fn check_export(&self, _: &WorldMap) -> io::Result<()> {
        Ok(())
    }
    fn property_editors(&self) -> &'static [super::PropertyEditor] {
        &[]
    }
    /// Read-only UI contributions. An action must name an existing command.
    fn panels(&self) -> &'static [PluginPanel] {
        &[]
    }
    fn panel_items(&self, _panel: &str, _map: &WorldMap, _selection: &[u32]) -> Vec<PanelItem> {
        Vec::new()
    }
    /// Stable workspace key for tools with a localized or changing title.
    fn id(&self) -> &str {
        self.title()
    }
    /// Commands may declare named integer inputs instead of the legacy
    /// single input. IDs survive display label and ordering changes.
    fn parameters(&self, _command: &str) -> &'static [PluginParameter] {
        &[]
    }
    /// Borrow the active game registry, including components supplied by native modules.
    fn run_registered(
        &self,
        key: &str,
        args: &BTreeMap<String, i32>,
        map: &mut WorldMap,
        ids: &[u32],
        _registry: &Registry,
    ) -> io::Result<()> {
        self.run_with(key, args, map, ids)
    }
    fn run_with(
        &self,
        key: &str,
        args: &BTreeMap<String, i32>,
        map: &mut WorldMap,
        ids: &[u32],
    ) -> io::Result<()> {
        if !self.parameters(key).is_empty() {
            return Err(invalid("Multi-parameter commands must implement run_with"));
        }
        self.run(
            key,
            args.get("value").copied().unwrap_or_default(),
            map,
            ids,
        )
    }
    fn commands(&self) -> &'static [PluginCommand] {
        DEFAULT
    }
    fn validate(&self, _map: &WorldMap) -> io::Result<()> {
        Ok(())
    }
    fn on_event(&self, _event: PluginEvent, _map: &WorldMap, _selection: &[u32]) {}
    fn run(&self, key: &str, _value: i32, map: &mut WorldMap, selection: &[u32]) -> io::Result<()> {
        if key != "apply" {
            return Err(invalid("Command not implemented"));
        }
        self.apply(map, selection)
    }
    fn register(&self, _registry: &mut Registry) -> io::Result<()> {
        Ok(())
    }
    fn describe(&self, map: &WorldMap, selection: &[u32]) -> String;
    fn apply(&self, _map: &mut WorldMap, _selection: &[u32]) -> io::Result<()> {
        Err(invalid("Extension has no default tool"))
    }
    /// Return a local converted source with dependencies beneath its directory.
    /// None passes the original path to the next importer.
    fn model_converter(&self) -> Option<super::ModelConverter> {
        None
    }
    fn import(&self, _source: &Path) -> io::Result<Option<PathBuf>> {
        Ok(None)
    }
}

pub fn open_project_with_plugins(
    directory: &Path,
    plugins: Vec<Box<dyn EditorPlugin>>,
) -> io::Result<(Studio, SceneScope)> {
    open_project_with_extensions(directory, crate::GameProfile::new()?, plugins)
}

pub fn open_project_with_extensions(
    directory: &Path,
    mut profile: crate::GameProfile,
    plugins: Vec<Box<dyn EditorPlugin>>,
) -> io::Result<(Studio, SceneScope)> {
    let mut names = std::collections::BTreeSet::new();
    let mut ids = std::collections::BTreeSet::new();
    let mut importers = std::collections::BTreeSet::new();
    for p in &plugins {
        if let Some(converter) = p.model_converter() {
            for extension in converter.formats() {
                if !importers.insert(extension.to_owned()) {
                    return Err(invalid("Two extensions claim the same file format"));
                }
            }
        }
        if p.id().trim().is_empty()
            || !ids.insert(p.id())
            || p.title().trim().is_empty()
            || !names.insert(p.title())
        {
            return Err(invalid("Empty or duplicate extension name"));
        }
        validate_commands(p.as_ref())?;
        p.register(profile.registry_mut())?;
    }
    super::property_tools::validate(&plugins, &profile)?;
    let mut editor = Editor::project_levels(directory, profile, false)?;
    editor.plugins = plugins;
    super::mount(editor, false)
}
/// Panel keys are scoped by the plugin's stable ID.
#[derive(Clone, Copy)]
pub struct PluginPanel {
    pub key: &'static str,
    pub title: &'static str,
}
#[derive(Debug, Clone)]
pub enum PanelItem {
    Heading(String),
    Value {
        label: String,
        value: String,
    },
    Meter {
        label: String,
        value: f64,
        maximum: f64,
    },
    Command {
        label: String,
        key: String,
    },
}
/// The default tool deliberately uses the public plugin API.
pub(super) struct Align;
impl EditorPlugin for Align {
    fn property_editors(&self) -> &'static [super::PropertyEditor] {
        use super::{PropertyControl, PropertyEditor};
        &[
            PropertyEditor {
                component: "Appearance",
                path: "yaw",
                title: "Yaw °",
                control: PropertyControl::Slider {
                    min: -360,
                    max: 360,
                    step: 1,
                },
            },
            PropertyEditor {
                component: "Appearance",
                path: "scale",
                title: "Size preset",
                control: PropertyControl::Presets(&[
                    ("Half size", "50"),
                    ("Original size", "100"),
                    ("1.5 x", "150"),
                    ("2 x", "200"),
                ]),
            },
        ]
    }
    fn panels(&self) -> &'static [PluginPanel] {
        &[
            PluginPanel {
                key: "selection",
                title: "Selection and layout",
            },
            PluginPanel {
                key: "scene",
                title: "Scene composition",
            },
        ]
    }
    fn panel_items(&self, panel: &str, map: &WorldMap, selection: &[u32]) -> Vec<PanelItem> {
        let metric = |label: &str, n: usize| PanelItem::Meter {
            label: label.to_owned(),
            value: n as f64,
            maximum: map.objects.len().max(1) as f64,
        };
        if panel == "scene" {
            let count = |component: &str| {
                map.objects
                    .iter()
                    .filter(|p| {
                        map.scene
                            .components(p.id)
                            .is_some_and(|data| data.contains_key(component))
                    })
                    .count()
            };
            return vec![
                PanelItem::Heading("Component coverage".into()),
                metric("Has material graph", count("MaterialGraph")),
                metric("Animated", count("Animator")),
                metric("Has blueprint", count("XRack")),
                metric("Has collider", count("Collider")),
                PanelItem::Value {
                    label: "Decorative foliage".into(),
                    value: map.scene.foliage.len().to_string(),
                },
            ];
        }
        let mut items = vec![
            PanelItem::Heading("Selection".into()),
            metric("Selected object", selection.len()),
        ];
        for id in selection.iter().take(4) {
            if let Some(p) = map.objects.iter().find(|p| p.id == *id) {
                items.push(PanelItem::Value {
                    label: format!("#{}  {}", id, p.kind),
                    value: format!("X {}   Z {}", p.at[0], p.at[1]),
                });
            }
        }
        items.push(PanelItem::Command {
            key: "offset".into(),
            label: "Set plane offset".into(),
        });
        items.push(PanelItem::Command {
            key: "apply".into(),
            label: "Align to first object".into(),
        });
        items
    }
    fn id(&self) -> &str {
        "xrack.align"
    }
    fn parameters(&self, key: &str) -> &'static [PluginParameter] {
        if key == "offset" {
            &[
                PluginParameter {
                    key: "x",
                    input: PluginInput {
                        label: "X Offset",
                        initial: 12,
                        min: -512,
                        max: 512,
                    },
                },
                PluginParameter {
                    key: "z",
                    input: PluginInput {
                        label: "Z Offset",
                        initial: 8,
                        min: -512,
                        max: 512,
                    },
                },
            ]
        } else {
            &[]
        }
    }
    fn run_with(
        &self,
        key: &str,
        args: &BTreeMap<String, i32>,
        map: &mut WorldMap,
        ids: &[u32],
    ) -> io::Result<()> {
        if key != "offset" {
            return self.run(
                key,
                args.get("value").copied().unwrap_or_default(),
                map,
                ids,
            );
        }
        let (Some(&x), Some(&z)) = (args.get("x"), args.get("z")) else {
            return Err(invalid("Offsets required for both axes"));
        };
        if ids.is_empty() {
            return Err(invalid("Select objects to move"));
        }
        map.move_subtrees(ids, [x.into(), z.into()])
    }
    fn commands(&self) -> &'static [PluginCommand] {
        &[
            PluginCommand {
                key: "apply",
                title: "Align to first object",
                input: None,
            },
            PluginCommand {
                key: "shift",
                title: "Offset X",
                input: Some(PluginInput {
                    label: "map pixels",
                    initial: 12,
                    min: -512,
                    max: 512,
                }),
            },
            PluginCommand {
                key: "shift-z",
                title: "Offset Z",
                input: Some(PluginInput {
                    label: "map pixels",
                    initial: 12,
                    min: -512,
                    max: 512,
                }),
            },
            PluginCommand {
                key: "offset",
                title: "Plane offset · X / Z",
                input: None,
            },
        ]
    }
    fn run(&self, key: &str, value: i32, map: &mut WorldMap, selection: &[u32]) -> io::Result<()> {
        match key {
            "apply" => self.apply(map, selection),
            "shift" | "shift-z" if !selection.is_empty() => map.move_subtrees(
                selection,
                if key == "shift" {
                    [value.into(), 0]
                } else {
                    [0, value.into()]
                },
            ),
            _ => Err(invalid("Select objects to move")),
        }
    }
    fn title(&self) -> &str {
        "Align object centers"
    }
    fn describe(&self, map: &WorldMap, selection: &[u32]) -> String {
        format!(
            "{} objects, {} selected. Align selected roots to the first object on X. Children follow.",
            map.objects.len(),
            selection.len()
        )
    }
    fn apply(&self, map: &mut WorldMap, selection: &[u32]) -> io::Result<()> {
        if selection.len() < 2
            || selection
                .iter()
                .any(|&id| map.scene.parent_id(id).is_some())
        {
            return Err(invalid("Select at least two roots"));
        }
        if selection.iter().all(|&id| {
            map.scene
                .components(id)
                .is_some_and(|data| data.contains_key(xrack_game::scene::TRANSFORM))
        }) {
            return map.arrange(
                selection,
                selection[0],
                xrack_game::authoring::PlacementEdit::AlignX,
            );
        }
        let positions = selection
            .iter()
            .map(|&id| {
                map.objects
                    .iter()
                    .find(|p| p.id == id)
                    .map(|p| i64::from(p.at[0]))
                    .ok_or_else(|| invalid("Object not found"))
            })
            .collect::<io::Result<Vec<_>>>()?;
        for (&id, x) in selection.iter().zip(&positions).skip(1) {
            map.move_subtree(id, [positions[0] - x, 0])?;
        }
        Ok(())
    }
}

impl Editor {
    fn selection(&self) -> Vec<u32> {
        self.selected.map_or_else(Vec::new, |id| self.targets(id))
    }
    pub(super) fn plugin_panel(&self, ui: &mut Studio) {
        ui.set_plugin_count(self.plugins.len() as i64);
        if self.panels.mode != 8 {
            return;
        }
        if let Some(p) = self.plugins.get(self.plugin) {
            ui.set_plugin_title(format!(
                "{} / {}    {}",
                self.plugin + 1,
                self.plugins.len(),
                p.title()
            ));
            let commands = p.commands();
            if commands.is_empty() {
                ui.set_plugin_tool_name("Read-only extension".into());
                ui.set_plugin_argument(String::new());
                ui.set_plugin_parameters(vec![]);
                ui.set_plugin_preset(false);
            }
            let query = ui.get_plugin_query().trim().to_lowercase();
            let mut list = Vec::new();
            for (owner, plugin) in self.plugins.iter().enumerate() {
                for (i, c) in plugin.commands().iter().enumerate() {
                    let text = format!("{} {} {} {}", plugin.title(), plugin.id(), c.title, c.key)
                        .to_lowercase();
                    if !query.split_whitespace().all(|key| text.contains(key)) {
                        continue;
                    }
                    list.push(crate::studio_ui::Entry {
                        slot: list.len() as i64,
                        key: (owner * 128 + i) as i64,
                        label: if self.plugins.len() > 1 {
                            format!("{}  /  {}", plugin.title(), c.title)
                        } else {
                            c.title.into()
                        },
                        chosen: owner == self.plugin && i == self.tools.command,
                    });
                }
            }
            ui.set_plugin_commands(list);
            if let Some(c) = commands.get(self.tools.command) {
                let fields = inputs(p.as_ref(), c);
                ui.set_plugin_tool_name(c.title.into());
                ui.set_plugin_parameters(
                    fields
                        .iter()
                        .enumerate()
                        .map(|(i, param)| crate::studio_ui::Entry {
                            key: i as i64,
                            slot: i as i64,
                            chosen: self.tools.cursor == i,
                            label: format!(
                                "{}   {}",
                                param.input.label,
                                self.tools
                                    .values
                                    .get(param.key)
                                    .unwrap_or(&param.input.initial)
                            ),
                        })
                        .collect(),
                );
                let param = fields.get(self.tools.cursor);
                ui.set_plugin_argument(param.map_or_else(String::new, |p| {
                    format!("{}  [{} … {}]", p.input.label, p.input.min, p.input.max)
                }));
                ui.set_plugin_value(param.map_or(0, |p| {
                    i64::from(
                        self.tools
                            .values
                            .get(p.key)
                            .copied()
                            .unwrap_or(p.input.initial),
                    )
                }));
                ui.set_plugin_preset(
                    self.prefs
                        .plugin_presets
                        .get(p.id())
                        .is_some_and(|row| row.contains_key(c.key)),
                );
            }
            ui.set_plugin_staged(self.tools.staged.is_some());
            ui.set_plugin_info(self.tools.staged.as_ref().map_or_else(
                || p.describe(self.doc.current(), &self.selection()),
                |v| v.report.clone(),
            ));
        }
    }
    pub(super) fn plugin_action(&mut self, apply: bool, delta: i32) -> io::Result<&'static str> {
        if self.plugins.is_empty() || self.peer.is_some() || self.session.is_some() {
            return Err(invalid("Local edit mode only"));
        }
        self.panels.mode = 8;
        if !apply {
            self.tools = Tools::default();
            self.plugin = (self.plugin as i64 + i64::from(delta))
                .rem_euclid(self.plugins.len() as i64) as usize;
            return Ok("Extensions");
        }
        let candidate = if let Some(saved) = self.tools.staged.take() {
            if saved.level != self.levels.index
                || saved.original != *self.doc.current()
                || saved.ids != self.selection()
                || saved.command != self.tools.command
                || saved.tool != self.plugin
                || self.tools.values != saved.values
            {
                return Err(invalid("Scene or parameters changed. Preview again"));
            }
            self.check_tool(&saved.draft)?;
            saved
        } else {
            self.prepare_tool()?
        };
        self.doc.edit(|draft| {
            *draft = candidate.draft;
            Ok::<_, io::Error>(())
        })?;
        self.reconcile_selection();
        Ok("Tool ran, Undoable")
    }
    pub(super) fn import_source(&self, path: PathBuf) -> io::Result<PathBuf> {
        for p in &self.plugins {
            if let Some(converted) = p.import(&path)? {
                return Ok(converted);
            }
        }
        Ok(path)
    }
}

#[derive(Clone, Copy)]
pub struct PluginParameter {
    pub key: &'static str,
    pub input: PluginInput,
}
pub(super) type Presets = BTreeMap<String, BTreeMap<String, BTreeMap<String, i32>>>;
fn inputs(plugin: &dyn EditorPlugin, command: &PluginCommand) -> Vec<PluginParameter> {
    if let Some(input) = command.input {
        vec![PluginParameter {
            key: "value",
            input,
        }]
    } else {
        plugin.parameters(command.key).to_vec()
    }
}
fn arguments(
    plugin: &dyn EditorPlugin,
    command: &PluginCommand,
    values: &BTreeMap<String, i32>,
) -> io::Result<BTreeMap<String, i32>> {
    let mut args = BTreeMap::new();
    for p in inputs(plugin, command) {
        let value = values.get(p.key).copied().unwrap_or(p.input.initial);
        if !(p.input.min..=p.input.max).contains(&value) {
            return Err(invalid("Parameter out of range"));
        }
        args.insert(p.key.to_owned(), value);
    }
    if values.keys().any(|key| !args.contains_key(key)) {
        return Err(invalid("Parameter list changed. Reset preset"));
    }
    Ok(args)
}
/// Declarative metadata for a command contributed by a trusted Rust host.
#[derive(Clone, Copy)]
pub struct PluginCommand {
    pub key: &'static str,
    pub title: &'static str,
    pub input: Option<PluginInput>,
}
#[derive(Clone, Copy)]
pub struct PluginInput {
    pub label: &'static str,
    pub initial: i32,
    pub min: i32,
    pub max: i32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginEvent {
    Opened,
    Selection,
    SceneChanged,
    CommandApplied,
    Undo,
    Redo,
    Saved,
    PlayStarted,
    PlayStopped,
}
const DEFAULT: &[PluginCommand] = &[PluginCommand {
    key: "apply",
    title: "Run tool",
    input: None,
}];

#[derive(Default)]
pub(super) struct Tools {
    command: usize,
    cursor: usize,
    values: BTreeMap<String, i32>,
    staged: Option<Staged>,
}
impl Tools {
    pub(super) fn has_preview(&self) -> bool {
        self.staged.is_some()
    }
}
struct Staged {
    tool: usize,
    command: usize,
    values: BTreeMap<String, i32>,
    level: usize,
    ids: Vec<u32>,
    original: WorldMap,
    draft: WorldMap,
    report: String,
}
fn describe_delta(original: &WorldMap, draft: &WorldMap) -> String {
    use std::fmt::Write;
    let mut rows = String::new();
    let mut count = 0;
    let old = original
        .objects
        .iter()
        .map(|p| (p.id, p))
        .collect::<std::collections::BTreeMap<_, _>>();
    for p in &draft.objects {
        let previous = old.get(&p.id).copied();
        if previous == Some(p)
            && original.scene.components(p.id) == draft.scene.components(p.id)
            && original.scene.parent_id(p.id) == draft.scene.parent_id(p.id)
            && original.label(p.id) == draft.label(p.id)
        {
            continue;
        }
        count += 1;
        if count <= 4 {
            match previous {
                Some(o) if o.at != p.at => {
                    let _ = writeln!(rows, "#{}   {:?} → {:?}", p.id, o.at, p.at);
                }
                Some(_) => {
                    let _ = writeln!(rows, "#{}   Update properties or hierarchy", p.id);
                }
                None => {
                    let _ = writeln!(rows, "#{}   New {}", p.id, p.kind);
                }
            }
        }
    }
    let removed = original.objects.len()
        - draft
            .objects
            .iter()
            .filter(|p| old.contains_key(&p.id))
            .count();
    format!("Preview · Create or update {count} objects, delete {removed}\n{rows}")
}

fn validate_commands(plugin: &dyn EditorPlugin) -> io::Result<()> {
    let panels = plugin.panels();
    let mut panel_ids = std::collections::BTreeSet::new();
    if panels.len() > 32
        || panels.iter().any(|p| {
            p.key.trim().is_empty() || p.title.trim().is_empty() || !panel_ids.insert(p.key)
        })
    {
        return Err(invalid(
            "Panels need unique IDs and nonempty titles. Each extension supports up to 32 panels.",
        ));
    }
    let list = plugin.commands();
    for c in list {
        let params = plugin.parameters(c.key);
        let mut keys = std::collections::BTreeSet::new();
        if params.len() > 16
            || (c.input.is_some() && !params.is_empty())
            || params.iter().any(|p| {
                p.key.trim().is_empty()
                    || !keys.insert(p.key)
                    || p.input.label.trim().is_empty()
                    || !(p.input.min..=p.input.max).contains(&p.input.initial)
            })
        {
            return Err(invalid(
                "Use unique parameter IDs and valid ranges. Each command accepts up to 16 named parameters.",
            ));
        }
    }
    let mut names = std::collections::BTreeSet::new();
    if (list.is_empty() && panels.is_empty())
        || list.len() > 128
        || list.iter().any(|c| {
            c.title.trim().is_empty()
                || c.key.trim().is_empty()
                || !names.insert(c.key)
                || c.input.is_some_and(|i| {
                    i.label.trim().is_empty() || !(i.min..=i.max).contains(&i.initial)
                })
        })
    {
        return Err(invalid(
            "Extension commands require unique IDs, titles and valid parameter ranges",
        ));
    }
    Ok(())
}

impl Editor {
    pub(super) fn validate_plugins(&self, map: &WorldMap) -> io::Result<()> {
        if let Some(host) = &self.playtest {
            (host.validate)(map)?;
        }
        for plugin in &self.plugins {
            plugin
                .validate(map)
                .map_err(|e| io::Error::other(format!("{} · {e}", plugin.title())))?;
        }
        Ok(())
    }
    pub(super) fn plugin_event(&mut self, event: PluginEvent) {
        self.tools.staged = None;
        let ids = self.selection();
        for plugin in &self.plugins {
            plugin.on_event(event, self.doc.current(), &ids);
        }
    }
    pub(super) fn tool_action(&mut self, action: &str, value: i64) -> io::Result<&'static str> {
        if self.panels.mode != 8 || self.session.is_some() || self.peer.is_some() {
            return Err(invalid("Open local extension tools"));
        }
        let plugin = self
            .plugins
            .get(self.plugin)
            .ok_or_else(|| invalid("Extension removed"))?;
        let commands = plugin.commands();
        match action {
            "plugin-filter" => return Ok("Search by name or command ID"),
            "plugin-pick" if value >= 0 => {
                let owner = value as usize / 128;
                let index = value as usize % 128;
                if self
                    .plugins
                    .get(owner)
                    .and_then(|p| p.commands().get(index))
                    .is_none()
                {
                    return Err(invalid("Extension command not found"));
                }
                self.plugin = owner;
                self.tools = Tools {
                    command: index,
                    ..Default::default()
                };
                return Ok("Extension command switched");
            }
            _ => {}
        }
        let command = commands
            .get(self.tools.command)
            .ok_or_else(|| invalid("Command not found"))?;
        let fields = inputs(plugin.as_ref(), command);
        match action {
            "plugin-parameter" if (value as usize) < fields.len() => {
                self.tools.cursor = value as usize;
                Ok("Parameter selected")
            }
            "plugin-save" if !fields.is_empty() => {
                let args = arguments(plugin.as_ref(), command, &self.tools.values)?;
                let mut next = self.prefs.clone();
                next.plugin_presets
                    .entry(plugin.id().to_owned())
                    .or_default()
                    .insert(command.key.to_owned(), args);
                self.persist(next)?;
                Ok("Command arguments saved locally")
            }
            "plugin-restore" => {
                let args = self
                    .prefs
                    .plugin_presets
                    .get(plugin.id())
                    .and_then(|p| p.get(command.key))
                    .ok_or_else(|| invalid("No presets for this command"))?;
                if args.len() != fields.len() {
                    return Err(invalid("Preset expired, Parameter count changed"));
                }
                self.tools.values = arguments(plugin.as_ref(), command, args)?;
                self.tools.staged = None;
                Ok("Preset restored. Preview changes")
            }
            "plugin-reset" => {
                self.tools.values.clear();
                self.tools.staged = None;
                Ok("Default parameters restored")
            }
            "plugin-command" if (value as usize) < commands.len() => {
                self.tools = Tools {
                    command: value as usize,
                    ..Default::default()
                };
                Ok("Tool selected")
            }
            "plugin-input" => {
                let p = fields
                    .get(self.tools.cursor)
                    .ok_or_else(|| invalid("Command takes no value"))?;
                if !(i64::from(p.input.min)..=i64::from(p.input.max)).contains(&value) {
                    return Err(invalid("Parameter out of range"));
                }
                self.tools.values.insert(p.key.to_owned(), value as i32);
                self.tools.staged = None;
                Ok("Parameters updated. Preview again")
            }
            "plugin-preview" => {
                self.tools.staged = None;
                self.tools.staged = Some(self.prepare_tool()?);
                Ok("Candidate scene ready. Run the tool to update the draft")
            }
            "plugin-cancel" => {
                self.tools.staged = None;
                Ok("Preview canceled")
            }
            _ => Err(invalid("Extension command changed")),
        }
    }
    fn prepare_tool(&self) -> io::Result<Staged> {
        let plugin = self
            .plugins
            .get(self.plugin)
            .ok_or_else(|| invalid("Extension not found"))?;
        let command = plugin
            .commands()
            .get(self.tools.command)
            .ok_or_else(|| invalid("Command not found"))?;
        let args = arguments(plugin.as_ref(), command, &self.tools.values)?;
        let ids = self.selection();
        let original = self.doc.current();
        let mut draft = original.clone();
        plugin.run_registered(
            command.key,
            &args,
            &mut draft,
            &ids,
            self.inspector.registry(),
        )?;
        self.check_tool(&draft)?;
        let report = describe_delta(original, &draft);
        Ok(Staged {
            tool: self.plugin,
            command: self.tools.command,
            level: self.levels.index,
            values: self.tools.values.clone(),
            ids,
            report,
            draft,
            original: original.clone(),
        })
    }
    pub(super) fn check_tool(&self, draft: &WorldMap) -> io::Result<()> {
        draft.validate()?;
        draft.instantiate_world(self.inspector.registry())?;
        self.inspector.validate(draft)?;
        crate::board::validate(draft, &self.images)?;
        crate::play::validate_audio(draft, &self.sounds)?;
        super::workbench::motion::validate(draft, &self.assets)?;
        super::terrain_mesh(draft)?;
        super::logic::host::Actors::load(draft, self.inspector.registry())?;
        self.validate_plugins(draft)
    }
}

impl Editor {
    fn extension_panels(&self) -> Vec<(usize, PluginPanel)> {
        self.plugins
            .iter()
            .enumerate()
            .flat_map(|(owner, p)| p.panels().iter().map(move |&panel| (owner, panel)))
            .collect()
    }
    pub(super) fn draw_extensions(&self, ui: &mut Studio) {
        if ui.get_tools_tab() != 2 {
            return;
        }
        let panels = self.extension_panels();
        let selected = self.work.extension;
        ui.set_extension_tabs(
            panels
                .iter()
                .enumerate()
                .map(|(i, (_, panel))| crate::studio_ui::Entry {
                    key: i as i64,
                    slot: i as i64,
                    label: panel.title.to_owned(),
                    chosen: i == selected,
                })
                .collect(),
        );
        let Some(&(owner, panel)) = panels.get(selected) else {
            ui.set_extension_items(vec![]);
            ui.set_extension_heading("No registered panels".into());
            return;
        };
        let plugin = &self.plugins[owner];
        ui.set_extension_heading(format!("{}    /    {}", plugin.title(), panel.title));
        let widgets = plugin.panel_items(panel.key, self.doc.current(), &self.selection());
        let rows = widgets
            .into_iter()
            .take(256)
            .map(|item| {
                use crate::studio_ui::ExtensionItem;
                let mut row = ExtensionItem {
                    action: -1,
                    ..Default::default()
                };
                match item {
                    PanelItem::Heading(title) => {
                        row.kind = 0;
                        row.label = title;
                    }
                    PanelItem::Value { label, value } => {
                        row.kind = 1;
                        row.label = label;
                        row.value = value;
                    }
                    PanelItem::Meter {
                        label,
                        value,
                        maximum,
                    } => {
                        row.kind = 2;
                        row.label = label;
                        if maximum.is_finite() && maximum > 0. && value.is_finite() {
                            row.ratio = (value / maximum).clamp(0., 1.);
                            row.value = format!("{value} / {maximum}");
                        } else {
                            row.value = "—".into();
                        }
                    }
                    PanelItem::Command { label, key } => {
                        row.kind = 3;
                        row.label = label;
                        if let Some(index) = plugin.commands().iter().position(|c| c.key == key) {
                            row.action = (owner * 128 + index) as i64;
                        } else {
                            row.value = "Command not registered".into();
                        }
                    }
                }
                row
            })
            .collect();
        ui.set_extension_items(rows);
    }
    pub(super) fn extension_action(
        &mut self,
        ui: &mut Studio,
        verb: &str,
        index: i64,
    ) -> io::Result<&'static str> {
        if self.peer.is_some() || self.session.is_some() || !ui.get_tools_open() {
            return Err(invalid("Open local editing tools"));
        }
        let panels = self.extension_panels();
        match verb {
            "ext-refresh" => Ok("Panel refreshed"),
            "ext-panel" if (index as usize) < panels.len() => {
                self.work.extension = index as usize;
                Ok("Extension panel switched")
            }
            "ext-command" if index >= 0 => {
                let &(owner, panel) = panels
                    .get(self.work.extension)
                    .ok_or_else(|| invalid("Panel removed"))?;
                let p = &self.plugins[owner];
                let command = p
                    .commands()
                    .get(index as usize % 128)
                    .filter(|_| index as usize / 128 == owner)
                    .ok_or_else(|| invalid("Panel command expired"))?;
                if !p
                    .panel_items(panel.key, self.doc.current(), &self.selection())
                    .iter()
                    .take(256)
                    .any(|v| matches!(v,PanelItem::Command{key,..} if key==command.key))
                {
                    return Err(invalid("Command unavailable in this panel"));
                }
                if self.panels.mode == 10 && ui.get_xr_source() != ui.get_xr_buffer() {
                    return Err(invalid("Apply the blueprint draft first"));
                }
                if ui.get_work_mode() != 0 {
                    self.work_action(ui, "wb-close", 0, [0., 0.])?;
                }
                self.panels.mode = 8;
                ui.set_plugin_query(String::new());
                ui.set_landscape(false);
                ui.set_drawer(false);
                self.tool_action("plugin-pick", index)?;
                Ok("Extension command opened, Adjust parameters and preview")
            }
            _ => Err(invalid("Panel action expired")),
        }
    }
}
