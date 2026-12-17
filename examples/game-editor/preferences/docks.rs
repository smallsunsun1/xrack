//! A panel has one owner and one live component. Changing groups must not
//! duplicate the inspector, tree, focus state or drag receivers.
use super::{Editor, Layout, Studio, invalid};
use serde::{Deserialize, Serialize};
use std::io;

const TITLES: [&str; 4] = ["大纲", "内容", "细节", "材质"];

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Tabs {
    groups: [Vec<u8>; 2],
    active: [Option<u8>; 2],
}

impl Default for Tabs {
    fn default() -> Self {
        Self {
            groups: [vec![0, 1], vec![2, 3]],
            active: [Some(0), Some(2)],
        }
    }
}
impl Tabs {
    pub fn valid(&self) -> bool {
        let mut ids: Vec<_> = self.groups.iter().flatten().copied().collect();
        ids.sort_unstable();
        ids == [0, 1, 2, 3]
            && self
                .groups
                .iter()
                .zip(self.active)
                .all(|(group, active)| active.map_or(group.is_empty(), |id| group.contains(&id)))
    }
    fn move_tab(&mut self, id: u8, side: i64, at: f64) -> io::Result<usize> {
        let from = self
            .groups
            .iter()
            .position(|g| g.contains(&id))
            .ok_or_else(|| invalid("未知面板"))?;
        if side == -1 {
            self.active[from] = Some(id);
            return Ok(from);
        }
        if !(0..=1).contains(&side) || !at.is_finite() {
            return Err(invalid("无效停靠位置"));
        }
        let to = side as usize;
        let pos = (at.clamp(0., 1.) * self.groups[to].len() as f64).round() as usize;
        let old = self.groups[from]
            .iter()
            .position(|&v| v == id)
            .ok_or_else(|| invalid("标签已移动"))?;
        self.groups[from].remove(old);
        if self.active[from] == Some(id) {
            self.active[from] = self.groups[from]
                .get(old)
                .or_else(|| self.groups[from].last())
                .copied();
        }
        let pos = if from == to && old < pos {
            pos - 1
        } else {
            pos
        };
        self.groups[to].insert(pos, id);
        self.active[to] = Some(id);
        Ok(to)
    }

    pub fn apply(&self, ui: &mut Studio) {
        let entries = |side: usize| {
            self.groups[side]
                .iter()
                .enumerate()
                .map(|(slot, &id)| super::super::Entry {
                    slot: slot as i64,
                    key: id.into(),
                    label: TITLES[id as usize].into(),
                    chosen: self.active[side] == Some(id),
                })
                .collect()
        };
        ui.set_left_active(self.active[0].map_or(-1, i64::from));
        ui.set_right_active(self.active[1].map_or(-1, i64::from));
        ui.set_left_tabs(entries(0));
        ui.set_right_tabs(entries(1));
    }
}

impl Editor {
    pub(crate) fn dock_panel(
        &mut self,
        ui: &mut Studio,
        id: i64,
        side: i64,
        at: f64,
        split: &str,
    ) -> io::Result<&'static str> {
        if self.peer.is_some() || self.session.is_some() || !ui.get_tabbed() || ui.get_player() {
            return Err(invalid("请先启用标签停靠"));
        }
        let mut next = self.prefs.clone();
        let mut layout = Layout::capture(ui, split, ui.get_stage_ratio(), &next.layout);
        let tabs = layout
            .tabs
            .as_mut()
            .ok_or_else(|| invalid("未启用标签停靠"))?;
        let dest = tabs.move_tab(u8::try_from(id).map_err(|_| invalid("无效面板"))?, side, at)?;
        if dest == 0 && layout.hide_outline {
            layout.hide_outline = false;
            layout.ratio = 0.;
        }
        if dest == 1 && layout.hide_details {
            layout.hide_details = false;
            layout.ratio = 0.;
        }
        next.layout = layout;
        self.persist(next)?;
        self.prefs.layout.apply(ui);
        Ok("拖动面板标签可重排或移动到另一侧")
    }
}
