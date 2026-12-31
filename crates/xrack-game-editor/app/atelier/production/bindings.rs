//! Cycle compatible sources only. Validate a typed fallback before committing
//! a shared skill change. Instance overrides retain their higher priority.
use super::*;
use fx::{Datum, FieldType};
use seq::{Action, Binding, Source};

struct Port {
    key: String,
    marker: Option<usize>,
    default: Datum,
    choices: Vec<Source>,
    active: Option<Source>,
}
impl Port {
    fn new(
        key: String,
        marker: Option<usize>,
        value: Datum,
        current: Option<&Binding>,
        layer: i32,
    ) -> Self {
        let mut choices = match value.kind() {
            FieldType::Scalar => vec![Source::Time, Source::WaterDepth, Source::WaterLevel],
            FieldType::Point => vec![
                Source::Socket,
                Source::Target,
                Source::ContactPoint,
                Source::SplinePoint { strip: 0, u: 0.5 },
            ],
            FieldType::Direction => vec![
                Source::Velocity,
                Source::Normal,
                Source::RelativeVelocity,
                Source::SplineDirection { strip: 0, u: 0.5 },
            ],
            FieldType::Integer => vec![Source::SurfaceId, Source::Material { layer }],
            _ => vec![],
        };

        choices.extend(
            [
                seq::Measure::Position,
                seq::Measure::Direction,
                seq::Measure::Velocity,
                seq::Measure::Distance,
                seq::Measure::Falloff,
                seq::Measure::Count,
                seq::Measure::Hit,
                seq::Measure::Tint,
                seq::Measure::Center,
            ]
            .into_iter()
            .filter(|m| m.kind() == value.kind())
            .map(|output| Source::Nearby {
                query: Default::default(),
                output,
            }),
        );
        choices.push(Source::Value(value));
        let active = current.map(|b| b.source.clone());
        if let Some(bound) = &active {
            if let Some(i) = choices.iter().position(|s| s == bound) {
                choices.rotate_left(i)
            } else {
                choices.insert(0, bound.clone());
            }
        }
        Self {
            key,
            marker,
            default: value,
            choices,
            active,
        }
    }
    fn display(&self, index: usize) -> &str {
        match self.choices[index % self.choices.len()] {
            Source::Nearby { output, .. } => match output {
                seq::Measure::Position => "Nearest point",
                seq::Measure::Direction => "Nearest direction",
                seq::Measure::Velocity => "Nearest velocity",
                seq::Measure::Center => "Crowd center",
                seq::Measure::Distance => "Nearest distance",
                seq::Measure::Count => "Nearby count",
                seq::Measure::Tint => "Nearest tint",
                seq::Measure::Hit => "Any nearby",
                seq::Measure::Falloff => "Falloff",
            },
            Source::Time => "Time",
            Source::WaterDepth => "WaterDepth",
            Source::WaterLevel => "WaterLevel",
            Source::Socket => "Socket",
            Source::Target => "Target",
            Source::Normal => "Normal",
            Source::ContactPoint => "ContactPoint",
            Source::RelativeVelocity => "RelativeVelocity",
            Source::SurfaceId => "SurfaceId",
            Source::Velocity => "Velocity",
            Source::SplineDirection { .. } => "SplineDirection",
            Source::SplinePoint { .. } => "SplinePoint",
            Source::Material { .. } => "Material",
            Source::Value(_) => "Value",
        }
    }
}
impl Desk {
    fn ports(&self) -> Vec<Port> {
        let Some(i) = self.cast() else { return vec![] };
        let skill = &self.player.plan.skills[i];
        let layer = self
            .player
            .plan
            .index
            .as_ref()
            .and_then(|index| index.layers.first())
            .map_or(1, |l| l.key);
        let mut ports = vec![];
        if let Some(n) = self.marker
            && let Some(m) = skill.script.cues.get(n)
            && let Action::Emit(e) = &m.action
            && let Some(schema) = skill.program.payloads.get(&e.channel)
        {
            for (key, kind) in schema {
                if let Ok(value) = kind.read(if *kind == FieldType::Color {
                    [1.; 4]
                } else {
                    [0.; 4]
                }) {
                    ports.push(Port::new(
                        key.clone(),
                        Some(n),
                        value,
                        e.fields.get(key),
                        layer,
                    ));
                }
            }
        }
        for (key, kind) in &skill.program.types {
            if let Some(&v) = skill.graph.parameters.get(key)
                && let Ok(value) = kind.read(v)
            {
                ports.push(Port::new(
                    key.clone(),
                    None,
                    value,
                    skill.script.bindings.get(key),
                    layer,
                ));
            }
        }
        ports
    }
    pub(super) fn publish_binding(&self, ui: &mut AtelierDesk) {
        let ports = self.ports();
        if ports.is_empty() {
            ui.set_stage_port(String::new());
            return;
        }
        let port = &ports[self.port % ports.len()];
        ui.set_stage_port(format!("{} · {:?}", port.key, port.default.kind()));
        ui.set_stage_source(port.display(self.source).into());
        ui.set_stage_bound(
            port.active.as_ref() == port.choices.get(self.source % port.choices.len()),
        );
    }
    pub fn binding_edit(&mut self, action: &str) -> Result<()> {
        let i = self.cast().ok_or("Choose a skill")?;
        let mut ports = self.ports();
        if ports.is_empty() {
            return Err("This selection has no typed inputs".into());
        }
        if action == "select-port" {
            self.port = (self.port + 1) % ports.len();
            self.source = 0;
            return Ok(());
        }
        let index = self.port % ports.len();
        let port = ports.swap_remove(index);
        if action == "select-source" {
            self.source = (self.source + 1) % port.choices.len();
            return Ok(());
        }
        let reset = action == "reset-port";
        let next = Binding {
            source: if reset {
                Source::Value(port.default)
            } else {
                port.choices[self.source % port.choices.len()].clone()
            },
            fallback: Some(port.default),
        };
        self.script(i, |s| {
            if let Some(marker) = port.marker {
                let Action::Emit(e) = &mut s.cues.get_mut(marker).ok_or("Missing cue")?.action
                else {
                    return Err("Select an event".into());
                };
                e.fields.insert(port.key, next);
            } else if reset {
                s.bindings.remove(&port.key);
            } else {
                s.bindings.insert(port.key, next);
            }
            Ok(())
        })?;
        self.source = 0;
        Ok(())
    }
}
