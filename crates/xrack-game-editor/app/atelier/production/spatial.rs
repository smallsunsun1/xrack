//! Typed data destinations across all casts, including marker fields that
//! are not currently selected on the stage timeline.
use super::*;
use fx::{Datum, FieldType};

#[derive(Clone)]
pub struct SpatialPort {
    pub cast: usize,
    pub cue: Option<usize>,
    pub channel: String,
    pub field: String,
    pub default: Datum,
    pub active: Option<seq::Binding>,
    pub shadowed: bool,
}
impl SpatialPort {
    pub fn outputs(&self) -> &'static [seq::Measure] {
        use seq::Measure::*;
        match self.default.kind() {
            FieldType::Scalar => &[Distance, Falloff],
            FieldType::Integer => &[Count],
            FieldType::Point => &[Position, Center],
            FieldType::Direction => &[Direction, Velocity],
            FieldType::Color => &[Tint],
            FieldType::Flag => &[Hit],
            FieldType::Vector => &[],
        }
    }
    pub fn key(&self, scene: &seq::Scene) -> String {
        let base = &scene.casts[self.cast].id;
        match self.cue {
            Some(n) => format!("{base} / {n} / {}.{}", self.channel, self.field),
            None => format!("{base} / {}", self.field),
        }
    }
}
impl Desk {
    pub fn spatial_ports(&self) -> Result<Vec<SpatialPort>> {
        let mut list = vec![];
        for (i, skill) in self.player.plan.skills.iter().enumerate() {
            let cast = &self.scene().casts[i];
            for (name, kind) in &skill.program.types {
                if *kind == FieldType::Vector {
                    continue;
                }
                let v = skill
                    .graph
                    .parameters
                    .get(name)
                    .ok_or("Missing graph parameter")?;
                list.push(SpatialPort {
                    cast: i,
                    cue: None,
                    channel: String::new(),
                    field: name.clone(),
                    default: kind.read(*v)?,
                    active: skill.script.bindings.get(name).cloned(),
                    shadowed: cast.parameters.contains_key(name),
                });
            }
            for (n, cue) in skill.script.cues.iter().enumerate() {
                let seq::Action::Emit(e) = &cue.action else {
                    continue;
                };
                let Some(schema) = skill.program.payloads.get(&e.channel) else {
                    continue;
                };
                for (k, kind) in schema {
                    if *kind == FieldType::Vector {
                        continue;
                    }
                    let active = e.fields.get(k).cloned();
                    let reset = kind.read(if *kind == FieldType::Color {
                        [1.; 4]
                    } else {
                        [0.; 4]
                    })?;
                    let default = active
                        .as_ref()
                        .and_then(|b| match b.source {
                            seq::Source::Value(v) => Some(v),
                            _ => b.fallback,
                        })
                        .unwrap_or(reset);
                    list.push(SpatialPort {
                        cast: i,
                        cue: Some(n),
                        channel: e.channel.clone(),
                        field: k.clone(),
                        default,
                        active,
                        shadowed: false,
                    });
                }
            }
        }
        Ok(list)
    }
    /// Localizing the skill and setting its port is one history step.
    pub fn bind_spatial(
        &mut self,
        port: &SpatialPort,
        spatial: Option<(seq::Neighborhood, seq::Measure)>,
        local: bool,
    ) -> Result<()> {
        let i = port.cast;
        let skill = self.player.plan.skills.get(i).ok_or("Missing cast")?;
        let mut draft = skill.script.clone();
        let original = &self.scene().casts[i].skill;
        let direct = original.ends_with(".xrvfx");
        let isolated = !direct
            && self.doc.get().skills.contains_key(original)
            && self
                .scene()
                .casts
                .iter()
                .filter(|c| &c.skill == original)
                .count()
                == 1
            && self.doc.get().resolve(&self.root, original).is_err();
        if direct {
            draft.graph = original.rsplit('/').next().ok_or("Missing graph")?.into();
        }
        let key = if direct || (local && !isolated) {
            self.local_key(original)?
        } else {
            original.clone()
        };
        let field = port.field.clone();
        let binding = if let Some((query, output)) = spatial {
            let b = seq::Binding {
                source: seq::Source::Nearby { query, output },
                fallback: Some(port.default),
            };
            b.validate(port.default.kind())?;
            Some(b)
        } else {
            None
        };
        if let Some(n) = port.cue {
            let seq::Action::Emit(e) = &mut draft.cues.get_mut(n).ok_or("Missing cue")?.action
            else {
                return Err("Changed event type".into());
            };
            if port.channel != e.channel {
                return Err("Changed event channel".into());
            }
            e.fields.insert(
                field,
                binding.unwrap_or(seq::Binding {
                    source: seq::Source::Value(port.default),
                    fallback: None,
                }),
            );
        } else if let Some(b) = binding {
            if port.shadowed {
                return Err(
                    "Remove the instance parameter override before binding this port".into(),
                );
            }
            draft.bindings.insert(field, b);
        } else {
            draft.bindings.remove(&field);
        }
        draft.validate()?;
        self.change(|d| {
            d.scene.casts[i].skill = key.clone();
            d.skills.insert(key, draft);
            Ok(())
        })
    }
    pub fn focus_port(&mut self, port: &SpatialPort) -> Result<()> {
        self.select(self.scene().actors.len() + 1 + port.cast)?;
        self.marker = port.cue;
        Ok(())
    }
}
