//! Batch edits are pure proposals. The host validates a proposal against
//! live assets, then publishes it through the document's existing history.
use super::{Result, art};
use serde::Serialize;
use std::collections::BTreeSet;
use xrack_game::{stage2d, vfx};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Change {
    pub key: String,
    pub before: String,
    pub after: String,
}
#[derive(Debug)]
pub struct Proposal<T> {
    pub value: T,
    pub changes: Vec<Change>,
}
impl<T> Proposal<T> {
    fn new(value: T) -> Self {
        Self {
            value,
            changes: vec![],
        }
    }
    fn finish(self, ids: &BTreeSet<String>) -> Result<Self> {
        if ids.is_empty() {
            return Err("Select at least one item".into());
        }
        if self.changes.len() != ids.len() {
            return Err("Selection changed. Refresh before applying.".into());
        }
        Ok(self)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Move,
    Scale,
    Angle,
    Plane,
    Order,
    Tint,
    Delay,
    Stagger,
    Follow,
    Critical,
    Visibility,
    Opacity,
    Pivot,
    Material,
    Restore,
    Enabled,
    Capacity,
    Rate,
    Burst,
    Priority,
    Start,
}
impl Field {
    pub const ACTORS: &'static [Self] = &[
        Self::Move,
        Self::Scale,
        Self::Angle,
        Self::Order,
        Self::Plane,
        Self::Tint,
    ];
    pub const CASTS: &'static [Self] = &[
        Self::Delay,
        Self::Stagger,
        Self::Move,
        Self::Follow,
        Self::Critical,
        Self::Tint,
    ];
    pub const LAYERS: &'static [Self] = &[
        Self::Opacity,
        Self::Visibility,
        Self::Pivot,
        Self::Material,
        Self::Restore,
    ];
    pub const EMITTERS: &'static [Self] = &[
        Self::Rate,
        Self::Burst,
        Self::Capacity,
        Self::Priority,
        Self::Enabled,
        Self::Start,
    ];
    pub fn code(self) -> &'static str {
        match self {
            Self::Move => "move",
            Self::Scale => "scale",
            Self::Angle => "angle",
            Self::Plane => "plane",
            Self::Order => "order",
            Self::Tint => "tint",
            Self::Delay => "delay",
            Self::Stagger => "stagger",
            Self::Follow => "follow",
            Self::Critical => "critical",
            Self::Visibility => "visibility",
            Self::Opacity => "opacity",
            Self::Pivot => "pivot",
            Self::Material => "material",
            Self::Restore => "restore",
            Self::Enabled => "enabled",
            Self::Capacity => "capacity",
            Self::Rate => "rate",
            Self::Burst => "burst",
            Self::Priority => "priority",
            Self::Start => "start",
        }
    }
    pub fn example(self) -> &'static str {
        match self {
            Self::Move => "16, 0",
            Self::Scale => "1.25",
            Self::Angle => "15",
            Self::Plane => "20",
            Self::Order => "1",
            Self::Tint => "0.8, 1, 1, 1",
            Self::Delay | Self::Stagger | Self::Start => "6",
            Self::Opacity => "80",
            Self::Pivot => "0.5, 0.5",
            Self::Material | Self::Restore => "",
            Self::Capacity => "256",
            Self::Rate => "18",
            Self::Burst => "12",
            Self::Priority => "2",
            Self::Enabled | Self::Visibility | Self::Follow | Self::Critical => "1",
        }
    }
}
pub struct Edit<'a> {
    pub field: Field,
    pub value: &'a str,
    pub ids: &'a BTreeSet<String>,
}
fn number<T: std::str::FromStr>(v: &str) -> Result<T> {
    v.trim()
        .parse()
        .map_err(|_| format!("Invalid number '{v}'"))
}
fn flag(v: &str) -> Result<bool> {
    match v.trim() {
        "1" | "true" => Ok(true),
        "0" | "false" => Ok(false),
        _ => Err("Use 1 or 0".into()),
    }
}
fn vector<const N: usize>(v: &str) -> Result<[f32; N]> {
    let numbers = v
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .map(number)
        .collect::<Result<Vec<_>>>()?;
    let v: [f32; N] = numbers
        .try_into()
        .map_err(|_| format!("Expected {N} numbers"))?;
    if v.iter().any(|v| !v.is_finite()) {
        return Err("Invalid vector".into());
    }
    Ok(v)
}
fn set<T: std::fmt::Debug>(name: &str, target: &mut T, next: T) -> Change {
    let before = format!("{target:?}");
    *target = next;
    Change {
        key: name.to_owned(),
        before,
        after: format!("{target:?}"),
    }
}
fn delta(name: &str, target: &mut u32, amount: i64) -> Result<Change> {
    let v = i64::from(*target)
        .checked_add(amount)
        .and_then(|x| u32::try_from(x).ok())
        .ok_or_else(|| format!("{name}: timing outside the timeline"))?;
    Ok(set(name, target, v))
}
fn moved(p: [f32; 2], shift: [f32; 2]) -> [f32; 2] {
    [p[0] + shift[0], p[1] + shift[1]]
}

impl Edit<'_> {
    pub fn stage(&self, scene: &stage2d::Scene) -> Result<Proposal<stage2d::Scene>> {
        let mut draft = Proposal::new(scene.clone());
        let value = self.value;
        for a in &mut draft.value.actors {
            let key = &a.id;
            if !self.ids.contains(key) {
                continue;
            }
            draft.changes.push(match self.field {
                Field::Move => {
                    let by = vector(value)?;
                    for k in &mut a.path {
                        k.at = moved(k.at, by);
                    }
                    let next = moved(a.at, by);
                    set(key, &mut a.at, next)
                }
                Field::Scale => {
                    let multiplier: f32 = number(value)?;
                    let next = a.scale.map(|v| v * multiplier);
                    set(key, &mut a.scale, next)
                }
                Field::Angle => {
                    let old = a.angle;
                    let angle = old + number::<f32>(value)?.to_radians();
                    let mut row = set(key, &mut a.angle, angle);
                    row.before = format!("{:.2}°", old.to_degrees());
                    row.after = format!("{:.2}°", angle.to_degrees());
                    row
                }
                Field::Order => {
                    let next = a
                        .order
                        .checked_add(number(value)?)
                        .ok_or("Draw order overflow")?;
                    set(key, &mut a.order, next)
                }
                Field::Plane => set(key, &mut a.plane, number(value)?),
                Field::Tint => set(key, &mut a.tint, vector(value)?),
                _ => return Err("Choose an actor property".into()),
            });
        }
        for (order, c) in draft
            .value
            .casts
            .iter_mut()
            .filter(|c| self.ids.contains(&c.id))
            .enumerate()
        {
            let key = &c.id;
            draft.changes.push(match self.field {
                Field::Move => {
                    let next = moved(c.offset, vector(value)?);
                    set(key, &mut c.offset, next)
                }
                Field::Delay => delta(key, &mut c.start, number(value)?)?,
                Field::Stagger => delta(
                    key,
                    &mut c.start,
                    i64::from(number::<i32>(value)?) * order as i64,
                )?,
                Field::Follow => set(key, &mut c.local, flag(value)?),
                Field::Critical => set(key, &mut c.critical, flag(value)?),
                Field::Tint => set(key, &mut c.tint, Some(vector(value)?)),
                _ => return Err("Choose a cast property".into()),
            });
        }
        draft.value.validate()?;
        draft.finish(self.ids)
    }

    pub fn emitters(&self, graph: &vfx::EffectGraph) -> Result<Proposal<vfx::EffectGraph>> {
        let mut draft = Proposal::new(graph.clone());
        for e in &mut draft.value.emitters {
            if !self.ids.contains(&e.name) {
                continue;
            }
            let v = self.value;
            draft.changes.push(match self.field {
                Field::Rate => set(&e.name, &mut e.rate, number(v)?),
                Field::Capacity => set(&e.name, &mut e.capacity, number(v)?),
                Field::Burst => set(&e.name, &mut e.burst, number(v)?),
                Field::Priority => set(&e.name, &mut e.priority, number(v)?),
                Field::Enabled => set(&e.name, &mut e.enabled, flag(v)?),
                Field::Start => delta(&e.name, &mut e.delay, number(v)?)?,
                _ => return Err("Choose an emitter property".into()),
            });
        }
        draft.value.validate()?;
        draft.finish(self.ids)
    }

    pub fn layers(&self, project: &art::Project, active: &str) -> Result<Proposal<art::Recipe>> {
        let mut draft = Proposal::new(project.recipe.clone());
        for (i, l) in project.source.layers.iter().enumerate() {
            let k = &l.key;
            if l.group || !self.ids.contains(k) {
                continue;
            }
            let first = project
                .source
                .frames
                .iter()
                .flat_map(|f| &f.cels)
                .find(|c| c.layer == i)
                .ok_or("Missing layer pixels")?;
            let change = draft.value.layers.entry(k.clone()).or_default();
            draft.changes.push(match self.field {
                Field::Opacity => {
                    let pct = number::<f32>(self.value)?;
                    if !(0.0..=100.).contains(&pct) {
                        return Err("Use a percentage from 0 to 100".into());
                    }
                    let before = change.opacity.unwrap_or(l.opacity);
                    let next = (pct * 255. / 100.).round() as u8;
                    change.opacity = Some(next);
                    Change {
                        key: k.clone(),
                        before: format!("{:.1}%", f32::from(before) * 100. / 255.),
                        after: format!("{:.1}%", f32::from(next) * 100. / 255.),
                    }
                }
                Field::Visibility => set(k, &mut change.visible, Some(flag(self.value)?)),
                Field::Pivot => {
                    let xy = vector::<2>(self.value)?;
                    if xy.iter().any(|v| !(0.0..=1.).contains(v)) {
                        return Err("Normalized pivots must be in 0..1".into());
                    }
                    if change.basis != first.size {
                        *change = change.resized(first.size)?;
                    }
                    let p = std::array::from_fn(|j| xy[j] * first.size[j] as f32);
                    set(k, &mut change.pivot, Some(p))
                }
                Field::Material => {
                    let source = project
                        .recipe
                        .layers
                        .get(active)
                        .filter(|s| s.material.is_some() || s.material_file.is_some())
                        .ok_or("Choose a source layer with a material")?;
                    let before = material(change);
                    change.material = source.material.clone();
                    change.material_file = source.material_file.clone();
                    Change {
                        key: k.clone(),
                        before,
                        after: material(change),
                    }
                }
                Field::Restore => {
                    let before = format!("{:?} / {:?}", change.visible, change.opacity);
                    change.opacity = None;
                    change.visible = None;
                    Change {
                        key: k.clone(),
                        before,
                        after: format!("{} / {}", l.visible, l.opacity),
                    }
                }
                _ => return Err("Choose a sprite property".into()),
            });
        }
        draft.finish(self.ids)
    }
}
fn material(layer: &art::Override) -> String {
    layer.material_file.clone().unwrap_or_else(|| {
        if layer.material.is_some() {
            "Inline".into()
        } else {
            "Default".into()
        }
    })
}
