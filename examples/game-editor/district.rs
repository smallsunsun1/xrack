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
        return Err(invalid("请选择两个不同的根对象作为路口"));
    }
    for id in [a, b] {
        let mut j = read(map, id)?;
        if id == a {
            if j.lanes
                .iter()
                .any(|l| l.to.id() == Some(b) && l.mode == Mode::Road)
            {
                return Err(invalid("这条车道已存在"));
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

/// Authoring keeps full documents and only expands nearby source cells to
/// detailed viewport rows. Changing focus does not affect the play world.
#[derive(Clone, Copy)]
pub(super) struct Region(Option<[u32; 2]>);
fn cell(at: [u32; 2]) -> [u32; 2] {
    at.map(|a| a / CELL_METERS as u32)
}
impl super::Editor {
    pub(super) fn region(&self) -> Region {
        Region(if self.work.isolate && self.session.is_none() {
            self.selected
                .and_then(|id| self.doc.current().objects.iter().find(|p| p.id == id))
                .map(|p| cell(p.at))
        } else {
            None
        })
    }
}
impl Region {
    pub fn contains(self, at: [u32; 2]) -> bool {
        self.0.is_none_or(|origin| {
            cell(at)
                .into_iter()
                .zip(origin)
                .all(|(a, b)| a.abs_diff(b) <= 1)
        })
    }
    pub fn draw(
        self,
        ui: &mut super::Studio,
        map: &WorldMap,
        preview: bool,
        camera: super::OrbitRig,
    ) {
        ui.set_isolated(self.0.is_some());
        let mut groups = BTreeMap::<[u32; 2], (u32, u32)>::new();
        if self.0.is_some() {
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
                    let x = ((f64::from(i) + 0.5) * CELL_METERS - w / 2.) / k;
                    let z = ((f64::from(j) + 0.5) * CELL_METERS - h / 2.) / k;
                    let [x, y] = super::route_screen(preview, camera, [x, 0., z]);
                    studio_ui::CellBadge {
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
