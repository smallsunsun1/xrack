//! Canvas-space proximity queries for skills. Broad phase is shared by all
//! casts in a fixed step. No renderer, physics handles or camera projection.
use super::*;
use vfx::{Datum, FieldType};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Neighborhood {
    pub radius: f32,
    pub from_target: bool,
    pub plane: Option<i32>,
    pub include_owner: bool,
}
impl Default for Neighborhood {
    fn default() -> Self {
        Self {
            radius: 160.,
            from_target: false,
            plane: None,
            include_owner: false,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Measure {
    Position,
    Direction,
    Velocity,
    Distance,
    Falloff,
    Count,
    Hit,
    Tint,
    Center,
}
impl Measure {
    pub fn kind(self) -> FieldType {
        match self {
            Self::Position | Self::Center => FieldType::Point,
            Self::Direction | Self::Velocity => FieldType::Direction,
            Self::Distance | Self::Falloff => FieldType::Scalar,
            Self::Count => FieldType::Integer,
            Self::Hit => FieldType::Flag,
            Self::Tint => FieldType::Color,
        }
    }
}

/// Raw evidence is retained alongside converted graph inputs. Actor indices
/// refer to the scene identified by the recording, never ephemeral handles.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Nearby {
    pub origin: Point,
    pub radius: f32,
    pub count: u32,
    pub nearest: Option<usize>,
    pub at: Option<Point>,
    pub center: Option<Point>,
}
impl Nearby {
    pub fn distance(&self) -> Option<f32> {
        let [x, y] = self.at?;
        let [u, v] = self.origin;
        Some(((x - u) * (x - u) + (y - v) * (y - v)).sqrt())
    }
    fn value(&self, scene: &Scene, tick: u32, measure: Measure) -> Option<Datum> {
        let point = |[x, y]: Point| Datum::Point([x, y, 0.]);
        Some(match measure {
            Measure::Position => point(self.at?),
            Measure::Center => point(self.center?),
            Measure::Count => Datum::Integer(self.count as i32),
            Measure::Hit => Datum::Flag(self.count > 0),
            Measure::Distance => Datum::Scalar(self.distance()?),
            Measure::Falloff => Datum::Scalar(
                self.distance()
                    .map_or(0., |d| (1. - d / self.radius).clamp(0., 1.)),
            ),
            Measure::Tint => Datum::Color(scene.actors.get(self.nearest?)?.tint),
            Measure::Direction => {
                let [x, y] = self.at?;
                let d = self.distance()?;
                Datum::Direction(if d > 0. {
                    [(x - self.origin[0]) / d, (y - self.origin[1]) / d, 0.]
                } else {
                    [0.; 3]
                })
            }
            Measure::Velocity => {
                let [x, y] = self.at?;
                let prev = scene
                    .actors
                    .get(self.nearest?)?
                    .world(tick.saturating_sub(1))
                    .offset;
                Datum::Direction([(x - prev[0]) * HZ as f32, (y - prev[1]) * HZ as f32, 0.])
            }
        })
    }
    pub(super) fn validate(&self, scene: &Scene) -> Result<()> {
        yes(
            point(self.origin)
                && (0.001..=1e7).contains(&self.radius)
                && self.count as usize <= scene.actors.len()
                && self.nearest.is_none_or(|i| i < scene.actors.len())
                && self.nearest.is_some() == (self.count > 0)
                && self.at.is_some() == self.nearest.is_some()
                && self.center.is_some() == self.nearest.is_some()
                && self.at.is_none_or(point)
                && self.center.is_none_or(point)
                && self
                    .distance()
                    .is_none_or(|v| v <= self.radius * (1. + 2. * f32::EPSILON)),
            "Invalid proximity reading",
        )
    }
}

#[derive(Default)]
pub(super) struct Positions(Vec<(usize, Point)>);
impl Positions {
    pub(super) fn update(&mut self, scene: &Scene, tick: u32) {
        self.0.clear();
        self.0.extend(
            scene
                .actors
                .iter()
                .enumerate()
                .map(|(i, a)| (i, a.world(tick).offset)),
        );
        self.0.sort_unstable_by(|(a, p), (b, q)| {
            p[0].total_cmp(&q[0])
                .then_with(|| scene.actors[*a].id.cmp(&scene.actors[*b].id))
        });
    }
    fn scan(
        &self,
        scene: &Scene,
        frame: &Sample,
        cast: &Cast,
        socket: Point,
        query: Neighborhood,
    ) -> Result<Option<Nearby>> {
        query.validate()?;
        let origin = if query.from_target {
            let Some(target) = cast.target else {
                return Ok(None);
            };
            target
        } else {
            socket
        };
        let radius = query.radius;
        let mut nearest: Option<(usize, f32, Point)> = None;
        let mut count = 0;
        let mut sum = [0f64; 2];
        let first = self.0.partition_point(|(_, p)| p[0] < origin[0] - radius);
        for &(i, p) in &self.0[first..] {
            if p[0] > origin[0] + radius {
                break;
            }
            let a = &scene.actors[i];
            if frame.hidden.contains(&a.id)
                || (!query.include_owner && Some(&a.id) == cast.actor.as_ref())
                || query.plane.is_some_and(|v| v != a.plane)
            {
                continue;
            }
            let [x, y] = [p[0] - origin[0], p[1] - origin[1]];
            let d = x * x + y * y;
            if d > radius * radius {
                continue;
            }
            count += 1;
            for axis in 0..2 {
                sum[axis] += f64::from(p[axis]);
            }
            if nearest
                .is_none_or(|(j, best, _)| d < best || (d == best && a.id < scene.actors[j].id))
            {
                nearest = Some((i, d, p));
            }
        }
        Ok(Some(Nearby {
            origin,
            radius,
            count,
            nearest: nearest.map(|v| v.0),
            at: nearest.map(|v| v.2),
            center: (count > 0).then(|| sum.map(|x| (x / f64::from(count)) as f32)),
        }))
    }
}
impl Neighborhood {
    pub fn validate(&self) -> Result<()> {
        yes(
            (0.001..=1e7).contains(&self.radius),
            "Radius must be between 0.001 and 10000000 pixels",
        )
    }
    /// Non-mutating inspection at the displayed pose. Live simulation samples
    /// the source pose before advancing the stage by one step.
    pub fn inspect(
        &self,
        scene: &Scene,
        frame: &Sample,
        index: usize,
        measure: Measure,
    ) -> Result<(Option<Nearby>, Option<Datum>)> {
        let socket = *frame.anchors.get(index).ok_or("Missing probe anchor")?;
        let mut positions = Positions::default();
        positions.update(scene, frame.tick);
        self.resolve(&positions, scene, frame, index, socket, measure)
    }
    pub(super) fn resolve(
        &self,
        positions: &Positions,
        scene: &Scene,
        frame: &Sample,
        index: usize,
        socket: Point,
        measure: Measure,
    ) -> Result<(Option<Nearby>, Option<Datum>)> {
        let cast = scene.casts.get(index).ok_or("Missing probe instance")?;
        let hit = positions.scan(scene, frame, cast, socket, *self)?;
        let datum = hit
            .as_ref()
            .and_then(|h| h.value(scene, frame.tick, measure));
        Ok((hit, datum))
    }
}
impl Skill {
    pub(super) fn probes(&self) -> bool {
        let spatial = |b: &Binding| matches!(b.source, Source::Nearby { .. });
        self.bindings.values().any(spatial)
            || self
                .cues
                .iter()
                .any(|m| matches!(&m.action,Action::Emit(e) if e.fields.values().any(spatial)))
    }
}
