//! Model replacement includes prefab definitions whose instances may not be
//! placed in this scene. Keep placement classes and other component data intact.
use super::{WorldMap, invalid};
use std::io;
use xrack_ecs::{ComponentData, FieldEdit, FieldKind, Registry};

#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct ModelChanges {
    pub objects: Vec<u32>,
    pub parts: Vec<(usize, usize)>,
    pub layers: Vec<crate::foliage::Species>,
}
impl ModelChanges {
    pub fn is_empty(&self) -> bool {
        self.objects.is_empty() && self.parts.is_empty() && self.layers.is_empty()
    }
}
impl WorldMap {
    /// Update one explicit model slot, including implicit class-name bindings.
    /// Callers must resolve both asset keys against the project before publishing.
    pub fn replace_model(
        &mut self,
        registry: &Registry,
        slot: (&str, &str),
        from: &str,
        to: &str,
    ) -> io::Result<ModelChanges> {
        if from.is_empty() || to.is_empty() || from == to {
            return Err(invalid("choose a different model"));
        }
        let (name, field) = slot;
        let mut draft = self.clone();
        let mut changes = ModelChanges::default();
        let replace = |class: &str, components: &mut ComponentData| -> io::Result<bool> {
            let value = components
                .get(name)
                .and_then(|data| data.get(field))
                .filter(|s| !s.is_empty())
                .map_or(class, String::as_str);
            if value != from {
                return Ok(false);
            }
            registry
                .attach_data(components, name)
                .map_err(io::Error::other)?;
            let result = registry
                .inspect_fields(name, components.get(name), Some(FieldEdit::Set(field, to)))
                .map_err(io::Error::other)?;
            if !result
                .iter()
                .any(|(key, p, v)| key == field && p.kind == FieldKind::Asset && v == to)
            {
                return Err(invalid("expected a model asset field"));
            }
            components.insert(name.into(), result.stored);
            Ok(true)
        };
        for p in &draft.objects {
            if draft.scene.components(p.id).is_none() && p.kind != from {
                continue;
            }
            if replace(&p.kind, draft.scene.components.entry(p.id).or_default())? {
                changes.objects.push(p.id);
            }
        }
        for (prefab, group) in draft.scene.prefabs.iter_mut().enumerate() {
            for (slot, part) in group.parts.iter_mut().enumerate() {
                if replace(&part.kind, &mut part.components)? {
                    changes.parts.push((prefab, slot));
                }
            }
        }
        for (species, asset) in &mut draft.scene.foliage_meshes {
            if asset == from {
                *asset = to.into();
                changes.layers.push(*species);
            }
        }
        draft.validate()?;
        draft.validate_references(registry)?;
        *self = draft;
        Ok(changes)
    }
}
