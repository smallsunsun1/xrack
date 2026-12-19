//! Transform inputs use map coordinates for X/Z and component units for
//! elevation, angles and scale. An edit creates exactly one history entry.
use super::{Editor, FieldEdit, Studio, WorldMap, invalid, play};
use crate::studio_ui::AxisInput;
use std::io;

#[derive(Clone, Copy)]
enum Axis {
    X,
    Y,
    Z,
    Pitch,
    Yaw,
    Roll,
    Scale,
}
impl Axis {
    const ALL: [Self; 7] = [
        Self::X,
        Self::Y,
        Self::Z,
        Self::Pitch,
        Self::Yaw,
        Self::Roll,
        Self::Scale,
    ];
    fn field(self) -> &'static str {
        match self {
            Self::X => "x",
            Self::Y => "height",
            Self::Z => "z",
            Self::Pitch => "pitch",
            Self::Yaw => "yaw",
            Self::Roll => "roll",
            Self::Scale => "scale",
        }
    }
}

impl Editor {
    pub(super) fn draw_transform(&self, ui: &mut Studio, map: &WorldMap) {
        if !self.preview || self.session.is_some() || self.properties {
            return;
        }
        let Some(p) = self
            .selected
            .and_then(|id| map.objects.iter().find(|p| p.id == id))
        else {
            ui.set_axes_input(Vec::new());
            ui.set_attached_items(Vec::new());
            ui.set_actor_label(String::new());
            ui.set_object_title("No object selected".into());
            return;
        };
        let list = self.inspector.attached(map, p.id);
        if ui.get_attached_items() != list {
            ui.set_attached_items(list);
        }
        if ui.get_actor_label() != map.label(p.id).unwrap_or("") {
            ui.set_actor_label(map.label(p.id).unwrap_or("").into());
        }
        let pose = play::appearance(map, p.id);
        let values = [
            i64::from(p.at[0]),
            i64::from(play::height(map, p.id)),
            i64::from(p.at[1]),
            pose.pitch.into(),
            pose.yaw.into(),
            pose.roll.into(),
            pose.scale.into(),
        ];
        let targets = self.targets(p.id);
        let mut mixed = [false; 7];
        for &key in targets.iter().filter(|&&k| k != p.id) {
            let other = play::appearance(map, key);
            mixed[3] |= pose.pitch != other.pitch;
            mixed[4] |= pose.yaw != other.yaw;
            mixed[5] |= pose.roll != other.roll;
            mixed[6] |= pose.scale != other.scale;
        }
        ui.set_object_title(if targets.len() > 1 {
            format!("{} objects  ·  Primary object #{}", targets.len(), p.id)
        } else {
            format!("{}   #{}", p.kind, p.id)
        });
        let rows = Axis::ALL
            .iter()
            .enumerate()
            .map(|(i, field)| AxisInput {
                object: p.id.into(),
                slot: i as i64,
                key: field.field().into(),
                value: if mixed[i] {
                    String::new()
                } else {
                    values[i].to_string()
                },
            })
            .collect::<Vec<_>>();
        if ui.get_axes_input() != rows {
            ui.set_axes_input(rows);
        }
    }

    pub(super) fn set_transform(
        &mut self,
        object: i64,
        field: &str,
        input: &str,
    ) -> io::Result<()> {
        let id = self
            .selected
            .filter(|key| i64::from(*key) == object)
            .ok_or_else(|| invalid("Selection changed. Enter again"))?;
        if self.session.is_some() {
            return Err(invalid("Stop play first"));
        }
        if field == "label" {
            self.doc.edit(|map| map.set_label(id, input))?;
            return Ok(());
        }
        let axis = Axis::ALL
            .into_iter()
            .find(|v| v.field() == field)
            .ok_or_else(|| invalid("Unknown transform field"))?;
        let value = input
            .trim()
            .parse::<i64>()
            .map_err(|_| invalid("Enter an integer"))?;
        let roots = self.targets(id);
        let map = self.doc.current();
        let point = map
            .objects
            .iter()
            .find(|p| p.id == id)
            .ok_or_else(|| invalid("Object removed"))?;
        match axis {
            Axis::X | Axis::Z => {
                let i = usize::from(matches!(axis, Axis::Z));
                let mut delta = [0; 2];
                let pos = u32::try_from(value).map_err(|_| invalid("Outside map"))?;
                delta[i] = i64::from(pos) - i64::from(point.at[i]);
                self.doc.translate(&roots, delta)?;
            }
            Axis::Y => {
                if !(0..=10).contains(&value) {
                    return Err(invalid("Height range 0 to 10"));
                }
                let shift = value as i32 - play::height(map, id);
                if shift == 0 {
                    return Ok(());
                }
                let mut keys: std::collections::BTreeSet<_> = roots.into_iter().collect();
                for (key, _) in map.hierarchy() {
                    if map.scene.parent_id(key).is_some_and(|k| keys.contains(&k)) {
                        keys.insert(key);
                    }
                }
                self.doc.edit(|m| {
                    for key in keys {
                        self.inspector.update(
                            m,
                            key,
                            "Motion",
                            Some(FieldEdit::Adjust("height", shift)),
                        )?;
                    }
                    Ok::<_, io::Error>(())
                })?;
            }
            _ => {
                let text = value.to_string();
                self.doc.edit(|m| {
                    for &key in &roots {
                        self.inspector.update(
                            m,
                            key,
                            "Appearance",
                            Some(FieldEdit::Set(axis.field(), &text)),
                        )?;
                    }
                    Ok::<_, io::Error>(())
                })?;
            }
        }
        Ok(())
    }
}
