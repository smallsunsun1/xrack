//! Pointer-based spline editing for tile-backed terrain.
use super::*;
use art::{Control, Point, Strip};

pub(super) const PATH_ID: u32 = 0x40000000;
#[derive(Clone, Default)]
pub(super) struct Sketch {
    pub draft: Option<Strip>,
    pub original: Option<usize>,
    selected: Option<usize>,
    moving: bool,
    pub changed: bool,
}
impl Sketch {
    pub fn new(layer: i32, tile: u32, width: f32) -> Self {
        Self {
            draft: Some(Strip {
                decorations: vec![],
                layer,
                border: tile,
                fill: None,
                path: art::Path {
                    keys: vec![],
                    closed: false,
                },
                repeat: width,
                tolerance: 0.6,
                solid: false,
                occludes: false,
            }),
            ..Default::default()
        }
    }
    pub fn edit(index: usize, path: &Strip) -> Self {
        Self {
            draft: Some(path.clone()),
            original: Some(index),
            ..Default::default()
        }
    }
    pub fn point(&mut self, phase: &str, at: Point, zoom: f32, width: f32) -> Result<()> {
        let Some(strip) = self.draft.as_mut() else {
            return Err("Start a spline first".into());
        };
        let keys = &mut strip.path.keys;
        if phase == "begin" {
            let found = keys.iter().position(|k| {
                let [x, y] = difference(k.at, at);
                x.hypot(y) * zoom <= 9.
            });
            self.moving = found.is_some();
            if let Some(i) = found {
                self.selected = Some(i);
            } else {
                if keys.len() >= 2048 {
                    return Err("Spline key limit reached".into());
                }
                self.selected = Some(keys.len());
                let width = keys.last().map_or(width, |k| k.width);
                keys.push(Control {
                    at,
                    incoming: [0.; 2],
                    outgoing: [0.; 2],
                    width,
                });
            }
        } else if phase == "move"
            && let Some(i) = self.selected
        {
            let key = &mut keys[i];
            if self.moving {
                key.at = at;
            } else {
                key.outgoing = difference(at, key.at);
                key.incoming = scale(key.outgoing, -1.);
            }
        }
        self.changed = true;
        Ok(())
    }
    pub fn commands(&self, project: impl Fn(Point) -> Point, path: &mut String) -> Vec<StrokeDot> {
        let mut dots = vec![];
        let Some(strip) = &self.draft else {
            return dots;
        };
        for (index, key) in strip.path.keys.iter().enumerate() {
            let [x, y] = project(key.at);
            if index == 0 {
                let _ = write!(path, "M{x} {y} ");
            } else {
                let last = &strip.path.keys[index - 1];
                let [a, b] = project(translate(last.at, last.outgoing));
                let [c, d] = project(translate(key.at, key.incoming));
                let _ = write!(path, "C{a} {b} {c} {d} {x} {y} ");
            }
            dots.push(StrokeDot {
                x: x.into(),
                y: y.into(),
                radius: 5.,
                tone: Color(if self.selected == Some(index) {
                    panel::WARM
                } else {
                    panel::MINT
                }),
            });
        }
        if let Some(i) = self.selected {
            let key = &strip.path.keys[i];
            for delta in [key.incoming, key.outgoing] {
                let p = project(translate(key.at, delta));
                line(path, project(key.at), p);
                dots.push(StrokeDot {
                    x: p[0].into(),
                    y: p[1].into(),
                    radius: 3.,
                    tone: Color(panel::BLUE),
                });
            }
        }
        dots
    }
    pub fn properties(&self) -> Vec<FormValue> {
        let Some(s) = &self.draft else {
            return vec![];
        };
        let mut rows = vec![];
        if let Some(i) = self.selected {
            let key = &s.path.keys[i];
            rows.push(field(
                "path-width",
                format!("Point {}  ·  width", i + 1),
                key.width,
            ));
            rows.push(field("path-at", "Position", fields::point(key.at)));
            rows.push(field(
                "path-in",
                "Incoming tangent",
                fields::point(key.incoming),
            ));
            rows.push(field(
                "path-out",
                "Outgoing tangent",
                fields::point(key.outgoing),
            ));
        }
        rows.extend([
            field("path-details", "Decorations", pose::json(&s.decorations)),
            field("path-period", "Texture repeat distance", s.repeat),
            field("path-tolerance", "Curve tolerance", s.tolerance),
            field("path-solid", "Solid boundary", s.solid),
            field("path-shadow", "Cast shadows", s.occludes),
        ]);
        rows
    }
    pub fn property(&mut self, name: &str, value: &str) -> Result<()> {
        let s = self.draft.as_mut().ok_or("No spline")?;
        match name {
            "path-details" => s.decorations = serde_json::from_str(value).map_err(err)?,
            "path-period" => s.repeat = fields::number(value, 0.01, 1e5)?,
            "path-tolerance" => s.tolerance = fields::number(value, 0.01, 100.)?,
            "path-solid" => s.solid = value.parse().map_err(err)?,
            "path-shadow" => s.occludes = value.parse().map_err(err)?,
            _ => {
                let target = &mut s.path.keys[self.selected.ok_or("Select a point")?];
                match name {
                    "path-width" => target.width = fields::number(value, 0.01, 1e5)?,
                    "path-at" => target.at = serde_json::from_str(value).map_err(err)?,
                    "path-in" => target.incoming = serde_json::from_str(value).map_err(err)?,
                    "path-out" => target.outgoing = serde_json::from_str(value).map_err(err)?,
                    _ => return Err("Invalid spline property".into()),
                }
            }
        }
        self.changed = true;
        Ok(())
    }
    pub fn remove(&mut self) {
        if let (Some(s), Some(i)) = (&mut self.draft, self.selected.take()) {
            s.path.keys.remove(i);
            self.changed = true;
        }
    }
}
