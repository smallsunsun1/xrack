//! Transactions that span scenes. Drafts stay separate from the project files.
use super::{Editor, History, MapFile, WorldMap, invalid, levels::Parked};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Read, Write},
    path::PathBuf,
};
use xrack_game::scenes::SceneCatalog;

#[derive(Default)]
pub(super) struct Workspace {
    pub recoverable: bool,
    pub helpers_hidden: bool,
    pub snap: bool,
    pub extension: usize,
    pub isolate: bool,
    pub hidden: std::collections::BTreeSet<u32>,
    owned: Option<Vec<u8>>,
    catalog: SceneCatalog,
}

pub(super) enum Command {
    Marquee { from: [f64; 2], to: [f64; 2] },
    Reparent { child: u32, parent: u32 },
    Snap,
    Align(usize),
    Isolate,
    Visibility(Option<u32>),
    ShowAll,
    Move([i64; 2]),
    Plugin { execute: bool, delta: i32 },
    Save { all: bool },
    SetEntry,
    Undo,
    Redo,
    Checkpoint,
    Recover,
    Discard,
}
impl Command {
    pub fn decode(name: &str, a: [f64; 2], b: [f64; 2]) -> io::Result<Option<Self>> {
        if a.into_iter().chain(b).any(|v| !v.is_finite()) {
            return Err(invalid("无效的命令参数"));
        }
        Ok(Some(match name {
            "plugin" | "plugin-run" => Self::Plugin {
                execute: name == "plugin-run",
                delta: a[0] as i32,
            },
            "rectangle" => Self::Marquee { from: a, to: b },
            "snap" => Self::Snap,
            "cell-focus" => Self::Isolate,
            "visibility" => Self::Visibility(Some(a[0] as u32)),
            "hide-selected" => Self::Visibility(None),
            "show-all" => Self::ShowAll,
            "align" if [0., 1., 2.].contains(&a[0]) => Self::Align(a[0] as usize),
            "move" => Self::Move(a.map(|v| v.clamp(-4294967295., 4294967295.) as i64)),
            "save" | "save-all" => Self::Save {
                all: name == "save-all",
            },
            "start-scene" => Self::SetEntry,
            "undo" => Self::Undo,
            "redo" => Self::Redo,
            "checkpoint" => Self::Checkpoint,
            "recover" => Self::Recover,
            "discard-recovery" => Self::Discard,
            _ => return Ok(None),
        }))
    }
}
#[derive(Serialize, Deserialize)]
struct Draft {
    version: u8,
    base: Option<String>,
    catalog: String,
    // Keep exact original bytes to detect another writer across restarts.
    scenes: Vec<(Option<String>, String)>,
}
fn utf8(bytes: &[u8]) -> io::Result<String> {
    String::from_utf8(bytes.to_vec()).map_err(io::Error::other)
}

impl Editor {
    pub(super) fn draft_path(&self) -> PathBuf {
        self.levels.directory.as_ref().map_or_else(
            || self.file.path().with_added_extension("recovery"),
            |root| root.join(".xrack-recovery"),
        )
    }
    pub(super) fn open_workspace(&mut self) {
        self.work.catalog = self.levels.catalog.clone();
        self.work.recoverable = self.peer.is_none() && self.draft_path().is_file();
    }
    pub(super) fn pending_changes(&self) -> usize {
        usize::from(self.doc.dirty())
            + self
                .levels
                .parked
                .values()
                .filter(|d| d.doc.dirty())
                .count()
            + usize::from(self.work.catalog != self.levels.catalog)
            + usize::from(self.levels.imported)
    }
    fn read_draft(&self) -> io::Result<Vec<u8>> {
        let path = self.draft_path();
        let meta = path.symlink_metadata()?;
        if !meta.is_file() || meta.len() > 280 * 1024 * 1024 {
            return Err(invalid("恢复文件大小或类型无效"));
        }
        let mut v = Vec::new();
        fs::File::open(path)?.take(meta.len()).read_to_end(&mut v)?;
        Ok(v)
    }
    pub(super) fn clear_owned(&mut self) -> io::Result<()> {
        if let Some(bytes) = &self.work.owned {
            if self.read_draft()? != *bytes {
                return Err(invalid("恢复文件已变更，已保留"));
            }
            fs::remove_file(self.draft_path())?;
            self.work.owned = None;
        }
        Ok(())
    }
    fn checkpoint(&mut self) -> io::Result<()> {
        if self.work.recoverable || self.peer.is_some() {
            return Ok(());
        }
        if self.pending_changes() == 0 {
            return self.clear_owned();
        }
        let draft = Draft {
            version: 1,
            base: self.levels.original.as_deref().map(utf8).transpose()?,
            catalog: utf8(&self.levels.catalog.encode()?)?,
            scenes: self
                .documents()
                .map(|(file, map)| {
                    Ok((
                        file.baseline().map(utf8).transpose()?,
                        utf8(&file.snapshot(map)?)?,
                    ))
                })
                .collect::<io::Result<_>>()?,
        };
        let bytes = serde_json::to_vec(&draft).map_err(io::Error::other)?;
        if self.work.owned.as_ref() == Some(&bytes) {
            return Ok(());
        }
        let path = self.draft_path();
        let mut tmp =
            tempfile::NamedTempFile::new_in(path.parent().ok_or_else(|| invalid("无恢复目录"))?)?;
        tmp.write_all(&bytes)?;
        tmp.as_file().sync_all()?;
        if let Some(old) = &self.work.owned {
            if *old != self.read_draft()? {
                return Err(invalid("恢复文件已由另一窗口修改"));
            }
            tmp.persist(path).map_err(|e| e.error)?;
        } else {
            tmp.persist_noclobber(path).map_err(|e| e.error)?;
        }
        self.work.owned = Some(bytes);
        Ok(())
    }
    fn recover(&mut self) -> io::Result<()> {
        if !self.work.recoverable
            || self.levels.imported
            || self.work.catalog != self.levels.catalog
        {
            return Err(invalid("没有可恢复的版本或项目已有修改"));
        }
        let raw = self.read_draft()?;
        let d: Draft = serde_json::from_slice(&raw).map_err(io::Error::other)?;
        let catalog = SceneCatalog::decode(d.catalog.as_bytes())?;
        let current = self.levels.catalog.names().len();
        if d.version != 1
            || d.base.as_deref().map(str::as_bytes) != self.levels.original.as_deref()
            || !catalog.names().starts_with(self.levels.catalog.names())
            || d.scenes.len() != catalog.names().len()
            || (self.levels.directory.is_none() && catalog != self.levels.catalog)
        {
            return Err(invalid("恢复文件与当前项目版本不匹配"));
        }
        let mut docs = Vec::new();
        for (i, (base, bytes)) in d.scenes.into_iter().enumerate() {
            let mut map = WorldMap::from_tiled(bytes.as_bytes())?;
            map.upgrade_components(self.inspector.registry())?;
            self.inspector.validate(&map)?;
            if i < current {
                let (file, doc) = if i == self.levels.index {
                    (&self.file, &self.doc)
                } else {
                    let p = &self.levels.parked[&i];
                    (&p.file, &p.doc)
                };
                if file.baseline() != base.as_deref().map(str::as_bytes)
                    || doc.can_undo()
                    || doc.can_redo()
                {
                    return Err(invalid("磁盘或本地草稿已修改，保留恢复文件"));
                }
                file.check_revision()?;
                docs.push((map, None));
            } else {
                let path = self
                    .levels
                    .directory
                    .as_ref()
                    .ok_or_else(|| invalid("缺少项目目录"))?
                    .join(catalog.file(i)?);
                if base.is_some() || path.try_exists()? {
                    return Err(invalid("恢复的新场景有重名文件"));
                }
                docs.push((map, Some(MapFile::new(path))));
            }
        }
        for (i, (map, new)) in docs.into_iter().enumerate() {
            let selected = map.objects.first().map(|o| o.id);
            if let Some(file) = new {
                self.levels.pending.insert(i);
                self.levels.parked.insert(
                    i,
                    Parked {
                        view: None,
                        file,
                        doc: History::new(map, 64),
                        selected,
                    },
                );
            } else {
                let doc = if i == self.levels.index {
                    self.selected = selected;
                    &mut self.doc
                } else {
                    let slot = self
                        .levels
                        .parked
                        .get_mut(&i)
                        .ok_or_else(|| invalid("场景已关闭"))?;
                    slot.selected = selected;
                    &mut slot.doc
                };
                doc.edit(|m| {
                    *m = map;
                    Ok::<_, io::Error>(())
                })?;
            }
        }
        self.levels.catalog = catalog;
        self.selected_set.clear();
        self.work.recoverable = false;
        self.work.owned = Some(raw);
        Ok(())
    }
    pub(super) fn save_documents(&mut self, all: bool) -> io::Result<()> {
        // Detect known conflicts before publishing any of the files.
        for (i, (file, map)) in self.documents().enumerate() {
            if i == self.levels.index
                || self.levels.pending.contains(&i)
                || all && self.levels.parked.get(&i).is_some_and(|p| p.doc.dirty())
            {
                self.validate_plugins(map)?;
                file.check_revision()?;
                file.snapshot(map)?;
            }
        }
        self.save_level()?;
        self.work.catalog = self.levels.catalog.clone();
        if let Some(watch) = &mut self.watch {
            watch.saved(self.file.path())
        }
        if all {
            for slot in self.levels.parked.values_mut().filter(|s| s.doc.dirty()) {
                slot.file.save(slot.doc.current())?;
                slot.doc.mark_saved();
            }
        }
        if self.pending_changes() == 0 {
            self.clear_owned()?
        } else if self.work.owned.is_some() {
            self.checkpoint()?
        }
        Ok(())
    }
    pub(super) fn execute(&mut self, command: Command) -> io::Result<&'static str> {
        use Command::*;
        if self.session.is_some() && !matches!(command, Discard) {
            return Err(invalid("停止试玩后可以编辑草稿"));
        }
        match command {
            Save { .. } if self.peer.is_some() => {
                self.file.save(self.doc.current())?;
                Ok("已保存本地副本，共享地图由服务端自动保存")
            }
            Undo => {
                self.doc.undo();
                if self.pending_changes() == 0 {
                    self.clear_owned()?;
                }
                Ok("已撤销")
            }
            Redo => {
                self.doc.redo();
                if self.pending_changes() == 0 {
                    self.clear_owned()?;
                }
                Ok("已重做")
            }
            Plugin { execute, delta } => self.plugin_action(execute, delta),
            Reparent { child, parent } => {
                self.doc.edit(|map| map.reparent(child, Some(parent)))?;
                self.selected = Some(child);
                self.selected_set.clear();
                self.multiple = false;
                Ok("层级已更新")
            }
            Snap => {
                self.work.snap = !self.work.snap;
                Ok("移动和旋转吸附已切换")
            }
            Align(axis) => {
                self.camera.align(axis);
                self.preview = true;
                Ok("已对齐视图")
            }
            ShowAll => {
                self.work.hidden.clear();
                Ok("已显示全部对象")
            }
            Visibility(id) => {
                let target = id
                    .or(self.selected)
                    .ok_or_else(|| invalid("请先选择对象"))?;
                if !self.doc.current().objects.iter().any(|p| p.id == target) {
                    return Err(invalid("对象已移除"));
                }
                let show = self.work.hidden.contains(&target);
                let keys = if id.is_some() {
                    vec![target]
                } else {
                    self.targets(target)
                };
                for key in keys {
                    if show {
                        self.work.hidden.remove(&key);
                    } else {
                        self.work.hidden.insert(key);
                    }
                }
                Ok(if show {
                    "对象已显示"
                } else {
                    "仅在编辑视口隐藏，试玩和导出保持可见"
                })
            }
            Isolate => {
                if !self.work.isolate && self.selected.is_none() {
                    return Err(invalid("请先选择对象"));
                }
                self.work.isolate = !self.work.isolate;
                Ok("已切换邻近分区预览")
            }
            Marquee { from, to } => {
                let map = self.doc.current();
                let area = self.region();
                self.selected_set = map
                    .objects
                    .iter()
                    .filter(|p| area.contains(p.at) && !self.work.hidden.contains(&p.id))
                    .filter(|p| {
                        let xy = super::route_screen(
                            self.preview,
                            self.camera,
                            super::play::position(map, p),
                        );
                        (0..2).all(|i| xy[i] >= from[i].min(to[i]) && xy[i] <= from[i].max(to[i]))
                    })
                    .map(|p| p.id)
                    .collect();
                self.multiple = true;
                self.selected = self.selected_set.first().copied();
                Ok("框选完成，可批量移动或编辑组件")
            }
            Move(delta) => {
                let id = self.selected.ok_or_else(|| invalid("请先选择对象"))?;
                let targets = self.targets(id);
                self.doc.translate(&targets, delta)?;
                Ok("已移动选中子树")
            }
            _ if self.peer.is_some() => Err(invalid("协作中仅编辑当前共享地图")),
            Save { all } => {
                self.save_documents(all)?;
                Ok(if all {
                    "已保存全部场景和项目设置"
                } else {
                    "已保存 Tiled 地图"
                })
            }
            SetEntry => {
                self.levels.catalog.set_entry(self.levels.index)?;
                Ok("已设置启动场景，保存或导出项目后生效")
            }
            Checkpoint => {
                self.checkpoint()?;
                Ok("已写入本地恢复点")
            }
            Recover => {
                self.recover()?;
                Ok("已恢复草稿，保存前不会改写原件")
            }
            Discard => {
                if self.work.recoverable {
                    self.read_draft()?;
                    fs::remove_file(self.draft_path())?;
                    self.work.recoverable = false;
                } else {
                    self.clear_owned()?
                }
                Ok("已放弃恢复点")
            }
        }
    }
}
