//! Selection and undo for multi-cell stamps. A drag can cross chunk seams.
use super::*;
use art::{Brush, Cell, Edit, Point, Tile, WorldMap};
use panel::{Diagram, PLUM};

pub(super) const CARD: u32 = 0x5000_0000;

pub(super) enum Revision {
    Insert(usize, String, Brush),
    Delete(usize),
    Label(usize, String),
}
#[derive(Default)]
pub(super) struct Stamps {
    pub shelf: tiled::Brushes,
    pub current: Option<usize>,
    pub holes: bool,
    pub area: Option<[Cell; 2]>,
    pub last: Option<Cell>,
}
impl Stamps {
    pub fn load(file: Option<&Path>, map: &WorldMap) -> Result<Self> {
        let shelf = file
            .map(|path| tiled::Brushes::load(path, map))
            .transpose()?
            .unwrap_or_default();
        Ok(Self {
            current: (!shelf.entries.is_empty()).then_some(0),
            shelf,
            ..Default::default()
        })
    }
    pub fn inverse(&mut self, change: &Revision) -> Result<Revision> {
        let list = &mut self.shelf.entries;
        self.area = None;
        self.last = None;
        match change {
            Revision::Insert(i, name, brush) if *i <= list.len() => {
                list.insert(*i, (name.clone(), brush.clone()));
                self.current = Some(*i);
                Ok(Revision::Delete(*i))
            }
            Revision::Delete(i) if *i < list.len() => {
                let (name, brush) = list.remove(*i);
                self.current = (!list.is_empty()).then_some((*i).min(list.len().saturating_sub(1)));
                Ok(Revision::Insert(*i, name, brush))
            }
            Revision::Label(i, name) if *i < list.len() => {
                let prior = std::mem::replace(&mut list[*i].0, name.clone());
                self.current = Some(*i);
                Ok(Revision::Label(*i, prior))
            }
            _ => Err("Unknown brush history entry".into()),
        }
    }
    pub fn selected(&self) -> Result<usize> {
        self.current
            .filter(|&i| i < self.shelf.entries.len())
            .ok_or_else(|| "Capture or select a brush first".into())
    }
    pub fn rename(&mut self, value: &str) -> Result<Revision> {
        let i = self.selected()?;
        let old = self.shelf.entries[i].0.clone();
        self.shelf.rename(i, value)?;
        Ok(Revision::Label(i, old))
    }
    pub fn capture(
        &mut self,
        phase: &str,
        cell: Cell,
        map: &WorldMap,
        layer: i32,
    ) -> Result<Option<Revision>> {
        if phase == "begin" {
            self.area = Some([cell, cell]);
        }
        let Some([start, end]) = &mut self.area else {
            return Ok(None);
        };
        *end = cell;
        if phase != "end" {
            return Ok(None);
        }
        let near = *start;
        self.area = None;
        let i = self.shelf.capture(map, layer, near, cell, self.holes)?;
        self.current = Some(i);
        Ok(Some(Revision::Delete(i)))
    }
    pub fn edges(
        &self,
        layout: art::Layout,
        mut project: impl FnMut(Point) -> Point,
        commands: &mut String,
    ) {
        let Some([a, b]) = self.area else { return };
        let size = (u64::from(a[0].abs_diff(b[0])) + 1) * (u64::from(a[1].abs_diff(b[1])) + 1);
        if size > 2048 {
            let mut p = layout.center(a);
            for key in [[b[0], a[1]], b, [a[0], b[1]], a] {
                let next = layout.center(key);
                line(commands, project(p), project(next));
                p = next;
            }
            return;
        }
        for y in a[1].min(b[1])..=a[1].max(b[1]) {
            for x in a[0].min(b[0])..=a[0].max(b[0]) {
                for (u, v) in layout.polygon([x, y]).edges() {
                    line(commands, project(u), project(v));
                }
            }
        }
    }
    pub fn paint(
        &mut self,
        map: &WorldMap,
        layer: i32,
        tool: usize,
        tile: u32,
        target: Cell,
        orientation: (i32, bool),
    ) -> Result<Vec<Edit>> {
        let blank = Brush {
            stamps: vec![([0; 2], (tool == 0).then_some(Tile::new(tile)))],
        };
        let brush = if tool == 14 {
            &self.shelf.entries[self.selected()?].1
        } else {
            &blank
        };
        let cells = match self.last {
            Some(previous) => map
                .layout
                .stroke(previous, target)?
                .into_iter()
                .skip(1)
                .collect(),
            None => vec![target],
        };
        if cells.len().saturating_mul(brush.stamps.len()) > 1_048_576 {
            return Err("Use a shorter brush stroke".into());
        }
        let mut out = Vec::new();
        for at in cells {
            out.extend(brush.stamp(map.layout, layer, at, orientation.0, orientation.1)?);
        }
        Ok(out)
    }
    pub fn cards(&self, diagram: &mut Diagram, first: usize, using: bool) {
        for (i, (name, brush)) in self.shelf.entries.iter().enumerate() {
            let n = i + first;
            diagram.block(
                CARD as usize + i,
                name,
                &format!("{} cells", brush.stamps.len()),
                [16. + (n % 4) as f32 * 194., 18. + (n / 4) as f32 * 68.],
                using && self.current == Some(i),
                PLUM,
            );
        }
    }
}
