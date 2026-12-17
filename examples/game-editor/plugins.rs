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
    fn register(&self, _registry: &mut Registry) -> io::Result<()> {
        Ok(())
    }
    fn describe(&self, map: &WorldMap, selection: &[u32]) -> String;
    fn apply(&self, map: &mut WorldMap, selection: &[u32]) -> io::Result<()>;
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
        p.register(&mut registry)?;
    }
    let mut editor = super::project::read_with(directory, registry)?;
    editor.plugins = plugins;
    super::mount(editor, false)
}
/// The default tool deliberately uses the public plugin API.
pub(super) struct Align;
impl EditorPlugin for Align {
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
            ui.set_plugin_info(p.describe(self.doc.current(), &self.selection()));
        }
    }
    pub(super) fn plugin_action(&mut self, apply: bool, delta: i32) -> io::Result<&'static str> {
        if self.plugins.is_empty() || self.peer.is_some() || self.session.is_some() {
            return Err(invalid("仅本地编辑模式可用"));
        }
        self.panels.mode = 8;
        if !apply {
            self.plugin = (self.plugin as i64 + i64::from(delta))
                .rem_euclid(self.plugins.len() as i64) as usize;
            return Ok("扩展工具");
        }
        let current = self
            .plugins
            .get(self.plugin)
            .ok_or_else(|| invalid("扩展不存在"))?;
        let ids = self.selection();
        self.doc.edit(|draft| {
            current.apply(draft, &ids)?;
            draft.validate()?;
            draft.instantiate_world(self.inspector.registry())?;
            self.inspector.validate(draft)?;
            super::terrain_mesh(draft)?;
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
