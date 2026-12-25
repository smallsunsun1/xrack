//! Scalar storage for ActorLogic. Slots are scratch space owned by a binding.
//! The ECS holds the committed values. A failed invocation cannot change them.
#[cfg(target_arch = "wasm32")]
pub(super) use super::portable::StoredScalar;
use super::{Output, Script, Value};
use crate::invalid;
use serde::{Deserialize, Serialize};
use std::{fmt, io};
use xrack_ecs::{Component, EditError, PropertyValue, Reflect, Scalar};
#[cfg(not(target_arch = "wasm32"))]
pub(super) use xrack_interpreter::StoredScalar;

#[derive(Default, Clone, Reflect)]
pub struct ActorDefault {
    pub name: String,
    pub value: String,
}

/// Optional per-placement overrides. Never write them back to shared source.
#[derive(Component, Default, Clone, Reflect)]
pub struct ActorInputs {
    #[inspect(label = "Actor input")]
    pub values: Vec<ActorDefault>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
enum Stored {
    Int(i64),
    Float(f64),
    Bool(bool),
    Text(String),
    Vector([f64; 3]),
}
impl Stored {
    fn capture(slot: &StoredScalar) -> io::Result<Self> {
        let value = slot.capture().map_err(io::Error::other)?;
        match super::super::ports::to_host(&value).map_err(io::Error::other)? {
            Scalar::Int(x) => Ok(Self::Int(x)),
            Scalar::Bool(x) => Ok(Self::Bool(x)),
            Scalar::Float(x) => Ok(Self::Float(x)),
            Scalar::EntityRef(_) => {
                Err(invalid("Entity references cannot escape the current scene"))
            }
            Scalar::Text(x) => Ok(Self::Text(x)),
            Scalar::Vector3D(x) => Ok(Self::Vector(x)),
        }
    }
    fn decode(&self) -> io::Result<Value> {
        let v = match self {
            Self::Int(x) => Scalar::Int(*x),
            Self::Bool(x) => Scalar::Bool(*x),
            Self::Float(x) => Scalar::Float(*x),
            Self::Text(x) => Scalar::Text(x.clone()),
            Self::Vector(x) => Scalar::Vector3D(*x),
        };
        if !v.valid() {
            return Err(invalid("Invalid saved actor property"));
        }
        Ok(super::super::ports::from_host(v))
    }
    fn parse(&self, text: &str) -> io::Result<Value> {
        let bad = || invalid("Invalid value for actor input");
        let value = match self {
            Self::Int(_) => Self::Int(text.parse().map_err(|_| bad())?),
            Self::Bool(_) => Self::Bool(text.parse().map_err(|_| bad())?),
            Self::Float(_) => Self::Float(text.parse().map_err(|_| bad())?),
            Self::Text(_) => Self::Text(text.to_owned()),
            Self::Vector(_) => Self::Vector(serde_json::from_str(text).map_err(|_| bad())?),
        };
        value.decode()
    }
}

#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    values: std::collections::BTreeMap<String, Stored>,
    output: Output,
}
impl fmt::Display for Snapshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&serde_json::to_string(self).map_err(|_| fmt::Error)?)
    }
}
impl PropertyValue for Snapshot {
    fn parse_field(text: &str) -> Result<Self, EditError> {
        let x: Self = serde_json::from_str(text).map_err(|_| EditError::InvalidValue)?;
        if x.values.len() > 48
            || x.values.values().any(|v| v.decode().is_err())
            || x.output
                .drive
                .is_some_and(|d| d.iter().any(|x| !(-8..=8).contains(x)))
            || x.output
                .pose
                .is_some_and(|(y, s)| !(-359..=359).contains(&y) || !(25..=300).contains(&s))
            || x.output
                .tilt
                .is_some_and(|(p, r)| !(-180..=180).contains(&p) || !(-180..=180).contains(&r))
        {
            return Err(EditError::InvalidValue);
        }
        Ok(x)
    }
}
#[derive(Clone, Default, Component, Reflect, PartialEq)]
pub(crate) struct Memory {
    snapshot: Snapshot,
}
impl Memory {
    pub(super) fn update_output(&mut self, output: Output) {
        self.snapshot.output = output;
    }
    pub(super) fn output(&self) -> Output {
        self.snapshot.output
    }
}

pub(super) struct Slot {
    storage: StoredScalar,
    name: String,
    initial: Stored,
    input: bool,
    constant: bool,
}
impl Slot {
    pub(super) fn bind(doc: &Script, slots: Vec<StoredScalar>) -> io::Result<Vec<Self>> {
        doc.properties
            .iter()
            .zip(slots)
            .map(|(p, storage)| {
                Ok(Self {
                    name: p.name.clone(),
                    initial: Stored::capture(&storage)?,
                    storage,
                    input: matches!(p.visibility.as_str(), "in" | "in-out"),
                    constant: p.visibility == "in",
                })
            })
            .collect()
    }
}
impl super::Binding {
    pub(super) fn restore_storage(
        &self,
        prior: Option<&Memory>,
        inputs: Option<&ActorInputs>,
        migrate: bool,
    ) -> io::Result<()> {
        if let Some(inputs) = inputs {
            for (i, item) in inputs.values.iter().enumerate() {
                if !self.storage.iter().any(|s| s.input && s.name == item.name)
                    || inputs.values[..i].iter().any(|v| v.name == item.name)
                {
                    return Err(io::Error::other(format!(
                        "Unknown, private or duplicate actor input {}",
                        item.name
                    )));
                }
            }
        }
        let saved = prior.map(|p| &p.snapshot.values);
        if !migrate
            && saved.is_some_and(|v| v.len() != self.storage.iter().filter(|s| !s.constant).count())
        {
            return Err(invalid("Actor checkpoint has a different property schema"));
        }
        for slot in &self.storage {
            let field = inputs.and_then(|v| v.values.iter().find(|i| i.name == slot.name));
            let initial = match field {
                Some(i) => slot.initial.parse(&i.value)?,
                None => slot.initial.decode()?,
            };
            let value = if !slot.constant
                && let Some(prev) = saved
            {
                match prev.get(&slot.name) {
                    Some(v)
                        if std::mem::discriminant(v) == std::mem::discriminant(&slot.initial) =>
                    {
                        v.decode()?
                    }
                    _ if migrate => initial,
                    _ => {
                        return Err(io::Error::other(format!(
                            "Invalid saved property {}",
                            slot.name
                        )));
                    }
                }
            } else {
                initial
            };
            slot.storage.restore(value).map_err(io::Error::other)?;
        }
        Ok(())
    }
    pub(super) fn checkpoint_storage(&self, output: Output) -> io::Result<Memory> {
        let values = self
            .storage
            .iter()
            .filter(|s| !s.constant)
            .map(|s| Ok((s.name.clone(), Stored::capture(&s.storage)?)))
            .collect::<io::Result<_>>()?;
        Ok(Memory {
            snapshot: Snapshot { values, output },
        })
    }
}

#[cfg(feature = "desktop")]
impl super::Actors {
    /// Read the committed value for one entity without invoking its binding.
    /// Inputs are held by ActorInputs and never stored in the save snapshot.
    pub(crate) fn display_property(
        &self,
        world: &xrack_ecs::World,
        actor: xrack_ecs::Entity,
        name: &str,
    ) -> Option<String> {
        let source = &world.get::<super::ActorSource>(actor)?.source;
        let slot = self
            .bindings
            .get(source)?
            .storage
            .iter()
            .find(|s| s.name == name)?;
        let value = if !slot.constant
            && let Some(v) = world.get::<Memory>(actor)?.snapshot.values.get(name)
        {
            v.decode().ok()?
        } else if let Some(field) = world
            .get::<ActorInputs>(actor)
            .and_then(|inputs| inputs.values.iter().find(|i| i.name == name))
        {
            slot.initial.parse(&field.value).ok()?
        } else {
            slot.initial.decode().ok()?
        };
        crate::logic::fields::display(&value)
    }
}
