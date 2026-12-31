use super::*;
use crate::{art2d as art, liquid};
use vfx::{Datum, FieldType};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Source {
    Nearby {
        query: Neighborhood,
        output: Measure,
    },
    Value(Datum),
    Socket,
    Target,
    Velocity,
    Normal,
    ContactPoint,
    RelativeVelocity,
    SurfaceId,
    Material {
        layer: i32,
    },
    WaterDepth,
    WaterLevel,
    SplinePoint {
        strip: usize,
        u: f32,
    },
    SplineDirection {
        strip: usize,
        u: f32,
    },
    Time,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub source: Source,
    #[serde(default)]
    pub fallback: Option<Datum>,
}
impl Source {
    pub(super) fn project(&self, d: Datum, projection: Transform) -> Result<Datum> {
        Ok(match d {
            Datum::Point([x, y, z]) => {
                let [u, v] = projection
                    .inverse()
                    .ok_or("Invalid simulation space")?
                    .map([x, y]);
                Datum::Point([u, v, z / projection.x[0]])
            }
            Datum::Direction([x, y, z]) if self.velocity() => {
                let [u, v] = projection
                    .inverse()
                    .ok_or("Invalid simulation space")?
                    .vector([x, y]);
                Datum::Direction([u, v, z / projection.x[0]])
            }
            Datum::Direction([x, y, z]) => Datum::Direction([x, y * projection.y[1].signum(), z]),
            v => v,
        })
    }

    pub(super) fn velocity(&self) -> bool {
        matches!(
            self,
            Self::Velocity
                | Self::RelativeVelocity
                | Self::Nearby {
                    output: Measure::Velocity,
                    ..
                }
        )
    }
}
impl Binding {
    pub fn validate(&self, kind: FieldType) -> Result<()> {
        let actual = match self.source {
            Source::Nearby { query, output } => {
                query.validate()?;
                output.kind()
            }
            Source::Value(d) => {
                yes(
                    d.kind().read(d.values())? == d,
                    "Unrepresentable data input",
                )?;
                d.kind()
            }
            Source::Socket | Source::Target | Source::ContactPoint | Source::SplinePoint { .. } => {
                FieldType::Point
            }
            Source::Normal
            | Source::Velocity
            | Source::RelativeVelocity
            | Source::SplineDirection { .. } => FieldType::Direction,
            Source::Time | Source::WaterDepth | Source::WaterLevel => FieldType::Scalar,
            Source::Material { .. } | Source::SurfaceId => FieldType::Integer,
        };
        yes(
            actual == kind,
            "Source data type does not match destination",
        )?;
        if let Some(d) = self.fallback {
            yes(
                d.kind() == kind && kind.read(d.values())? == d,
                "Wrong fallback type",
            )?;
        }
        Ok(())
    }
    fn sample(&self, ctx: &Inputs<'_>) -> Result<(Datum, bool, Option<Nearby>)> {
        let mut evidence = None;
        let p = |[x, y]: Point| [x, y, 0.];
        let at = ctx.target.unwrap_or(ctx.socket);
        let value = match self.source {
            Source::Nearby { query, output } => {
                let (hit, value) = query.resolve(
                    ctx.positions.ok_or("Missing spatial index")?,
                    ctx.scene,
                    ctx.frame,
                    ctx.cast,
                    ctx.socket,
                    output,
                )?;
                evidence = hit;
                value
            }
            Source::Value(d) => Some(d),
            Source::Socket => Some(Datum::Point(p(ctx.socket))),
            Source::Target => ctx.target.map(|v| Datum::Point(p(v))),
            Source::Velocity => Some(Datum::Direction(ctx.velocity)),
            Source::Normal => ctx.surface.map(|s| Datum::Direction(s.normal)),
            Source::ContactPoint => ctx.surface.map(|s| Datum::Point(s.point)),
            Source::RelativeVelocity => ctx.surface.map(|s| Datum::Direction(s.relative_velocity)),
            Source::SurfaceId => ctx.surface.map(|s| Datum::Integer(s.material)),
            Source::Time => Some(Datum::Scalar(ctx.tick as f32 / HZ as f32)),
            Source::Material { layer } => ctx
                .surface
                .filter(|s| s.layer == layer)
                .map(|s| Datum::Integer(s.material)),
            Source::WaterDepth | Source::WaterLevel => ctx.water.and_then(|(w, b)| {
                let [x, z] = w.basin_position(b, at[0])?;
                let surface = b.cells.get(b.cell([x, z])?)?;
                Some(Datum::Scalar(
                    if matches!(self.source, Source::WaterDepth) {
                        surface.depth
                    } else {
                        surface.level()
                    },
                ))
            }),
            Source::SplinePoint { strip, u } | Source::SplineDirection { strip, u } => {
                if let Some(index) = ctx.index
                    && let Some(path) = index.strips.get(strip)
                {
                    let (q, tangent) = path.sample_path(u)?;
                    let shift = index
                        .layers
                        .iter()
                        .find(|l| l.key == path.layer)
                        .map_or([0.; 2], |l| l.translation(ctx.camera));
                    Some(if matches!(self.source, Source::SplinePoint { .. }) {
                        Datum::Point([q[0] + shift[0], q[1] + shift[1], 0.])
                    } else {
                        Datum::Direction(p(tangent))
                    })
                } else {
                    None
                }
            }
        };
        let d = value
            .or(self.fallback)
            .ok_or_else(|| format!("Missing {:?} and no fallback specified", self.source))?;
        yes(d.kind().read(d.values())? == d, "Bound value is invalid")?;
        Ok((d, value.is_none(), evidence))
    }
}

pub struct Inputs<'a> {
    pub(super) positions: Option<&'a neighborhood::Positions>,
    pub(super) scene: &'a Scene,
    pub(super) frame: &'a Sample,
    pub(super) cast: usize,
    pub tick: u32,
    pub socket: Point,
    pub target: Option<Point>,
    pub velocity: vfx::V3,
    pub surface: Option<Surface>,
    pub index: Option<&'a art::WorldIndex>,
    pub camera: Point,
    pub water: Option<(&'a Water, &'a liquid::Basin)>,
}
impl Water {
    pub fn basin_position(&self, b: &liquid::Basin, x: f32) -> Option<Point> {
        let t = (x - self.left) / self.width;
        if !(0.0..=1.0).contains(&t) {
            return None;
        }
        Some([
            b.origin[0] + t.clamp(0., 0.999999) * b.size[0] as f32 * b.spacing,
            b.origin[1] + 0.5 * b.size[1] as f32 * b.spacing,
        ])
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reading {
    pub cast: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nearby: Option<Nearby>,
    pub field: String,
    pub value: Datum,
    pub fallback: bool,
}
pub(super) fn observe(
    out: &mut Vec<Reading>,
    name: String,
    binding: &Binding,
    ctx: &Inputs<'_>,
) -> Result<Datum> {
    let (value, fallback, nearby) = binding.sample(ctx).map_err(|e| format!("{name}: {e}"))?;
    out.push(Reading {
        cast: ctx.cast,
        nearby,
        field: name,
        value,
        fallback,
    });
    Ok(value)
}
impl Emission {
    /// Start a test trigger with schema-correct values, even when the
    /// destination requires custom fields before it can be previewed.
    pub fn channel(graph: &vfx::EffectGraph, channel: &str) -> Result<Self> {
        let mut fields = BTreeMap::new();
        if let Some(schema) = graph.payloads.get(channel) {
            for (key, kind) in schema {
                let default = kind.read(if *kind == FieldType::Color {
                    [1.; 4]
                } else {
                    [0.; 4]
                })?;
                fields.insert(
                    key.clone(),
                    Binding {
                        source: Source::Value(default),
                        fallback: None,
                    },
                );
            }
        }
        Ok(Self {
            channel: channel.into(),
            fields,
            ..Default::default()
        })
    }
    pub fn event(
        &self,
        program: &vfx::Compiled,
        ctx: &Inputs<'_>,
        out: &mut Vec<Reading>,
    ) -> Result<vfx::Event> {
        let position = if self.from_target {
            ctx.target.ok_or("Trigger needs a target")?
        } else {
            ctx.socket
        };
        let at = [position[0], position[1], 0.];
        let mut fields = vfx::Payload::new();
        for (name, b) in &self.fields {
            fields.insert(
                name.clone(),
                observe(out, format!("{}.{}", self.channel, name), b, ctx)?,
            );
        }
        let event = if program.payloads.contains_key(&self.channel) {
            vfx::Event::message(program, &self.channel, at, &fields)?
        } else {
            yes(fields.is_empty(), "Untyped channel cannot accept fields")?;
            vfx::Event::external(program, &vfx::Signal::Channel(self.channel.clone()), at)?
        };
        let normal = if self.normal == [0.; 3] {
            ctx.surface.map_or([0., -1., 0.], |s| s.normal)
        } else {
            self.normal
        };
        Ok(event.with_motion(self.velocity, normal, self.impact))
    }
}
/// Exact support used by every contact-bound value for one emission.
/// Positions and velocities are in canvas pixels and pixels per second.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Surface {
    pub layer: i32,
    pub cell: art::Cell,
    pub tile: u32,
    pub material: i32,
    pub point: vfx::V3,
    pub normal: vfx::V3,
    pub relative_velocity: vfx::V3,
}

impl Surface {
    pub fn find(
        map: &art::WorldMap,
        index: &art::WorldIndex,
        camera: Point,
        target: Point,
        preferred: Option<i32>,
        tick: u32,
        velocity: vfx::V3,
    ) -> Result<Option<Self>> {
        let now = millis(tick);
        let before = millis(tick.saturating_sub(1));
        let mut nearest: Option<(f32, Self)> = None;
        for layer in index
            .layers
            .iter()
            .filter(|l| l.visible && preferred.is_none_or(|key| key == l.key))
        {
            let shift = layer.translation(camera);
            let [x, y] = [target[0] - shift[0], target[1] - shift[1]];
            let h = map.layout.size[1];
            let Some(hit) = map.landing(
                layer.key,
                art::Feet::at([x, y - h], [x, y + h], 0.),
                now,
                now,
            )?
            else {
                continue;
            };
            let distance = (hit.point[1] - y).abs();
            if nearest.is_some_and(|(d, s)| d < distance || (d == distance && s.layer <= layer.key))
            {
                continue;
            }
            let info = &map.palette[&hit.tile];
            let tag = info
                .properties
                .get("xr_surface_id")
                .and_then(|v| v.as_i64())
                .unwrap_or(i64::from(hit.tile));
            let carry = map.carry(layer.key, hit, before, now);
            let scale = 1000. / (now - before).max(1) as f32;
            nearest = Some((
                distance,
                Self {
                    layer: layer.key,
                    cell: hit.cell,
                    tile: hit.tile,
                    material: i32::try_from(tag).map_err(|_| "Surface ID outside i32")?,
                    point: [hit.point[0] + shift[0], hit.point[1] + shift[1], 0.],
                    normal: [hit.normal[0], hit.normal[1], 0.],
                    relative_velocity: [
                        velocity[0] - carry[0] * scale,
                        velocity[1] - carry[1] * scale,
                        velocity[2],
                    ],
                },
            ));
        }
        Ok(nearest.map(|v| v.1))
    }
}
