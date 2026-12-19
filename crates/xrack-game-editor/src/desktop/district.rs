//! Authoring overlay in Tiled source coordinates. Keep the editor's fit
//! transform separate from the streaming cell size used by the preview.
use super::{WorldMap, dimensions, invalid};
use std::{collections::BTreeMap, fmt::Write, io};
use xrack_ecs::{EntityRef, Inspection, Reflect};
use xrack_game::{
    partition::CELL_METERS,
    transit::{Junction, Lane, Mode},
};

fn read(map: &WorldMap, id: u32) -> io::Result<Junction> {
    match map.scene.components(id).and_then(|v| v.get("Junction")) {
        Some(fields) => Junction::from_fields(fields).map_err(io::Error::other),
        None => Ok(Junction::default()),
    }
}

pub(super) fn link(map: &mut WorldMap, a: u32, b: u32) -> io::Result<()> {
    if a == b || [a, b].iter().any(|&k| map.scene.parent_id(k).is_some()) {
        return Err(invalid("Select two different root objects as junctions"));
    }
    for id in [a, b] {
        let mut j = read(map, id)?;
        if id == a {
            if j.lanes
                .iter()
                .any(|l| l.to.id() == Some(b) && l.mode == Mode::Road)
            {
                return Err(invalid("Lane already exists"));
            }
            j.lanes.push(Lane {
                to: EntityRef::new(b),
                ..Default::default()
            });
        }
        let mut data = map.scene.components(id).cloned().unwrap_or_default();
        data.insert("Junction".into(), Inspection::collect(&j).stored);
        map.set_components(id, data)?;
    }
    Ok(())
}
pub(super) fn overlay(map: &WorldMap) -> (String, String) {
    let (w, h, scale) = dimensions(map);
    let screen = |[x, y]: [f64; 2]| {
        [
            360. + (x - w / 2.) * 20. / scale,
            240. + (y - h / 2.) * 20. / scale,
        ]
    };
    let mut cells = String::new();
    let mut lanes = String::new();
    let mut spacing = CELL_METERS;
    while spacing * 20. / scale < 16. {
        spacing *= 2.;
    }
    for axis in 0..2 {
        let mut a = [0.; 2];
        let mut b = [w, h];
        for i in 0..=([w, h][axis] / spacing) as u32 {
            a[axis] = f64::from(i) * spacing;
            b[axis] = a[axis];
            let [x, y] = screen(a);
            let [u, v] = screen(b);
            let _ = write!(cells, "M{x:.2} {y:.2} L{u:.2} {v:.2} ");
        }
    }
    let points: BTreeMap<_, _> = map
        .objects
        .iter()
        .map(|o| (o.id, screen(o.at.map(f64::from))))
        .collect();
    for (&id, &[x, y]) in &points {
        let Ok(node) = read(map, id) else { continue };
        for lane in node.lanes {
            if lane.closed {
                continue;
            }
            let Some(&[u, v]) = lane.to.id().and_then(|k| points.get(&k)) else {
                continue;
            };
            let len = (u - x).hypot(v - y);
            if len < 1. {
                continue;
            }
            let (dx, dy) = ((u - x) / len, (v - y) / len);
            let (px, py) = (x + (u - x) * 0.64, y + (v - y) * 0.64);
            let _ = write!(lanes, "M{x:.2} {y:.2} L{u:.2} {v:.2} ");
            for sign in [-1., 1.] {
                let (tx, ty) = (px - 9. * dx + sign * 5. * dy, py - 9. * dy - sign * 5. * dx);
                let _ = write!(lanes, "M{px:.2} {py:.2} L{tx:.2} {ty:.2} ");
            }
        }
    }
    (cells, lanes)
}

use xrack_game::{foliage::cell, partition::Cell};
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct CellRect {
    pub min: Cell,
    pub max: Cell,
}
impl CellRect {
    pub fn contains(self, at: Cell) -> bool {
        (0..2).all(|i| (self.min[i]..=self.max[i]).contains(&at[i]))
    }
    pub fn around(at: Cell, r: i64) -> Self {
        Self {
            min: at.map(|n| n - r),
            max: at.map(|n| n + r),
        }
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(super) enum Region {
    #[default]
    All,
    Only(CellRect),
    Except(CellRect),
    Camera(Cell, i64),
    Neighbors(Cell),
    Group {
        areas: [Option<CellRect>; 4],
        exclude: bool,
    },
}
impl super::Editor {
    pub(super) fn region(&self) -> Region {
        if self.session.is_some() || self.bench.solo.is_some() {
            return Region::All;
        }
        if self.work.isolate
            && let Some(p) = self
                .selected
                .and_then(|id| self.doc.current().objects.iter().find(|p| p.id == id))
        {
            return Region::Neighbors(cell(p.at));
        }
        match self.world_view.region {
            Region::Camera(_, r) => Region::Camera(self.source_cell(), r),
            other => other,
        }
    }
    pub(super) fn source_cell(&self) -> Cell {
        let map = self.doc.current();
        let (w, h, scale) = dimensions(map);
        let camera = self.camera_drag.unwrap_or(self.camera);
        let source = self.session.as_ref().and_then(|s| {
            s.scene
                .objects
                .iter()
                .find(|p| p.kind == "spawn")
                .and_then(|p| s.position(p.id))
        });
        let [x, z] = if let Some([x, _, z]) = source {
            [x, z]
        } else {
            let [x, _, z] = camera.center();
            camera.intersect_plane([360., 240.], 0.).unwrap_or([x, z])
        };
        cell([
            (x * scale + w / 2.).clamp(0., w - 1.) as u32,
            (z * scale + h / 2.).clamp(0., h - 1.) as u32,
        ])
    }
}
impl Region {
    pub fn contains(self, at: [u32; 2]) -> bool {
        self.includes(cell(at))
    }
    pub fn includes(self, at: Cell) -> bool {
        match self {
            Self::All => true,
            Self::Group { areas, exclude } => {
                areas.iter().flatten().any(|r| r.contains(at)) != exclude
            }
            Self::Only(rect) => rect.contains(at),
            Self::Except(rect) => !rect.contains(at),
            Self::Camera(origin, r) => CellRect::around(origin, r).contains(at),
            Self::Neighbors(origin) => CellRect::around(origin, 1).contains(at),
        }
    }
    pub fn draw(
        self,
        ui: &mut super::Studio,
        map: &WorldMap,
        preview: bool,
        camera: super::OrbitRig,
    ) {
        ui.set_isolated(matches!(self, Self::Neighbors(_)));
        let mut groups = BTreeMap::<Cell, (u32, u32)>::new();
        if matches!(self, Self::Neighbors(_)) {
            for o in map.objects.iter().filter(|p| !self.contains(p.at)) {
                groups.entry(cell(o.at)).or_insert((o.id, 0)).1 += 1;
            }
        }
        // The projected tile badges remain navigable even for distant objects.
        let (w, h, k) = dimensions(map);
        ui.set_distant(
            groups
                .into_iter()
                .map(|([i, j], (id, n))| {
                    let x = ((i as f64 + 0.5) * CELL_METERS - w / 2.) / k;
                    let z = ((j as f64 + 0.5) * CELL_METERS - h / 2.) / k;
                    let [x, y] = super::route_screen(preview, camera, [x, 0., z]);
                    crate::studio_ui::CellBadge {
                        x,
                        y,
                        object: id.into(),
                        count: n.into(),
                    }
                })
                .collect(),
        );
    }
}
