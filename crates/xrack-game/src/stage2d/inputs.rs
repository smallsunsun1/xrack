use super::*;
use crate::{art2d as art, liquid};
use vfx::{Datum, FieldType};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Source {
    Value(Datum),
    Socket,
    Target,
    Velocity,
    Normal,
    Material { layer: i32 },
    WaterDepth,
    WaterLevel,
    SplinePoint { strip: usize, u: f32 },
    SplineDirection { strip: usize, u: f32 },
    Time,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub source: Source,
    #[serde(default)]
    pub fallback: Option<Datum>,
}
impl Binding {
    pub fn validate(&self, kind: FieldType) -> Result<()> {
        let actual = match self.source {
            Source::Value(d) => {
                yes(
                    d.kind().read(d.values())? == d,
                    "Unrepresentable data input",
                )?;
                d.kind()
            }
            Source::Socket | Source::Target | Source::SplinePoint { .. } => FieldType::Point,
            Source::Normal | Source::Velocity | Source::SplineDirection { .. } => {
                FieldType::Direction
            }
            Source::Time | Source::WaterDepth | Source::WaterLevel => FieldType::Scalar,
            Source::Material { .. } => FieldType::Integer,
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
    pub fn sample(&self, ctx: &Inputs<'_>) -> Result<(Datum, bool)> {
        let p = |[x, y]: Point| [x, y, 0.];
        let at = ctx.target.unwrap_or(ctx.socket);
        let value = match self.source {
            Source::Value(d) => Some(d),
            Source::Socket => Some(Datum::Point(p(ctx.socket))),
            Source::Target => ctx.target.map(|v| Datum::Point(p(v))),
            Source::Velocity => Some(Datum::Direction(ctx.velocity)),
            Source::Normal => ctx.normal.map(Datum::Direction),
            Source::Time => Some(Datum::Scalar(ctx.tick as f32 / HZ as f32)),
            Source::Material { layer } => ctx.map.and_then(|world| {
                let translated = ctx
                    .index
                    .and_then(|v| v.layers.iter().find(|l| l.key == layer))
                    .map_or([0.; 2], |l| l.translation(ctx.camera));
                let cell = world
                    .layout
                    .pick([at[0] - translated[0], at[1] - translated[1]])?;
                let id = world.get(layer, cell).map(|tile| tile.id).or_else(|| {
                    let [x, y] = [at[0] - translated[0], at[1] - translated[1]];
                    let h = world.layout.size[1];
                    let ms = millis(ctx.tick);
                    world
                        .landing(layer, art::Feet::at([x, y - h], [x, y + h], 0.), ms, ms)
                        .ok()
                        .flatten()
                        .map(|v| v.tile)
                })?;
                let info = world.palette.get(&id)?;
                let tag = info
                    .properties
                    .get("xr_surface_id")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(i64::from(id));
                i32::try_from(tag).ok().map(Datum::Integer)
            }),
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
        Ok((d, value.is_none()))
    }
}

pub struct Inputs<'a> {
    pub tick: u32,
    pub socket: Point,
    pub target: Option<Point>,
    pub velocity: vfx::V3,
    pub normal: Option<vfx::V3>,
    pub map: Option<&'a art::WorldMap>,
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
    let (value, fallback) = binding.sample(ctx).map_err(|e| format!("{name}: {e}"))?;
    out.push(Reading {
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
            ctx.normal.unwrap_or([0., -1., 0.])
        } else {
            self.normal
        };
        Ok(event.with_motion(self.velocity, normal, self.impact))
    }
}
