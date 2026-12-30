//! Reusable object-layer tools. A pointer drag becomes one undo item.
use super::*;
use art::{Landmark, MapLayer, ObjectShape as Shape, Point, Tile, WorldIndex};
use panel::{MINT, WARM};

#[derive(Default)]
pub(super) struct Board {
    pub id: Option<u32>,
    pub samples: Vec<Point>,
    drag: Option<(Point, Landmark)>,
    preview: Option<Landmark>,
    pub mask: u8,
}

impl Board {
    fn current<'a>(&self, index: &'a WorldIndex) -> Option<&'a Landmark> {
        index.landmarks.iter().find(|o| Some(o.id) == self.id)
    }
    pub fn cancel(&mut self) {
        self.preview = None;
        self.drag = None;
    }
    pub fn replace(&mut self, index: &WorldIndex, v: Option<Landmark>) -> Result<Vec<Landmark>> {
        let mut next = index.clone();
        if let Some(obj) = &v {
            if let Some(existing) = next.landmarks.iter_mut().find(|p| p.id == obj.id) {
                *existing = obj.clone();
            } else {
                next.landmarks.push(obj.clone());
            }
        } else {
            let id = self.id.ok_or("Choose a map object first")?;
            next.landmarks.retain(|o| o.id != id);
        }
        next.world()?;
        self.id = v.map(|o| o.id);
        self.cancel();
        Ok(next.landmarks)
    }
    fn fresh(&self, index: &WorldIndex, layer: i32, at: Point, shape: Shape) -> Result<Landmark> {
        let id = index
            .landmarks
            .iter()
            .map(|o| o.id)
            .max()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or("Object ID overflow")?;
        Ok(Landmark {
            id,
            shape,
            at,
            layer,
            name: format!("Object {id}"),
            size: [0.; 2],
            angle: 0.,
            class: String::new(),
            projection: Default::default(),
            properties: Default::default(),
            visible: true,
            template: None,
        })
    }
    pub fn finish(
        &mut self,
        index: &WorldIndex,
        layer: i32,
        polygon: bool,
    ) -> Result<Vec<Landmark>> {
        let start = *self.samples.first().ok_or("Draw a path first")?;
        let points = self.samples.iter().map(|&a| difference(a, start)).collect();
        let shape = if polygon {
            Shape::Polygon(points)
        } else {
            Shape::Polyline(points)
        };
        let item = self.fresh(index, layer, start, shape)?;
        let v = self.replace(index, Some(item))?;
        self.samples.clear();
        Ok(v)
    }
    pub fn stroke(
        &mut self,
        index: &WorldIndex,
        layer: i32,
        tool: usize,
        at: Point,
        brush: u32,
        phase: &str,
    ) -> Result<Option<Vec<Landmark>>> {
        if tool == 20 || tool == 21 {
            if phase == "begin" {
                self.samples.push(at);
            }
            return Ok(None);
        }
        if phase == "begin" {
            let next = match tool {
                18 => {
                    let selected = index
                        .landmarks
                        .iter()
                        .rev()
                        .find(|o| {
                            o.visible && o.layer == layer && o.hit(at, [0.; 2], &index.palette, 6.)
                        })
                        .cloned();
                    self.id = selected.as_ref().map(|s| s.id);
                    let Some(item) = selected else {
                        self.cancel();
                        return Ok(None);
                    };
                    item
                }
                19 => self.fresh(index, layer, at, Shape::Rectangle)?,
                22 => {
                    let mut item = self.fresh(index, layer, at, Shape::Tile(Tile::new(brush)))?;
                    item.size = index
                        .palette
                        .get(&brush)
                        .and_then(|v| v.extent)
                        .unwrap_or(index.layout.size);
                    item
                }
                _ => return Err("Unknown object operation".into()),
            };
            self.drag = Some((at, next));
        }
        if let Some((start, item)) = &self.drag {
            let mut moved = item.clone();
            if tool == 19 {
                moved.at = [at[0].min(start[0]), at[1].min(start[1])];
                moved.size = difference(*start, at).map(|v| v.abs().max(1.));
            } else {
                moved.at = translate(moved.at, difference(at, *start));
            }
            self.preview = Some(moved.clone());
            if phase == "end" {
                return self.replace(index, Some(moved)).map(Some);
            }
        }
        Ok(None)
    }
    pub fn change(
        &mut self,
        index: &WorldIndex,
        key: &str,
        text: &str,
    ) -> Result<Option<Vec<Landmark>>> {
        if key == "object-id" {
            let id = text.parse::<u32>().map_err(err)?;
            if !index.landmarks.iter().any(|v| v.id == id) {
                return Err("Unknown object ID".into());
            }
            self.id = Some(id);
            return Ok(None);
        }
        let mut item = self.current(index).cloned().ok_or("Select a map object")?;
        match key {
            "object-name" => item.name = text.to_owned(),
            "object-class" => item.class = text.to_owned(),
            "object-at" => item.at = serde_json::from_str(text).map_err(err)?,
            "object-size" => item.size = serde_json::from_str(text).map_err(err)?,
            "object-rotation" => item.angle = fields::number(text, -360000., 360000.)?.to_radians(),
            "object-visible" => item.visible = text.parse().map_err(err)?,
            "object-shape" => item.shape = serde_json::from_str(text).map_err(err)?,
            "object-data" => item.properties = serde_json::from_str(text).map_err(err)?,
            _ => return Err("Unknown object field".into()),
        }
        self.replace(index, Some(item)).map(Some)
    }
    pub fn overlay(
        &self,
        index: &WorldIndex,
        layer: &MapLayer,
        project: impl Fn(Point) -> Point,
        dots: &mut Vec<StrokeDot>,
        path: &mut String,
    ) {
        let mut dot = |at: Point, tone| {
            let [x, y] = project(at);
            dots.push(StrokeDot {
                x: x.into(),
                y: y.into(),
                radius: 4.,
                tone: Color(tone),
            });
        };
        for o in index
            .landmarks
            .iter()
            .filter(|s| s.layer == layer.key && (s.visible || Some(s.id) == self.id))
            .chain(self.preview.iter())
            .take(8192)
        {
            if self
                .preview
                .as_ref()
                .is_some_and(|p| p.id == o.id && !std::ptr::eq(p, o))
            {
                continue;
            }
            dot(o.at, if self.id == Some(o.id) { WARM } else { MINT });
            for (a, b) in o.segments([0.; 2], &index.palette) {
                line(path, project(a), project(b));
            }
        }
        for &v in &self.samples {
            dot(v, WARM);
        }
        for pair in self.samples.windows(2) {
            line(path, project(pair[0]), project(pair[1]));
        }
    }
    pub fn fields(&self, index: &WorldIndex) -> Vec<FormValue> {
        let mut v = vec![field("object-id", "Object ID", self.id.unwrap_or(0))];
        if let Some(o) = self.current(index) {
            v.extend([
                field("object-name", "Name", &o.name),
                field("object-class", "Class", &o.class),
                field("object-visible", "Visible", o.visible),
                field("object-at", "Position", fields::point(o.at)),
                field("object-size", "Size", fields::point(o.size)),
                field("object-rotation", "Angle", o.angle.to_degrees()),
                field("object-shape", "Geometry", pose::json(&o.shape)),
                field("object-data", "Properties", pose::json(&o.properties)),
            ]);
        }
        v
    }
}
