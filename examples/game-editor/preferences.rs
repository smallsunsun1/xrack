//! Per-workspace editor state, kept out of the portable game project.
//! A second window must never silently replace the first window's changes.
use super::{Editor, Studio, invalid};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    io::Write,
};
use xrack_game::view::CameraPose;
mod docks;
mod track;

const LIMIT: usize = 256 * 1024;
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Layout {
    float_bounds: Option<[f64; 4]>,
    column_ratios: [f64; 2],
    work_side: i64,
    work_fraction: f64,
    split: String,
    ratio: f64,
    quad: bool,
    hide_outline: bool,
    hide_details: bool,
    shelf: bool,
    tabs: Option<docks::Tabs>,
}
impl Layout {
    fn capture(ui: &Studio, split: &str, ratio: f64, previous: &Layout) -> Self {
        Self {
            float_bounds: Some([
                ui.get_float_x(),
                ui.get_float_y(),
                ui.get_float_width(),
                ui.get_float_height(),
            ]),
            column_ratios: [ui.get_left_ratio(), ui.get_right_ratio()],
            work_side: ui.get_work_side(),
            work_fraction: ui.get_work_fraction(),
            split: split.into(),
            ratio,
            quad: ui.get_quad(),
            hide_outline: ui.get_hide_outline(),
            hide_details: ui.get_hide_details(),
            shelf: ui.get_shelf(),
            tabs: if ui.get_tabbed() {
                previous.tabs.clone()
            } else {
                None
            },
        }
    }
    fn apply(&self, ui: &mut Studio) {
        let tabs = self.tabs.as_ref().filter(|t| t.valid());
        ui.set_work_side(match self.work_side {
            1 | 2 | 4 | 5 => self.work_side,
            _ => 0,
        });
        ui.set_work_fraction(if (0.30..=0.72).contains(&self.work_fraction) {
            self.work_fraction
        } else {
            0.49
        });
        let [left, right] = self
            .column_ratios
            .map(|v| if (0.3..=0.7).contains(&v) { v } else { 0.5 });
        ui.set_left_ratio(left);
        ui.set_right_ratio(right);
        let [x, y, w, h] = self.float_bounds.unwrap_or([0.48, 0.22, 336., 410.]);
        ui.set_float_x(x.clamp(0., 1.));
        ui.set_float_y(y.clamp(0., 1.));
        ui.set_float_width(w.clamp(232., 760.));
        ui.set_float_height(h.clamp(316., 1400.));
        ui.set_tabbed(tabs.is_some());
        if let Some(t) = tabs {
            t.apply(ui);
        }
        ui.set_quad(self.quad);
        ui.set_shelf(self.shelf);
        ui.set_hide_outline(self.hide_outline);
        ui.set_hide_details(self.hide_details);
        // SplitView publishes measured sizes after layout. Seed the panel
        // bodies from the same persisted pane IDs for the very first frame.
        let sizes =
            xrack_runtime::decode_split_sizes(&["outline", "viewdock", "details"], &self.split);
        let width = |index: usize, min: f32| {
            f64::from(
                sizes
                    .as_ref()
                    .and_then(|s| s.get(index))
                    .copied()
                    .flatten()
                    .unwrap_or(230.)
                    .clamp(min, 480.),
            )
        };
        ui.invoke_seed_panes(width(0, 210.), width(2, 224.));
        ui.set_layout_state(self.split.clone());
        ui.set_stage_ratio(if (0.1..=1.).contains(&self.ratio) {
            self.ratio
        } else {
            0.
        });
    }
}

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Preferences {
    layout: Layout,
    pub(super) gizmo: super::tool_windows::Gizmo,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) blueprints: BTreeMap<String, super::logic::SceneMarks>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) function_versions: BTreeMap<String, Vec<xrack_ecs::Fields>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) material_functions: BTreeMap<String, xrack_ecs::Fields>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) plugin_presets: super::plugins::Presets,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) regions: BTreeMap<String, Vec<super::world::Bookmark>>,
    layouts: [Option<Layout>; 3],
    cameras: BTreeMap<String, [Option<CameraPose>; 4]>,
    pub(super) stars: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub(super) favorite_fields: BTreeSet<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) asset_pins: Vec<crate::workbench::Pin>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) tools: Vec<(u8, u8)>,
    tracks: BTreeMap<String, track::Track>,
    #[serde(skip)]
    original: Option<Vec<u8>>,
}
impl Preferences {
    fn read(data: &[u8]) -> io::Result<Self> {
        if let Ok((split, ratio)) = serde_json::from_slice::<(String, f64)>(data) {
            return Ok(Self {
                layout: Layout {
                    split,
                    ratio,
                    ..Default::default()
                },
                ..Default::default()
            });
        }
        serde_json::from_slice(data).map_err(io::Error::other)
    }
}
impl Editor {
    fn pref_bytes(&self) -> io::Result<Option<Vec<u8>>> {
        let path = self.draft_path().with_extension("layout");
        match path.symlink_metadata() {
            Ok(meta) if meta.is_file() && meta.len() <= LIMIT as u64 => fs::read(path).map(Some),
            Ok(_) => Err(invalid("布局文件无效或过大")),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }
    pub(super) fn read_layout(&mut self, ui: &mut Studio) {
        self.prefs = Preferences::default();
        match self.pref_bytes().and_then(|bytes| match bytes {
            None => Ok(Preferences::default()),
            Some(data) => Ok(Preferences {
                original: Some(data.clone()),
                ..Preferences::read(&data)?
            }),
        }) {
            Ok(prefs) => self.prefs = prefs,
            Err(e) => ui.set_notice(format!("布局未恢复 · {e}")),
        }
        self.restore_local_functions();
        self.restore_pins();
        self.prefs.layout.apply(ui);
    }
    pub(super) fn persist(&mut self, mut next: Preferences) -> io::Result<()> {
        let data = serde_json::to_vec(&next).map_err(io::Error::other)?;
        if data.len() > LIMIT {
            return Err(invalid("本地布局文件超出容量"));
        }
        if self.prefs.original.as_ref() == Some(&data) {
            return Ok(());
        }
        let path = self.draft_path().with_extension("layout");
        let mut tmp =
            tempfile::NamedTempFile::new_in(path.parent().ok_or_else(|| invalid("无布局目录"))?)?;
        tmp.write_all(&data)?;
        tmp.as_file().sync_all()?;
        if self.pref_bytes()? != self.prefs.original {
            return Err(invalid("工作区设置已被另一窗口修改，请重新打开项目"));
        }
        if self.prefs.original.is_none() {
            tmp.persist_noclobber(&path).map_err(|e| e.error)?;
        } else {
            tmp.persist(&path).map_err(|e| e.error)?;
        }
        next.original = Some(data);
        self.prefs = next;
        Ok(())
    }
    pub(super) fn store_layout(&mut self, ui: &Studio, split: &str, ratio: f64) -> io::Result<()> {
        let mut p = self.prefs.clone();
        p.layout = Layout::capture(ui, split, ratio, &p.layout);
        self.persist(p)
    }
    fn scene_key(&self) -> &str {
        &self.levels.catalog.names()[self.levels.index]
    }
    pub(super) fn star_key(&self, kind: i64, name: &str) -> String {
        if kind == 3 {
            format!("prefab/{}/{name}", self.scene_key())
        } else {
            format!("{kind}/{name}")
        }
    }
    pub(super) fn is_starred(&self, kind: i64, name: &str) -> bool {
        self.prefs.stars.contains(&self.star_key(kind, name))
    }
    pub(super) fn publish_preferences(&self, ui: &mut Studio) {
        let cameras = self.prefs.cameras.get(self.scene_key());
        ui.set_camera_marks(
            (0..4)
                .map(|i| super::Entry {
                    slot: i as i64,
                    key: i as i64,
                    label: (i + 1).to_string(),
                    chosen: cameras.is_some_and(|c| c[i].is_some()),
                })
                .collect(),
        );
        ui.set_profiles(
            self.prefs
                .layouts
                .iter()
                .enumerate()
                .map(|(i, l)| super::Entry {
                    slot: i as i64,
                    key: i as i64,
                    label: format!("布局 {}", i + 1),
                    chosen: l.is_some(),
                })
                .collect(),
        );
    }
    pub(super) fn preference(
        &mut self,
        ui: &mut Studio,
        request: &str,
        index: i64,
        split: &str,
    ) -> io::Result<&'static str> {
        if ui.get_player() || self.peer.is_some() || self.session.is_some() {
            return Err(invalid("请在本地编辑模式使用工作区设置"));
        }
        let i = usize::try_from(index).map_err(|_| invalid("无效编号"))?;
        let mut next = self.prefs.clone();
        let notice = match request {
            "save" if i < 3 => {
                next.layout = Layout::capture(ui, split, ui.get_stage_ratio(), &next.layout);
                next.layouts[i] = Some(next.layout.clone());
                "布局预设已保存"
            }
            "restore" if i < 3 => {
                next.layout = next.layouts[i]
                    .clone()
                    .ok_or_else(|| invalid("该布局还未保存"))?;
                "已恢复工作区布局"
            }
            "tabs" => {
                let mut layout = Layout::capture(ui, split, 0., &next.layout);
                layout.tabs = if ui.get_tabbed() {
                    None
                } else {
                    Some(docks::Tabs::default())
                };
                layout.shelf = false;
                layout.hide_outline = false;
                layout.hide_details = false;
                next.layout = layout;
                if ui.get_tabbed() {
                    "已恢复标准面板"
                } else {
                    "拖动面板标签可重排或移动到另一侧"
                }
            }
            "reset" => {
                next.layout = Layout::default();
                "已还原默认布局，保留个人预设"
            }
            "star" => {
                let cards = ui.get_content_items();
                let item = cards
                    .iter()
                    .find(|c| c.key == index)
                    .ok_or_else(|| invalid("请选择内容"))?;
                let key = self.star_key(item.kind, &item.name);
                if next.stars.remove(&key) {
                    "已取消收藏"
                } else {
                    next.stars.insert(key);
                    "已收藏"
                }
            }
            "mark" | "recall" | "clear" if i < 4 && self.preview => {
                let slot = &mut next.cameras.entry(self.scene_key().into()).or_default()[i];
                if request == "recall" {
                    let pose = slot.ok_or_else(|| invalid("按住 Ctrl / ⌘ 并按编号保存相机"))?;
                    if !self.camera.restore(pose) {
                        return Err(invalid("相机书签无效"));
                    }
                    self.camera_drag = None;
                    self.drag = None;
                    self.deck.center(self.camera.center());
                    return Ok("已恢复相机");
                }
                if request == "clear" {
                    *slot = None;
                    "书签已移除"
                } else {
                    *slot = Some(self.camera.pose());
                    "已保存当前场景的相机"
                }
            }
            _ => return Err(invalid("工作区操作不可用")),
        };
        self.persist(next)?;
        if matches!(request, "restore" | "reset" | "tabs") {
            self.prefs.layout.apply(ui);
            ui.invoke_apply_layout();
        }
        Ok(notice)
    }
}
