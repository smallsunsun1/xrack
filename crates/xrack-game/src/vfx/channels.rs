//! Named payloads share the particle's custom lanes. Keeping the semantic
//! type at the boundary lets simulations exchange data across slot layouts.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FieldType {
    Scalar,
    Integer,
    Flag,
    Point,
    Direction,
    Color,
    Vector,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Datum {
    Scalar(f32),
    Integer(i32),
    Flag(bool),
    Point(V3),
    Direction(V3),
    Color(V4),
    Vector(V4),
}
pub type Channel = BTreeMap<String, FieldType>;
pub type Payload = BTreeMap<String, Datum>;
impl Datum {
    pub fn kind(self) -> FieldType {
        match self {
            Self::Scalar(_) => FieldType::Scalar,
            Self::Integer(_) => FieldType::Integer,
            Self::Flag(_) => FieldType::Flag,
            Self::Point(_) => FieldType::Point,
            Self::Direction(_) => FieldType::Direction,
            Self::Color(_) => FieldType::Color,
            Self::Vector(_) => FieldType::Vector,
        }
    }
    pub fn values(self) -> V4 {
        match self {
            Self::Scalar(x) => [x, 0., 0., 0.],
            Self::Integer(i) => [i as f32, 0., 0., 0.],
            Self::Flag(v) => [if v { 1. } else { 0. }, 0., 0., 0.],
            Self::Point(p) => v4(p, 1.),
            Self::Direction(v) => v4(v, 0.),
            Self::Color(rgb) => rgb,
            Self::Vector(v) => v,
        }
    }
}
impl FieldType {
    pub fn read(self, v: V4) -> Result<Datum, String> {
        check(v.into_iter().all(finite), "Invalid channel value")?;
        Ok(match self {
            Self::Scalar => Datum::Scalar(v[0]),
            Self::Integer => {
                check(v[0].fract() == 0., "Integer channel received a fraction")?;
                Datum::Integer(v[0] as i32)
            }
            Self::Flag => {
                check(v[0] == 0. || v[0] == 1., "Flag requires zero or one")?;
                Datum::Flag(v[0] > 0.)
            }
            Self::Point => Datum::Point(xyz(v)),
            Self::Direction => Datum::Direction(xyz(v)),
            Self::Color => Datum::Color(v),
            Self::Vector => Datum::Vector(v),
        })
    }
}
impl Event {
    pub fn message(
        program: &Compiled,
        name: &str,
        position: V3,
        values: &Payload,
    ) -> Result<Self, String> {
        let schema = program
            .payloads
            .get(name)
            .ok_or_else(|| format!("Unknown typed channel '{name}'"))?;
        check(schema.len() == values.len(), "Channel field count mismatch")?;
        let mut event = Self::external(program, &Signal::Channel(name.to_string()), position)?;
        for (key, kind) in schema {
            let input = values
                .get(key)
                .ok_or_else(|| format!("Missing field '{key}'"))?;
            check(input.kind() == *kind, "Payload type mismatch")?;
            let lane = program.attribute(key).ok_or("Missing channel attribute")?;
            let v = input.values();
            check(kind.read(v)? == *input, "Payload value out of range")?;
            event.particle.data[lane] = v;
        }
        Ok(event)
    }
    pub fn payload(&self, program: &Compiled, name: &str) -> Result<Payload, String> {
        let signal = program
            .signal(&Signal::Channel(name.to_owned()))
            .ok_or("Unknown signal")?;
        check(
            self.signals() & signal != 0,
            "Particle did not publish this channel",
        )?;
        let schema = program.payloads.get(name).ok_or("Missing channel schema")?;
        schema
            .iter()
            .map(|(key, kind)| {
                let v = self
                    .particle
                    .attribute(program, key)
                    .ok_or("Missing payload lane")?;
                Ok((key.clone(), kind.read(v)?))
            })
            .collect()
    }
    pub(super) fn channels_valid(
        &self,
        channels: &[String],
        attributes: &[String],
        payloads: &BTreeMap<String, Channel>,
    ) -> bool {
        let count = channels.len();
        if count > MAX_CHANNELS
            || attributes.len() > CUSTOM
            || self.signals() == 0
            || self
                .signals()
                .checked_shr(FIRST_USER + count as u32)
                .unwrap_or(0)
                != 0
        {
            return false;
        }
        channels.iter().enumerate().all(|(i, name)| {
            if self.signals() & (1 << (FIRST_USER + i as u32)) == 0 {
                return true;
            }
            payloads.get(name).is_none_or(|schema| {
                schema.iter().all(|(k, ty)| {
                    attributes
                        .iter()
                        .position(|v| v == k)
                        .is_some_and(|lane| ty.read(self.particle.data[EXTRA + lane]).is_ok())
                })
            })
        })
    }
    pub fn routed(
        mut self,
        source: &Compiled,
        target: &Compiled,
        destination: &Signal,
    ) -> Result<Self, String> {
        check(self.valid(source), "Invalid source event")?;
        let mut mapped = [[0.; 4]; CUSTOM];
        for (i, key) in target.attributes.iter().enumerate() {
            if let Some(value) = self.particle.attribute(source, key) {
                mapped[i] = value;
            }
        }
        if let Signal::Channel(name) = destination
            && let Some(schema) = target.payloads.get(name)
        {
            for (field, expected) in schema {
                check(
                    source.attribute(field).is_some(),
                    "Source is missing a required channel field",
                )?;
                for (i, key) in source.channels.iter().enumerate() {
                    if self.signals() & (1 << (FIRST_USER + i as u32)) != 0
                        && let Some(kind) = source.payloads.get(key).and_then(|s| s.get(field))
                    {
                        check(
                            kind == expected,
                            "Channel declarations disagree on a field type",
                        )?;
                    }
                }
            }
        }
        self.particle.data[EXTRA..].copy_from_slice(&mapped);
        self.particle.tag[0] = u32::MAX;
        self.particle.status[1] = target
            .signal(destination)
            .ok_or("Destination signal is unavailable")?;
        check(self.valid(target), "Invalid destination payload")?;
        Ok(self)
    }
}
