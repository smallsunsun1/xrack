//! A panel has one owner and one live component. Changing groups must not
//! duplicate the inspector, tree, focus state or drag receivers.
use super::{Editor, Layout, Studio, invalid};
use serde::{Deserialize, Serialize};
use std::io;

// A leaf owns its tabs. Splits only arrange the existing panel instances.
#[derive(Clone, Serialize, Deserialize)]
enum Tile {
    Leaf {
        ids: Vec<u8>,
        active: u8,
    },
    Split {
        vertical: bool,
        percent: u8,
        first: Box<Tile>,
        second: Box<Tile>,
    },
}
impl Tile {
    fn contains(&self, id: u8) -> bool {
        match self {
            Self::Leaf { ids, .. } => ids.contains(&id),
            Self::Split { first, second, .. } => first.contains(id) || second.contains(id),
        }
    }
    fn activate(&mut self, id: u8) {
        match self {
            Self::Leaf { ids, active } => {
                if !ids.contains(&id) {
                    ids.push(id);
                }
                *active = id;
            }
            Self::Split { first, second, .. } => {
                if second.contains(id) {
                    second.activate(id)
                } else {
                    first.activate(id)
                }
            }
        }
    }
    fn split(&mut self, id: u8, vertical: bool) -> io::Result<()> {
        match self {
            Self::Leaf { ids, .. } => {
                if ids.len() < 2 || !ids.contains(&id) {
                    return Err(invalid(
                        "Only one tab in this split, Split or merge another tab first",
                    ));
                }
                ids.retain(|&key| key != id);
                let other = ids[0];
                *self = Self::Split {
                    vertical,
                    percent: 50,
                    first: Box::new(Self::Leaf {
                        ids: std::mem::take(ids),
                        active: other,
                    }),
                    second: Box::new(Self::Leaf {
                        ids: vec![id],
                        active: id,
                    }),
                };
                Ok(())
            }
            Self::Split { first, second, .. } => {
                if first.contains(id) {
                    first.split(id, vertical)
                } else {
                    second.split(id, vertical)
                }
            }
        }
    }
    fn grow(&mut self, id: u8, amount: i16) {
        if let Self::Split {
            first,
            second,
            percent,
            ..
        } = self
        {
            let left = first.contains(id);
            let child = if left { first } else { second };
            if matches!(**child, Self::Leaf { .. }) {
                *percent =
                    (i16::from(*percent) + if left { amount } else { -amount }).clamp(30, 70) as u8;
            } else {
                child.grow(id, amount);
            }
        }
    }
    fn remove(self, id: u8) -> Option<Self> {
        match self {
            Self::Leaf { mut ids, active } => {
                ids.retain(|&v| v != id);
                let next = if active == id { *ids.first()? } else { active };
                Some(Self::Leaf { ids, active: next })
            }
            Self::Split {
                first,
                second,
                vertical,
                percent,
            } => match (first.remove(id), second.remove(id)) {
                (Some(a), Some(b)) => Some(Self::Split {
                    first: Box::new(a),
                    second: Box::new(b),
                    vertical,
                    percent,
                }),
                (a, b) => a.or(b),
            },
        }
    }
    fn check(&self, seen: &mut Vec<u8>) -> bool {
        match self {
            Self::Leaf { ids, active } => {
                seen.extend(ids);
                ids.contains(active)
            }
            Self::Split {
                first,
                second,
                percent,
                ..
            } => (30..=70).contains(percent) && first.check(seen) && second.check(seen),
        }
    }
    fn project(&self, rect: [f64; 4], out: &mut [crate::studio_ui::DockCell; 4]) {
        let [x, y, w, h] = rect;
        match self {
            Self::Leaf { active, .. } => {
                out[*active as usize] = crate::studio_ui::DockCell {
                    shown: true,
                    x,
                    y,
                    w,
                    h,
                }
            }
            Self::Split {
                first,
                second,
                vertical,
                percent,
            } => {
                let f = f64::from(*percent) * 0.01;
                if *vertical {
                    first.project([x, y, w, h * f], out);
                    second.project([x, y + h * f, w, h * (1. - f)], out);
                } else {
                    first.project([x, y, w * f, h], out);
                    second.project([x + w * f, y, w * (1. - f), h], out);
                }
            }
        }
    }
}
const TITLES: [&str; 4] = ["Outliner", "Content", "Details", "Material"];

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Tabs {
    #[serde(default)]
    floating: Vec<u8>,
    #[serde(default)]
    tile: Option<Tile>,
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
            tile: None,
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
    pub(super) fn has_floating(&self) -> bool {
        !self.floating.is_empty()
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
        if let Some(tile) = &self.tile {
            let mut seen = vec![];
            let mut expected = self.floating.clone();
            expected.sort_unstable();
            if !tile.check(&mut seen) {
                return false;
            }
            seen.sort_unstable();
            if seen != expected {
                return false;
            }
        }
        ids.sort_unstable();
        ids == [0, 1, 2, 3]
            && (0..2).all(|i| !self.groups[i].is_empty() || self.lower[i].is_empty())
    }
    fn move_tab(&mut self, id: u8, side: i64, at: f64) -> io::Result<usize> {
        let from = (0..5)
            .find(|&s| self.group(s).0.contains(&id))
            .ok_or_else(|| invalid("Unknown panel"))?;
        if from == 4 && (-6..=-2).contains(&side) {
            if side == -4 {
                self.tile = None;
            } else if side == -2 || side == -3 {
                let mut tree = self.tile.clone().unwrap_or_else(|| Tile::Leaf {
                    ids: self.floating.clone(),
                    active: id,
                });
                tree.split(id, side == -3)?;
                self.tile = Some(tree);
            } else if let Some(tree) = &mut self.tile {
                tree.grow(id, if side == -5 { -5 } else { 5 });
            }
            self.floating_active = Some(id);
            return Ok(4);
        }
        if side == -1 {
            if from == 4
                && let Some(t) = &mut self.tile
            {
                t.activate(id);
            }
            *self.group_mut(from).1 = Some(id);
            return Ok(if from == 4 { 4 } else { from % 2 });
        }
        if !(0..5).contains(&side) || !at.is_finite() {
            return Err(invalid("Invalid dock position"));
        }
        let to = side as usize;
        let mut pos = (at.clamp(0., 1.) * self.group(to).0.len() as f64).round() as usize;
        let (group, selected) = self.group_mut(from);
        let old = group
            .iter()
            .position(|v| *v == id)
            .ok_or_else(|| invalid("Tab moved"))?;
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
        if from == 4 && to != 4 {
            self.tile = self
                .tile
                .take()
                .and_then(|t| t.remove(id))
                .filter(|t| matches!(t, Tile::Split { .. }));
            if let (Some(tile), Some(active)) = (&mut self.tile, self.floating_active) {
                tile.activate(active);
            }
        } else if to == 4
            && let Some(tile) = &mut self.tile
        {
            tile.activate(id);
        }
        // Collapse an empty upper pane without losing the sibling's tab order.
        for i in 0..2 {
            if self.groups[i].is_empty() {
                self.groups[i] = std::mem::take(&mut self.lower[i]);
                self.active[i] = self.lower_active[i].take();
            }
        }
        if !self.valid() {
            return Err(invalid("Invalid panel layout"));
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
        let mut cells: [crate::studio_ui::DockCell; 4] = Default::default();
        if let Some(tile) = &self.tile {
            tile.project([0., 0., 1., 1.], &mut cells);
        }
        let mut w = 0.0_f64;
        let mut h = 0.0_f64;
        for cell in cells.iter().filter(|cell| cell.shown) {
            w = w.max(232. / cell.w);
            h = h.max(218. / cell.h + 74.);
        }
        ui.set_tile_min_w(w.ceil());
        ui.set_tile_min_h(h.ceil());
        let [tree, content, details, material] = cells;
        ui.set_tile_tree(tree);
        ui.set_tile_content(content);
        ui.set_tile_details(details);
        ui.set_tile_material(material);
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
            return Err(invalid("Enable tab docking first"));
        }
        let mut next = self.prefs.clone();
        let mut layout = Layout::capture(ui, split, ui.get_stage_ratio(), &next.layout);
        let tabs = layout
            .tabs
            .as_mut()
            .ok_or_else(|| invalid("Tab docking disabled"))?;
        let dest = tabs.move_tab(
            u8::try_from(id).map_err(|_| invalid("Invalid panel"))?,
            side,
            at,
        )?;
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
        Ok(if side < -1 && ui.get_tile_min_w() > 0. {
            "Choose active split by tab · Panels collapse into tabs when space is limited"
        } else {
            ""
        })
    }
}
