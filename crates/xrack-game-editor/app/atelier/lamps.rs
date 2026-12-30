//! Lamp edits are transactional. A preview drag never mutates baked data.
use super::*;
use art::{Lamp, LampShape, LightRig, Point, Radiance};

pub(super) enum Change {
    Ambient(Radiance),
    Replace(usize, Lamp),
    Insert(usize, Lamp),
    Remove(usize),
}
impl Change {
    fn apply(&self, rig: &mut LightRig) -> Result<Self> {
        let lamps = &mut rig.lamps;
        match self {
            Change::Ambient(color) => {
                Ok(Self::Ambient(std::mem::replace(&mut rig.ambient, *color)))
            }
            Change::Replace(i, lamp) if *i < lamps.len() => Ok(Self::Replace(
                *i,
                std::mem::replace(&mut lamps[*i], lamp.clone()),
            )),
            Change::Insert(i, lamp) if *i <= lamps.len() => {
                lamps.insert(*i, lamp.clone());
                Ok(Self::Remove(*i))
            }
            Change::Remove(i) if *i < lamps.len() => Ok(Self::Insert(*i, lamps.remove(*i))),
            _ => Err("Select a valid light".into()),
        }
    }
}
#[derive(Default)]
pub(super) struct Editor {
    selected: usize,
    previous: Option<usize>,
    draft: Option<Lamp>,
    offset: Point,
}
impl Editor {
    pub fn cancel(&mut self) {
        if let Some(i) = self.previous.take() {
            self.selected = i;
        }
        self.draft = None;
    }
    pub fn commit(&mut self, rig: &mut LightRig, change: &Change, pages: usize) -> Result<Change> {
        let undo = change.apply(rig)?;
        if let Err(error) = rig.validate(pages) {
            undo.apply(rig)?;
            return Err(error);
        }
        if let Change::Insert(i, _) | Change::Replace(i, _) = change {
            self.selected = *i;
        }
        self.selected = self.selected.min(rig.lamps.len().saturating_sub(1));
        self.draft = None;
        Ok(undo)
    }
    pub fn subject(&self, rig: &LightRig) -> (i64, &'static str) {
        let Some(lamp) = self.draft.as_ref().or_else(|| rig.lamps.get(self.selected)) else {
            return (0, "none");
        };
        let kind = match &lamp.shape {
            LampShape::Point => "point",
            LampShape::Spot { .. } => "spot",
            LampShape::Sprite { .. } => "sprite",
            LampShape::Sun { .. } => "sun",
            LampShape::Freeform(..) => "freeform",
        };
        (self.selected as i64 + 1, kind)
    }
    pub fn delete(&self) -> Change {
        Change::Remove(self.selected)
    }
    pub fn stroke(
        &mut self,
        phase: &str,
        p: Point,
        zoom: f32,
        rig: &LightRig,
    ) -> Result<Option<Change>> {
        if phase == "begin" {
            self.previous = Some(self.selected);
            self.draft = None;
            let existing = rig
                .lamps
                .iter()
                .enumerate()
                .filter_map(|(i, l)| {
                    let [x, y] = difference(l.position, p);
                    let distance = x.hypot(y) * zoom;
                    (distance <= 12.).then_some((distance, i))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, i)) = existing {
                self.selected = i;
                self.offset = difference(rig.lamps[i].position, p);
                self.draft = Some(rig.lamps[i].clone());
            } else {
                self.offset = [0.; 2];
                self.selected = rig.lamps.len();
                let mut lamp = Lamp::point(p, 140. / zoom, [1.5, 0.71, 0.29]);
                lamp.softness = 6. / zoom;
                self.draft = Some(lamp);
            }
        }
        if let Some(lamp) = &mut self.draft {
            lamp.position = translate(p, self.offset);
            lamp.validate()?;
        }
        if phase != "end" {
            return Ok(None);
        }
        self.previous = None;
        let Some(lamp) = self.draft.take() else {
            return Ok(None);
        };
        Ok(if self.selected == rig.lamps.len() {
            Some(Change::Insert(self.selected, lamp))
        } else if rig.lamps.get(self.selected) == Some(&lamp) {
            None
        } else {
            Some(Change::Replace(self.selected, lamp))
        })
    }
    pub fn preview(&self, lights: &mut Vec<Lamp>) {
        let Some(lamp) = &self.draft else { return };
        if let Some(current) = lights.get_mut(self.selected) {
            current.position = lamp.position;
        } else if lights.len() < 16384 {
            lights.push(lamp.clone());
        }
    }
    pub fn controls(&self, rig: &LightRig, output: &mut Vec<FormValue>) {
        let mut rows = vec![field("light-ambient", "Ambient RGB", json(rig.ambient))];
        if let Some(l) = self.draft.as_ref().or_else(|| rig.lamps.get(self.selected)) {
            rows.extend([
                field(
                    "light-position",
                    "Light position",
                    fields::point(l.position),
                ),
                field("light-color", "Linear RGB", json(l.color)),
                field("light-power", "Intensity", l.intensity),
                field("light-radius", "Range", l.radius),
                field("light-height", "Elevation", l.elevation),
                field("light-softness", "Softness", l.softness),
                field("light-shadow", "Shadows", l.shadows),
                field("light-mask", "Channels", l.mask),
                field("light-blend", "Blend", json(l.blend)),
                field("light-shape", "Shape", json(&l.shape)),
            ]);
        }
        rows.append(output);
        *output = rows;
    }
    pub fn edit(&mut self, rig: &LightRig, name: &str, value: &str) -> Result<Change> {
        let parse = |s: &str| serde_json::from_str::<f32>(s).map_err(err);
        if name == "light-ambient" {
            return Ok(Change::Ambient(serde_json::from_str(value).map_err(err)?));
        }
        let mut light = rig
            .lamps
            .get(self.selected)
            .cloned()
            .ok_or("Select or place a light")?;
        match name {
            "light-position" => light.position = serde_json::from_str(value).map_err(err)?,
            "light-color" => light.color = serde_json::from_str(value).map_err(err)?,
            "light-power" => light.intensity = parse(value)?,
            "light-radius" => light.radius = parse(value)?,
            "light-height" => light.elevation = parse(value)?,
            "light-softness" => light.softness = parse(value)?,
            "light-shadow" => light.shadows = value.parse().map_err(err)?,
            "light-mask" => light.mask = value.parse().map_err(err)?,
            "light-blend" => light.blend = typed(value)?,
            "light-shape" => light.shape = typed(value)?,
            _ => return Err("Unknown lighting control".into()),
        }
        light.validate()?;
        Ok(Change::Replace(self.selected, light))
    }
    pub fn overlay(
        &self,
        values: &[Lamp],
        project: impl Fn(Point) -> Point,
        dots: &mut Vec<StrokeDot>,
        path: &mut String,
    ) {
        for (i, l) in values.iter().enumerate() {
            let at = project(l.position);
            let active = i == self.selected;
            if !active && (!(0.0..=800.).contains(&at[0]) || !(0.0..=308.).contains(&at[1])) {
                continue;
            }
            let tint = l.color.map(|v| (v.clamp(0., 1.).sqrt() * 255.) as u8);
            dots.push(StrokeDot {
                x: at[0].into(),
                y: at[1].into(),
                radius: if active { 8. } else { 5. },
                tone: Color(u32::from_be_bytes([tint[0], tint[1], tint[2], 255])),
            });
            if !active {
                continue;
            }
            if let LampShape::Freeform(contour) = &l.shape {
                for (a, b) in contour.edges() {
                    line(
                        path,
                        project(translate(l.position, a)),
                        project(translate(l.position, b)),
                    );
                }
                continue;
            }
            let (start, end) = if let LampShape::Spot {
                direction, outer, ..
            } = &l.shape
            {
                let theta = direction[1].atan2(direction[0]);
                (theta - *outer, theta + *outer)
            } else {
                (0., std::f32::consts::TAU)
            };
            let radial = |a: f32| {
                project(translate(
                    l.position,
                    [a.cos() * l.radius, a.sin() * l.radius],
                ))
            };
            for j in 0..56 {
                let step = (end - start) / 56.;
                line(
                    path,
                    radial(start + j as f32 * step),
                    radial(start + (j + 1) as f32 * step),
                );
            }
            if matches!(&l.shape, LampShape::Spot { .. }) {
                line(path, at, radial(start));
                line(path, at, radial(end));
            }
        }
    }
}
fn typed<T: serde::de::DeserializeOwned>(value: &str) -> Result<T> {
    if value.starts_with('{') || value.starts_with('"') {
        serde_json::from_str(value).map_err(err)
    } else {
        serde_json::from_value(serde_json::Value::String(value.into())).map_err(err)
    }
}
fn json(value: impl serde::Serialize) -> String {
    serde_json::to_string(&value).unwrap_or_default()
}
