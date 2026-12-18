//! A panel has one owner and one live component. Changing groups must not
//! duplicate the inspector, tree, focus state or drag receivers.
use super::{Editor, Layout, Studio, invalid};
use serde::{Deserialize, Serialize};
use std::io;

const TITLES: [&str; 4] = ["大纲", "内容", "细节", "材质"];

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Tabs {
    #[serde(default)]
    floating: Vec<u8>,
    #[serde(default)]
    floating_active: Option<u8>,
    groups: [Vec<u8>; 2],
    active: [Option<u8>; 2],
    #[serde(default)]
    lower: [Vec<u8>; 2],
    #[serde(default)]
    lower_active: [Option<u8>; 2],
}

impl Default for Tabs {
    fn default() -> Self {
        Self {
            floating: Vec::new(),
            floating_active: None,
            groups: [vec![0, 1], vec![2, 3]],
            active: [Some(0), Some(2)],
            lower: Default::default(),
            lower_active: Default::default(),
        }
    }
}
impl Tabs {
    fn group(&self, side: usize) -> (&[u8], Option<u8>) {
        if side == 4 {
            (&self.floating, self.floating_active)
        } else if side < 2 {
            (&self.groups[side], self.active[side])
        } else {
            (&self.lower[side - 2], self.lower_active[side - 2])
        }
    }
    fn group_mut(&mut self, side: usize) -> (&mut Vec<u8>, &mut Option<u8>) {
        if side == 4 {
            (&mut self.floating, &mut self.floating_active)
        } else if side < 2 {
            (&mut self.groups[side], &mut self.active[side])
        } else {
            (&mut self.lower[side - 2], &mut self.lower_active[side - 2])
        }
    }
    pub fn valid(&self) -> bool {
        let mut ids = Vec::new();
        for side in 0..5 {
            let (group, active) = self.group(side);
            if !active.map_or(group.is_empty(), |id| group.contains(&id)) {
                return false;
            }
            ids.extend_from_slice(group);
        }
        ids.sort_unstable();
        ids == [0, 1, 2, 3]
            && (0..2).all(|i| !self.groups[i].is_empty() || self.lower[i].is_empty())
    }
    fn move_tab(&mut self, id: u8, side: i64, at: f64) -> io::Result<usize> {
        let from = (0..5)
            .find(|&s| self.group(s).0.contains(&id))
            .ok_or_else(|| invalid("未知面板"))?;
        if side == -1 {
            *self.group_mut(from).1 = Some(id);
            return Ok(if from == 4 { 4 } else { from % 2 });
        }
        if !(0..5).contains(&side) || !at.is_finite() {
            return Err(invalid("无效停靠位置"));
        }
        let to = side as usize;
        let mut pos = (at.clamp(0., 1.) * self.group(to).0.len() as f64).round() as usize;
        let (group, selected) = self.group_mut(from);
        let old = group
            .iter()
            .position(|v| *v == id)
            .ok_or_else(|| invalid("标签已移动"))?;
        group.remove(old);
        if *selected == Some(id) {
            *selected = group.get(old).or_else(|| group.last()).copied();
        }
        if from == to && old < pos {
            pos -= 1;
        }
        let (group, selected) = self.group_mut(to);
        group.insert(pos, id);
        *selected = Some(id);
        // Collapse an empty upper pane without losing the sibling's tab order.
        for i in 0..2 {
            if self.groups[i].is_empty() {
                self.groups[i] = std::mem::take(&mut self.lower[i]);
                self.active[i] = self.lower_active[i].take();
            }
        }
        if !self.valid() {
            return Err(invalid("无效的面板布局"));
        }
        Ok(if to == 4 { 4 } else { to % 2 })
    }
    pub fn apply(&self, ui: &mut Studio) {
        let entries = |side: usize| {
            self.group(side)
                .0
                .iter()
                .enumerate()
                .map(|(slot, &id)| super::super::Entry {
                    slot: slot as i64,
                    key: id.into(),
                    label: TITLES[id as usize].into(),
                    chosen: self.group(side).1 == Some(id),
                })
                .collect()
        };
        ui.set_left_active(self.active[0].map_or(-1, i64::from));
        ui.set_right_active(self.active[1].map_or(-1, i64::from));
        ui.set_float_tabs(entries(4));
        ui.set_float_active(self.floating_active.map_or(-1, i64::from));
        ui.set_left_tabs(entries(0));
        ui.set_right_tabs(entries(1));
        ui.set_lower_left_tabs(entries(2));
        ui.set_lower_right_tabs(entries(3));
        ui.set_lower_left(self.lower_active[0].map_or(-1, i64::from));
        ui.set_lower_right(self.lower_active[1].map_or(-1, i64::from));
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
