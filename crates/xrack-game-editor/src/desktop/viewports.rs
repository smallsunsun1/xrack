//! Camera navigation is editor state. Only an explicit drag in a projection
//! or the main view can write to the map's undo history.
use super::{Editor, OrbitRig, Studio, WorldMap, dimensions, invalid, play};
use crate::studio_ui::Projection;
use std::io;

pub(super) struct Deck {
    planes: [OrbitRig; 3],
    pub speed: f64,
    pub track_origin: Option<OrbitRig>,
    active: usize,
}
impl Default for Deck {
    fn default() -> Self {
        let camera = OrbitRig::default();
        let mut planes = [
            camera.orthographic(1),
            camera.orthographic(2),
            camera.orthographic(0),
        ];
        for p in &mut planes[1..] {
            p.focus([0., 2., 0.]);
        }
        Self {
            planes,
            speed: 8.,
            active: 0,
            track_origin: None,
        }
    }
}
impl Deck {
    pub fn center(&mut self, at: [f64; 3]) {
        for lens in &mut self.planes {
            lens.focus(at);
        }
    }
    pub fn publish(
        &self,
        ui: &mut Studio,
        model: &xrack_runtime::VecModel<Projection>,
        selected: Option<[f64; 3]>,
    ) {
        ui.set_flight_speed(self.speed);
        ui.set_active_view(self.active as i64);
        if !ui.get_quad() {
            if !model.is_empty() {
                model.clear();
            }
            return;
        }
        let views = self.planes.iter().enumerate().map(|(i, c)| {
            let [ex, ey, ez] = c.eye();
            let [cx, cy, cz] = c.center();
            let [x, y] = selected.map_or([-100.; 2], |p| c.project(p));
            let [zero_x, zero_y] = c.project([0.; 3]).map(|v| v * 0.5);
            let px = c.pixels_per_unit() * 0.5;
            let units = 2_f64.powf((24. / px).log2().ceil());
            let step = px * units;
            Projection {
                step,
                scale: format!("{units} u"),
                zero_x,
                zero_y,
                grid_x: zero_x.rem_euclid(step),
                grid_y: zero_y.rem_euclid(step),
                slot: (i + 1) as i64,
                tag: ["Top   XZ", "Front   XY", "Side   ZY"][i].into(),
                ex,
                ey,
                ez,
                cx,
                cy,
                cz,
                height: c.height(),
                x: x / 2.,
                y: y / 2.,
            }
        });
        // Replacing the vector would remount the drag receiver between
        // pointer-down and pointer-up when the selection marker moves.
        for (i, view) in views.enumerate() {
            if i >= model.len() {
                model.push(view);
            } else if model.row(i).as_ref() != Some(&view) {
                model.set_row(i, view);
            }
        }
    }
}

impl Editor {
    pub(super) fn navigate_view(
        &mut self,
        verb: &str,
        slot: i64,
        a: [f64; 2],
        b: [f64; 2],
    ) -> io::Result<&'static str> {
        if self.session.is_some()
            || !self.preview
            || self.panels.mode != 0
            || !(0..=3).contains(&slot)
            || a.into_iter()
                .chain(b)
                .any(|n| !n.is_finite() || n.abs() > 1e5)
        {
            return Err(invalid("Return first 3D Editor viewport"));
        }
        self.deck.active = slot as usize;
        let speed = self.deck.speed;
        let view = if slot == 0 {
            &mut self.camera
        } else {
            &mut self.deck.planes[slot as usize - 1]
        };
        match verb {
            "look" if slot == 0 => {
                view.look(a);
                Ok("Right-drag to orbit · WASD Fly · Q / E Elevate · Scroll for speed")
            }
            "truck" => {
                view.truck(a);
                Ok("Pan view")
            }
            "dolly" => {
                let factor = if a[0] > 0. { 0.85 } else { 1. / 0.85 };
                if view.perspective() {
                    view.fly([0., 0., 1.], speed * 0.18 * a[0].signum());
                } else {
                    view.zoom(factor);
                }
                Ok("Viewport updated")
            }
            "fly" if slot == 0 => {
                if !view.perspective() {
                    view.look([0.; 2])
                }
                view.fly([a[0], a[1], b[0]], speed * b[1].clamp(0., 0.1));
                Ok("Fly mode · Release right button to finish")
            }
            "speed" if slot == 0 => {
                self.deck.speed = (speed * if a[0] > 0. { 2. } else { 0.5 }).clamp(0.5, 128.);
                Ok("Flight speed adjusted")
            }
            "quad" => {
                self.deck.active = 0;
                Ok("Views share selection. Drag in ortho view to move along the plane")
            }
            "reset-views" => {
                self.deck = Deck::default();
                Ok("Ortho view reset")
            }
            "plane-pick" | "plane-drag" if slot > 0 => {
                let camera = *view;
                self.edit_plane(camera, a, b, verb == "plane-drag")
            }
            "plane-cancel" => {
                self.drag = None;
                Ok("Cancel viewport drag")
            }
            _ => Err(invalid("Invalid viewport action")),
        }
    }
    fn edit_plane(
        &mut self,
        camera: OrbitRig,
        start: [f64; 2],
        end: [f64; 2],
        preview: bool,
    ) -> io::Result<&'static str> {
        self.drag = None;
        let id = play::pick(
            &self.pick_meshes,
            self.doc.current(),
            self.region(),
            &self.work.hidden,
            start,
            camera,
        )?;
        let delta = [end[0] - start[0], end[1] - start[1]];
        let group = self.targets(id);
        if delta[0].hypot(delta[1]) >= 4. {
            let [x, y, z] = camera.screen_delta(delta);
            let map = self.doc.current();
            let scale = dimensions(map).2;
            let spatial = map.transform3d(id)?.is_some();
            let d3 = [x, y, z].map(|v| v * self.gizmo().gain());
            let origin = map.world_pose(id)?.origin();
            let d3 = std::array::from_fn(|axis| {
                if !self.work.snap || d3[axis].abs() < 1e-10 {
                    return d3[axis];
                }
                let step = f64::from(self.gizmo().step(map.tile_size[axis / 2])) / scale;
                let p = [origin.x, origin.y, origin.z][axis];
                ((p + d3[axis]) / step).round() * step - p
            });
            let pos = map
                .objects
                .iter()
                .find(|p| p.id == id)
                .ok_or_else(|| invalid("Object not found"))?
                .at;
            let shift = std::array::from_fn(|axis| {
                let units = ([x, z][axis] * scale * self.gizmo().gain()).round();
                if !self.work.snap || units == 0. {
                    return units as i64;
                }
                let step = f64::from(self.gizmo().step(map.tile_size[axis]));
                let p = f64::from(pos[axis]);
                (((p + units) / step).round() * step - p) as i64
            });
            let lift = (y * self.gizmo().gain()).round() as i32;
            let move_all = |m: &mut WorldMap| {
                if spatial {
                    return super::spatial::translate(m, &group, d3);
                }
                if shift != [0; 2] {
                    m.move_subtrees(&group, shift)?;
                }
                super::lift_subtrees(&self.inspector, m, &group, lift)
            };
            if preview {
                let mut draft = map.clone();
                move_all(&mut draft)?;
                self.drag = Some((id, draft));
                return Ok("Release to apply plane transform");
            }
            if !spatial && lift == 0 {
                self.doc.translate(&group, shift)?;
            } else {
                self.doc.edit(move_all)?;
            }
        } else if preview {
            return Ok("Select object");
        }
        if !self.selected_set.contains(&id) {
            self.selected_set.clear();
            self.multiple = false;
        }
        self.selected = Some(id);
        self.linking = false;
        self.brush = None;
        Ok("Selection synced")
    }
}
