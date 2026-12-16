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
