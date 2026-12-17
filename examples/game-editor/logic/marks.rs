//! Local editor metadata. Scene files, compiled actors and game saves never
//! receive canvas state or debugger settings.
use super::{Editor, Projection, invalid};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};
use studio_ui::Studio;
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Watch {
    pub owner: String,
    pub path: String,
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Marks {
    pub positions: BTreeMap<String, (i64, i64)>,
    pub stops: BTreeSet<String>,
    pub watches: Vec<Watch>,
}
pub(crate) type SceneMarks = BTreeMap<u32, Marks>;

// Use the enclosing entry, branch path and sibling occurrence of a named
// operation. Line numbers, whitespace and input expressions can change.
pub(super) fn anchors(doc: &Projection) -> Vec<String> {
    let mut counters = BTreeMap::<String, usize>::new();
    let mut paths = Vec::with_capacity(doc.nodes.len());
    let mut keys = Vec::with_capacity(doc.nodes.len());
    for n in &doc.nodes {
        let Some((parent, pin)) = n.parent else {
            let name = n.port.as_deref().unwrap_or("tick");
            paths.push(name.to_owned());
            keys.push(name.to_owned());
            continue;
        };
        let path = if pin == 0 {
            paths[parent].clone()
        } else {
            format!("{}/{pin}", keys[parent])
        };
        let name = if let Some(field) = &n.access {
            format!("field/{}/{}/{}", field.write, field.owner, field.path)
        } else if let Some(port) = &n.port {
            format!("call/{port}")
        } else if let Some(local) = n.outputs.first() {
            format!("let/{local}")
        } else if n.branch() {
            "if".into()
        } else {
            doc.text[n.range.clone()]
                .split('(')
                .next()
                .unwrap_or_default()
                .split_whitespace()
                .collect()
        };
        let prefix = format!("{path}/{name}");
        let index = counters.entry(prefix.clone()).or_default();
        keys.push(format!("{prefix}#{index}"));
        *index += 1;
        paths.push(path);
    }
    keys
}
impl Editor {
    pub(crate) fn scene_marks(&self, index: usize) -> Option<&SceneMarks> {
        self.prefs
            .blueprints
            .get(&self.levels.catalog.names()[index])
    }
    pub(super) fn edit_marks(
        &mut self,
        ui: &Studio,
        action: &str,
        key: usize,
        delta: [f64; 2],
    ) -> io::Result<&'static str> {
        let canvas = &self.panels.xr;
        let id = self.selected.ok_or_else(|| invalid("请选择对象"))?;
        let doc = canvas.doc.as_ref().ok_or_else(|| invalid("请先检查源码"))?;
        let mut prefs = self.prefs.clone();
        let scene = self.levels.catalog.names()[self.levels.index].clone();
        let objects = prefs.blueprints.entry(scene.clone()).or_default();
        let temporary = self.doc.current().objects.iter().all(|obj| obj.id != id);
        let mut transient = self
            .session
            .as_ref()
            .and_then(|s| s.transient_marks.get(&id))
            .cloned()
            .unwrap_or_default();
        let marks = if temporary {
            &mut transient
        } else {
            objects.entry(id).or_default()
        };
        let result = match action {
            "xr-watch" => {
                let entries = ui.get_xr_fields();
                let row = entries
                    .get(key)
                    .filter(|_| ui.get_xr_mode() == 0 && ui.get_xr_palette())
                    .ok_or_else(|| invalid("请先选择组件字段"))?;
                let watch = Watch {
                    owner: row.owner.clone(),
                    path: row.path.clone(),
                };
                if let Some(i) = marks.watches.iter().position(|w| w == &watch) {
                    marks.watches.remove(i);
                    "已取消字段监视"
                } else {
                    if marks.watches.len() >= 3 {
                        return Err(invalid("每个对象最多同时监视三个字段，点击 ★ 可取消"));
                    }
                    marks.watches.push(watch);
                    "已监视字段，下一次调用完成后将记录帧末值"
                }
            }
            "xr-layout" => {
                marks.positions.clear();
                "已恢复自动排列"
            }
            "xr-select" => {
                let n = doc.node(key)?;
                let (x, y) = canvas.position(key, n);
                if !delta.iter().all(|v| v.is_finite()) {
                    return Err(invalid("坐标无效"));
                }
                let position = (
                    (x + delta[0].clamp(-9600., 9600.) as i64).clamp(4, 9400),
                    (y + delta[1].clamp(-9600., 9600.) as i64).clamp(4, 9450),
                );
                marks.positions.insert(doc.anchors[key].clone(), position);
                "节点布局已更新"
            }
            "xr-clear-breaks" => {
                marks.stops.clear();
                "已清除此对象的断点"
            }
            "xr-break" => {
                if !ui.get_xr_attached() {
                    return Err(invalid("请先添加蓝图到对象"));
                }
                let anchor = &doc.anchors[canvas.selected];
                if marks.stops.remove(anchor) {
                    "已移除断点"
                } else {
                    marks.stops.insert(anchor.clone());
                    "已设置断点，命中后在当前模拟帧结束时暂停"
                }
            }
            _ => return Err(invalid("未知蓝图设置")),
        };
        if temporary {
            if let Some(s) = self.session.as_mut() {
                s.transient_marks.insert(id, transient);
            }
            return Ok(result);
        }
        if marks.positions.is_empty() && marks.stops.is_empty() && marks.watches.is_empty() {
            objects.remove(&id);
        }
        if objects.is_empty() {
            prefs.blueprints.remove(&scene);
        }
        if self.peer.is_some() {
            // Collaborative layouts are local to this editor session.
            self.prefs = prefs;
        } else {
            self.persist(prefs)?;
        }
        Ok(result)
    }
}
