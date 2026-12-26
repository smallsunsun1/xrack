//! Host-driven animation of scalar component inputs on the cinematic frame clock.
//! The component retains ownership of bindings, invalidation and event delivery.
use super::{
    CameraCurve,
    cinematic::{MAX_FRAME, span},
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io};
use xrack_runtime::{Color, Component, Length, Percent, Value};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Tracks", into = "Tracks")]
pub struct UiTimeline(Tracks);
type Tracks = BTreeMap<String, BTreeMap<u32, Key>>;
impl From<UiTimeline> for Tracks {
    fn from(value: UiTimeline) -> Self {
        value.0
    }
}
impl TryFrom<Tracks> for UiTimeline {
    type Error = io::Error;
    fn try_from(tracks: Tracks) -> io::Result<Self> {
        for (name, keys) in &tracks {
            let Some((_, first)) = keys.first_key_value() else {
                return Err(invalid(name));
            };
            if name.is_empty()
                || keys.iter().any(|(frame, key)| {
                    *frame > MAX_FRAME
                        || !key.value.valid(key.curve)
                        || !first.value.compatible(&key.value)
                })
            {
                return Err(invalid(name));
            }
        }
        Ok(Self(tracks))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Key {
    curve: CameraCurve,
    value: Scalar,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
enum Scalar {
    Int(i64),
    Float(f64),
    Length(f64),
    Percent(f64),
    Color(u32),
    Bool(bool),
    String(String),
}

fn invalid(name: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        format!("Invalid timeline key or incompatible UI input '{name}'"),
    )
}

impl Scalar {
    fn read(value: Value) -> Option<Self> {
        Some(match value {
            Value::Int(n) => Self::Int(n),
            Value::Float(n) => Self::Float(n),
            Value::Length(Length(n)) => Self::Length(n),
            Value::Percent(Percent(n)) => Self::Percent(n),
            Value::Color(Color(n)) => Self::Color(n),
            Value::Bool(n) => Self::Bool(n),
            Value::String(s) => Self::String(s),
            _ => return None,
        })
    }

    fn compatible(&self, other: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }

    fn valid(&self, curve: CameraCurve) -> bool {
        match self {
            Self::Int(n) => n.unsigned_abs() < (1 << 53),
            Self::Float(n) | Self::Length(n) | Self::Percent(n) => n.is_finite(),
            Self::Bool(_) | Self::String(_) => curve == CameraCurve::Cut,
            Self::Color(_) => true,
        }
    }

    fn blend(&self, other: &Self, t: f64) -> Option<Value> {
        use Scalar::*;
        let mix = |a: f64, b: f64| a * (1. - t) + b * t;
        Some(match (self, other) {
            (Int(a), Int(b)) => Value::Int(mix(*a as f64, *b as f64).round() as i64),
            (Float(a), Float(b)) => Value::Float(mix(*a, *b)),
            (Length(a), Length(b)) => Value::Length(xrack_runtime::Length(mix(*a, *b))),
            (Percent(a), Percent(b)) => Value::Percent(xrack_runtime::Percent(mix(*a, *b))),
            (Color(a), Color(b)) => {
                let (x, y) = (a.to_be_bytes(), b.to_be_bytes());
                let bytes =
                    std::array::from_fn(|i| mix(f64::from(x[i]), f64::from(y[i])).round() as u8);
                Value::Color(xrack_runtime::Color(u32::from_be_bytes(bytes)))
            }
            (Bool(a), Bool(_)) => Value::Bool(*a),
            (String(a), String(_)) => Value::String(a.clone()),
            _ => return None,
        })
    }
}

impl UiTimeline {
    pub fn inputs(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }
    /// Validate all input types, including lanes that start later.
    pub fn validate_for(&self, ui: &dyn Component) -> io::Result<()> {
        for (name, keys) in &self.0 {
            let before = ui
                .input_scalar(name)
                .and_then(Scalar::read)
                .ok_or_else(|| invalid(name))?;
            if !keys
                .first_key_value()
                .is_some_and(|(_, k)| k.value.compatible(&before))
            {
                return Err(invalid(name));
            }
        }
        Ok(())
    }
    /// Insert or replace a typed key. The curve governs the interval after it.
    pub fn key(
        &mut self,
        name: &str,
        frame: u32,
        value: Value,
        curve: CameraCurve,
    ) -> io::Result<()> {
        let value = Scalar::read(value).ok_or_else(|| invalid(name))?;
        if name.is_empty()
            || frame > MAX_FRAME
            || !value.valid(curve)
            || self
                .0
                .get(name)
                .and_then(|lane| lane.first_key_value())
                .is_some_and(|(_, k)| !value.compatible(&k.value))
        {
            return Err(invalid(name));
        }
        self.0
            .entry(name.into())
            .or_default()
            .insert(frame, Key { curve, value });
        Ok(())
    }

    /// Record the current value without detaching its binding.
    pub fn capture(
        &mut self,
        ui: &dyn Component,
        name: &str,
        frame: u32,
        curve: CameraCurve,
    ) -> io::Result<()> {
        self.key(
            name,
            frame,
            ui.input_scalar(name).ok_or_else(|| invalid(name))?,
            curve,
        )
    }

    /// Stage all active lanes before calling any setter. Repeated samples
    /// skip unchanged values. Before the first key a lane leaves its input alone.
    pub fn seek(&self, ui: &mut dyn Component, frame: f64) -> io::Result<usize> {
        if !frame.is_finite() || frame < 0. {
            return Err(invalid("frame"));
        }
        let mut pending = Vec::new();
        for (name, keys) in &self.0 {
            let Some((a, b, t)) = span(keys, frame) else {
                continue;
            };
            if !a.value.valid(a.curve) || !b.value.valid(b.curve) {
                return Err(invalid(name));
            }
            let value = a
                .value
                .blend(&b.value, a.curve.fraction(t))
                .ok_or_else(|| invalid(name))?;
            let before = ui.input_scalar(name).ok_or_else(|| invalid(name))?;
            if std::mem::discriminant(&value) != std::mem::discriminant(&before) {
                return Err(invalid(name));
            }
            if before != value {
                pending.push((name, value));
            }
        }
        let count = pending.len();
        for (name, value) in pending {
            if !ui.set_input_scalar(name, value) {
                return Err(invalid(name));
            }
        }
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn alpha_and_percentage_channels_preserve_units() {
        let start = Scalar::Color(0x0040ff00);
        let end = Scalar::Color(0xff8000ff);
        assert_eq!(
            start.blend(&end, 0.5),
            Some(Value::Color(Color(0x80608080)))
        );
        assert_eq!(
            Scalar::Percent(0.).blend(&Scalar::Percent(1.), 0.25),
            Some(Value::Percent(Percent(0.25)))
        );
        assert!(Scalar::Int(1).blend(&Scalar::Float(1.), 0.5).is_none());
        let mut lane = UiTimeline::default();
        assert!(
            lane.key("opacity", 1, Value::Float(f64::NAN), CameraCurve::Linear)
                .is_err()
        );
    }
}
