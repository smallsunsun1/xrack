//! Trusted, statically linked Rust extensions. No project file can load code.
use super::{Editor, Registry, SceneScope, Studio, WorldMap, invalid};
use std::{
    io,
    path::{Path, PathBuf},
};

/// A host extension owns its configuration. The editor lends the scene only
/// for this operation and validates one candidate before committing history.
pub trait EditorPlugin {
    fn title(&self) -> &str;
    fn commands(&self) -> &'static [PluginCommand] {
        DEFAULT
    }
    fn validate(&self, _map: &WorldMap) -> io::Result<()> {
        Ok(())
    }
    fn on_event(&self, _event: PluginEvent, _map: &WorldMap, _selection: &[u32]) {}
    fn run(&self, key: &str, _value: i32, map: &mut WorldMap, selection: &[u32]) -> io::Result<()> {
        if key != "apply" {
            return Err(invalid("未实现该命令"));
        }
        self.apply(map, selection)
    }
    fn register(&self, _registry: &mut Registry) -> io::Result<()> {
        Ok(())
    }
    fn describe(&self, map: &WorldMap, selection: &[u32]) -> String;
    fn apply(&self, _map: &mut WorldMap, _selection: &[u32]) -> io::Result<()> {
        Err(invalid("扩展未提供默认工具"))
    }
    /// Return a local converted source with dependencies beneath its directory.
    /// None passes the original path to the next importer.
    fn import(&self, _source: &Path) -> io::Result<Option<PathBuf>> {
        Ok(None)
    }
}

pub fn open_project_with_plugins(
    directory: &Path,
    plugins: Vec<Box<dyn EditorPlugin>>,
) -> io::Result<(Studio, SceneScope)> {
    let mut registry = super::play::registry()?;
    let mut names = std::collections::BTreeSet::new();
    for p in &plugins {
        if p.title().trim().is_empty() || !names.insert(p.title()) {
            return Err(invalid("扩展名称为空或重复"));
        }
        validate_commands(p.as_ref())?;
        p.register(&mut registry)?;
    }
    let mut editor = super::project::read_with(directory, registry)?;
    editor.plugins = plugins;
    super::mount(editor, false)
}
/// The default tool deliberately uses the public plugin API.
pub(super) struct Align;
impl EditorPlugin for Align {
    fn commands(&self) -> &'static [PluginCommand] {
        &[
            PluginCommand {
                key: "apply",
                title: "对齐至首个对象",
                input: None,
            },
            PluginCommand {
                key: "shift",
                title: "沿 X 轴偏移",
                input: Some(PluginInput {
                    label: "地图像素",
                    initial: 12,
                    min: -512,
                    max: 512,
                }),
            },
            PluginCommand {
                key: "shift-z",
                title: "沿 Z 轴偏移",
                input: Some(PluginInput {
                    label: "地图像素",
                    initial: 12,
                    min: -512,
                    max: 512,
                }),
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
            _ => Err(invalid("请选择待移动的对象")),
        }
    }
    fn title(&self) -> &str {
        "对齐到对象中心线"
    }
    fn describe(&self, map: &WorldMap, selection: &[u32]) -> String {
        format!(
            "场景中有 {} 个对象，选中 {} 个。将所选根对象的 X 坐标对齐到第一个对象，子树跟随。",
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
            return Err(invalid("请多选至少两个根对象"));
        }
        let positions = selection
            .iter()
            .map(|&id| {
                map.objects
                    .iter()
                    .find(|p| p.id == id)
                    .map(|p| i64::from(p.at[0]))
                    .ok_or_else(|| invalid("对象不存在"))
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
            ui.set_plugin_commands(
                commands
                    .iter()
                    .enumerate()
                    .map(|(i, c)| studio_ui::Entry {
                        slot: i as i64,
                        key: i as i64,
                        label: c.title.into(),
                        chosen: i == self.tools.command,
                    })
                    .collect(),
            );
            let param = commands.get(self.tools.command).and_then(|c| c.input);
            ui.set_plugin_argument(param.map_or_else(String::new, |v| v.label.into()));
            ui.set_plugin_value(
                self.tools
                    .input
                    .or_else(|| param.map(|v| v.initial))
                    .unwrap_or(0)
                    .into(),
            );
            ui.set_plugin_staged(self.tools.staged.is_some());
            ui.set_plugin_info(self.tools.staged.as_ref().map_or_else(
                || p.describe(self.doc.current(), &self.selection()),
                |v| v.report.clone(),
            ));
        }
    }
    pub(super) fn plugin_action(&mut self, apply: bool, delta: i32) -> io::Result<&'static str> {
        if self.plugins.is_empty() || self.peer.is_some() || self.session.is_some() {
            return Err(invalid("仅本地编辑模式可用"));
        }
        self.panels.mode = 8;
        if !apply {
            self.tools = Tools::default();
            self.plugin = (self.plugin as i64 + i64::from(delta))
                .rem_euclid(self.plugins.len() as i64) as usize;
            return Ok("扩展工具");
        }
        let candidate = if let Some(saved) = self.tools.staged.take() {
            if saved.level != self.levels.index
                || saved.original != *self.doc.current()
                || saved.ids != self.selection()
                || saved.command != self.tools.command
                || saved.tool != self.plugin
                || self.tools.input.is_some_and(|n| n != saved.input)
            {
                return Err(invalid("场景或参数已经变化，请重新预览"));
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
        Ok("工具已执行，可撤销")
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
    title: "执行工具",
    input: None,
}];

#[derive(Default)]
pub(super) struct Tools {
    command: usize,
    input: Option<i32>,
    staged: Option<Staged>,
}
struct Staged {
    tool: usize,
    command: usize,
    input: i32,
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
                    let _ = writeln!(rows, "#{}   更新属性或层级", p.id);
                }
                None => {
                    let _ = writeln!(rows, "#{}   新建 {}", p.id, p.kind);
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
    format!("预览 · 更新或新建 {count} 个对象，删除 {removed} 个对象\n{rows}")
}

fn validate_commands(plugin: &dyn EditorPlugin) -> io::Result<()> {
    let list = plugin.commands();
    let mut names = std::collections::BTreeSet::new();
    if list.is_empty()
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
        return Err(invalid("扩展命令需要唯一标识、标题和有效的参数范围"));
    }
    Ok(())
}

impl Editor {
    pub(super) fn validate_plugins(&self, map: &WorldMap) -> io::Result<()> {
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
            return Err(invalid("请先打开本地扩展工具"));
        }
        let plugin = self
            .plugins
            .get(self.plugin)
            .ok_or_else(|| invalid("扩展已移除"))?;
        let commands = plugin.commands();
        match action {
            "plugin-command" if (value as usize) < commands.len() => {
                self.tools = Tools {
                    command: value as usize,
                    ..Default::default()
                };
                Ok("已选择工具命令")
            }
            "plugin-input" => {
                let param = commands
                    .get(self.tools.command)
                    .and_then(|c| c.input)
                    .ok_or_else(|| invalid("命令不接收数值"))?;
                if !(i64::from(param.min)..=i64::from(param.max)).contains(&value) {
                    return Err(invalid("参数超出范围"));
                }
                self.tools.input = Some(value as i32);
                self.tools.staged = None;
                Ok("参数已更新，请重新预览")
            }
            "plugin-preview" => {
                self.tools.staged = None;
                self.tools.staged = Some(self.prepare_tool()?);
                Ok("已生成候选场景，执行工具后才会写入草稿")
            }
            "plugin-cancel" => {
                self.tools.staged = None;
                Ok("预览已取消")
            }
            _ => Err(invalid("扩展命令已变化")),
        }
    }
    fn prepare_tool(&self) -> io::Result<Staged> {
        let plugin = self
            .plugins
            .get(self.plugin)
            .ok_or_else(|| invalid("扩展不存在"))?;
        let command = plugin
            .commands()
            .get(self.tools.command)
            .ok_or_else(|| invalid("命令不存在"))?;
        let input = self
            .tools
            .input
            .or_else(|| command.input.map(|v| v.initial))
            .unwrap_or(0);
        let ids = self.selection();
        let original = self.doc.current();
        let mut draft = original.clone();
        plugin.run(command.key, input, &mut draft, &ids)?;
        self.check_tool(&draft)?;
        let report = describe_delta(original, &draft);
        Ok(Staged {
            tool: self.plugin,
            command: self.tools.command,
            level: self.levels.index,
            input,
            ids,
            report,
            draft,
            original: original.clone(),
        })
    }
    fn check_tool(&self, draft: &WorldMap) -> io::Result<()> {
        draft.validate()?;
        draft.instantiate_world(self.inspector.registry())?;
        self.inspector.validate(draft)?;
        super::workbench::motion::validate(draft, &self.assets)?;
        super::terrain_mesh(draft)?;
        super::logic::host::Actors::load(draft, self.inspector.registry())?;
        self.validate_plugins(draft)
    }
}
