//! Three-way reconciliation of the complete native object set in one scene.
//! Keys are independent of object names, declaration order and ECS generations.
use super::{EditChoice, EditConflict, History, MAX_OBJECTS, Placement, WorldMap, invalid};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};
use xrack_ecs::{ComponentData, Registry};

#[derive(Clone, Debug)]
pub struct GeneratedObject {
    pub key: String,
    pub kind: String,
    pub at: [u32; 2],
    pub label: String,
    pub parent: Option<String>,
    pub components: ComponentData,
}
impl GeneratedObject {
    /// Declare a parent-local 3D default without manufacturing a map pin.
    /// The generator key and per-axis fields participate in the same merge
    /// as hand-authored records.
    pub fn spatial(
        key: impl Into<String>,
        kind: impl Into<String>,
        local: crate::scene::SceneTransform,
    ) -> io::Result<Self> {
        let mut object = Self::new(key, kind, [0, 0]);
        object
            .components
            .insert(crate::scene::TRANSFORM.into(), local.fields()?);
        Ok(object)
    }
    pub fn new(key: impl Into<String>, kind: impl Into<String>, at: [u32; 2]) -> Self {
        Self {
            key: key.into(),
            kind: kind.into(),
            at,
            label: String::new(),
            parent: None,
            components: Default::default(),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct GeneratedRecord {
    pub point: Placement,
    label: String,
    parent: Option<u32>,
    pub components: ComponentData,
}

/// A proposed native revision. Applying it never mutates the generator's inputs.
pub struct Generation {
    before: WorldMap,
    after: WorldMap,
    pub conflicts: Vec<EditConflict>,
}
impl Generation {
    pub fn preview(&self) -> &WorldMap {
        &self.after
    }
    pub fn apply(self, doc: &mut History<WorldMap>) -> io::Result<bool> {
        if doc.current() != &self.before {
            return Err(invalid("Scene changed during generator review"));
        }
        doc.transaction("Sync native objects", |draft| {
            *draft = self.after;
            Ok(())
        })
    }
}

fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 128
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b'/'))
}
impl WorldMap {
    pub fn generated_id(&self, key: &str) -> Option<u32> {
        let id = self.scene.generated.get(key)?.point.id;
        self.objects.iter().any(|p| p.id == id).then_some(id)
    }
    pub fn generated_key(&self, id: u32) -> Option<&str> {
        self.scene
            .generated
            .iter()
            .find_map(|(k, r)| (r.point.id == id).then_some(k.as_str()))
    }
    pub(super) fn validate_generated(&self) -> io::Result<()> {
        if self.scene.generated.is_empty() {
            return Ok(());
        }
        let mut seen = BTreeSet::new();
        let extent = self.extent().ok_or_else(|| invalid("invalid extent"))?;
        for (key, record) in &self.scene.generated {
            let p = &record.point;
            // A removed object reserves its original identity until its code definition goes away.
            if !valid_key(key)
                || p.id == 0
                || p.id >= self.next_id
                || !seen.insert(p.id)
                || p.kind.trim().is_empty()
                || p.kind.len() > 96
                || p.at[0] >= extent[0]
                || p.at[1] >= extent[1]
                || record.label.chars().count() > 96
                || record.label.chars().any(char::is_control)
                || seen.len() > MAX_OBJECTS
            {
                return Err(invalid("Invalid native object identity or defaults"));
            }
            crate::authoring::check_data(&record.components)?;
        }
        if self.scene.generated.values().any(|r| {
            r.parent
                .is_some_and(|id| !seen.contains(&id) || r.point.id == id)
        }) {
            return Err(invalid("Unknown generated parent"));
        }
        Ok(())
    }

    fn apply_record(&mut self, record: &GeneratedRecord) -> io::Result<()> {
        let id = record.point.id;
        if let Some(p) = self.get_mut(id) {
            p.clone_from(&record.point);
        } else {
            self.objects.push(record.point.clone());
        }
        self.set_label(id, &record.label)?;
        self.scene.stage_parent(id, record.parent);
        // Parents may appear later in the declaration stream. Resolve poses
        // only once the whole proposed forest is present and validated.
        crate::authoring::check_data(&record.components)?;
        self.scene.assign(id, record.components.clone());
        Ok(())
    }

    /// Declare every object managed by the native generator. Editor-created
    /// objects never participate in replacement. The decision callback is
    /// invoked only for edits to the same field or a deletion versus an edit.
    pub fn regenerate(
        &self,
        objects: impl IntoIterator<Item = GeneratedObject>,
        registry: &Registry,
        mut choose: impl FnMut(&EditConflict) -> io::Result<EditChoice>,
    ) -> io::Result<Generation> {
        self.validate()?;
        let mut base = self.clone();
        for record in self.scene.generated.values() {
            base.apply_record(record)?;
        }
        base.sync_anchors()?;
        let mut code = base.clone();
        let mut definitions = BTreeMap::new();
        for input in objects {
            if !valid_key(&input.key) || definitions.contains_key(&input.key) {
                return Err(invalid("Invalid or duplicate native object key"));
            }
            let id = if let Some(old) = self.scene.generated.get(&input.key) {
                old.point.id
            } else {
                code.place(&input.kind, input.at)?
            };
            definitions.insert(input.key.clone(), (id, input));
        }
        let mut revision = BTreeMap::new();
        for (key, (id, input)) in &definitions {
            let parent = input
                .parent
                .as_ref()
                .map(|key| {
                    definitions
                        .get(key)
                        .map(|(id, _)| *id)
                        .ok_or_else(|| invalid("Unknown generated parent"))
                })
                .transpose()?;
            let record = GeneratedRecord {
                point: Placement {
                    id: *id,
                    kind: input.kind.clone(),
                    at: input.at,
                },
                label: input.label.trim().to_owned(),
                parent,
                components: input.components.clone(),
            };
            code.apply_record(&record)?;
            revision.insert(key.clone(), record);
        }
        // Do not call WorldMap::remove here. It could silently detach a
        // locally authored child, prefab or cinematic from a removed parent.
        let mut removed = BTreeSet::new();
        for (key, record) in &self.scene.generated {
            if !revision.contains_key(key) {
                let id = record.point.id;
                removed.insert(id);
                code.labels.remove(&id);
                code.scene.stage_parent(id, None);
                code.scene.assign(id, Default::default());
            }
        }
        code.objects.retain(|p| !removed.contains(&p.id));
        code.sync_anchors()?;
        let mut conflicts = Vec::new();
        let mut after = base.merge_resolving(self, &code, registry, |row| {
            let choice = choose(&row)?;
            conflicts.push(row);
            Ok(choice)
        })?;
        after.scene.generated = revision;
        after.validate()?;
        after.validate_references(registry)?;
        Ok(Generation {
            before: self.clone(),
            after,
            conflicts,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xrack_ecs::{Component, Fields, Reflect};

    #[derive(Component, Clone, Default, Reflect)]
    struct Health {
        hp: i32,
        armor: i32,
    }

    fn actor(key: &str, hp: i32, armor: i32) -> GeneratedObject {
        let mut o = GeneratedObject::new(key, "guard", [40, 50]);
        o.label = key.into();
        o.components.insert(
            "Health".into(),
            Fields::from([
                ("hp".into(), hp.to_string()),
                ("armor".into(), armor.to_string()),
            ]),
        );
        o
    }
    fn registry() -> Registry {
        let mut r = Registry::default();
        r.register::<Health>("Health").unwrap();
        r
    }

    #[test]
    fn spatial_defaults_support_forward_parent_links_and_independent_axis_overrides()
    -> io::Result<()> {
        use crate::scene::{SceneTransform, TRANSFORM};
        let mut registry = xrack_ecs::Registry::default();
        registry
            .register::<SceneTransform>(TRANSFORM)
            .map_err(io::Error::other)?;
        let declarations = |height| -> io::Result<Vec<GeneratedObject>> {
            let mut leaf =
                GeneratedObject::spatial("leaf", "child", SceneTransform::at([1., height, 0.]))?;
            leaf.parent = Some("root".into());
            Ok(vec![
                leaf,
                GeneratedObject::spatial("root", "base", SceneTransform::at([391.125, 0., -45.]))?,
            ])
        };
        let initial =
            WorldMap::new_scene()?.regenerate(declarations(1.)?, &registry, |_| panic!())?;
        let mut map = WorldMap::from_scene(&initial.preview().to_scene()?)?;
        let id = map.generated_id("leaf").unwrap();
        map.set_transform3d(id, SceneTransform::at([3.25, 1., 0.]))?;
        let revised = map.regenerate(declarations(17.5)?, &registry, |_| panic!())?;
        let at = revised.preview().world_pose(id)?.origin();
        assert_eq!([at.x, at.y, at.z], [394.375, 17.5, -45.]);
        Ok(())
    }

    #[test]
    fn stable_keys_merge_defaults_preserve_edits_and_undo_one_revision() -> io::Result<()> {
        let r = registry();
        let mut scene = WorldMap::new([16, 16], [32, 32])?;
        let manual = scene.place("oak", [200, 200])?;
        let mut doc = History::new(scene, 16);
        let old = doc.current().regenerate(
            [actor("chief", 100, 1), actor("other", 50, 0)],
            &r,
            |_| panic!(),
        )?;
        old.apply(&mut doc)?;
        let mut map = WorldMap::from_tiled(&doc.current().to_tiled()?)?;
        let id = map.generated_id("chief").unwrap();
        map.set_label(id, "Custom")?;
        map.set_components(id, actor("chief", 150, 1).components)?;
        map.get_mut(id).unwrap().at = [100, 100];
        let updated = || {
            [
                actor("other", 60, 0),
                actor("chief", 120, 3),
                actor("new", 50, 1),
            ]
        };
        let plan = map.regenerate(updated(), &r, |_| Ok(EditChoice::Local))?;
        assert_eq!(plan.conflicts.len(), 1);
        assert_eq!(plan.conflicts[0].path, "Health.hp");
        assert_eq!(plan.preview().generated_id("chief"), Some(id));
        assert_eq!(plan.preview().label(id), Some("Custom"));
        assert_eq!(
            plan.preview().scene.components(id).unwrap()["Health"]["hp"],
            "150"
        );
        assert_eq!(
            plan.preview().scene.components(id).unwrap()["Health"]["armor"],
            "3"
        );
        assert_eq!(
            plan.preview().scene.resolved_defaults(id).unwrap()["Health"]["hp"],
            "120"
        );
        assert_eq!(
            plan.preview()
                .objects
                .iter()
                .find(|p| p.id == id)
                .unwrap()
                .at,
            [100, 100]
        );
        assert!(plan.preview().objects.iter().any(|p| p.id == manual));
        let mut doc = History::new(map.clone(), 16);
        plan.apply(&mut doc)?;
        let after = doc.current().clone();
        assert!(
            !after
                .regenerate(updated(), &r, |_| panic!())?
                .apply(&mut doc)?
        );
        assert!(doc.undo());
        assert_eq!(doc.current(), &map);
        assert!(doc.redo());
        assert_eq!(doc.current(), &after);
        let remote = map.regenerate(updated(), &r, |_| Ok(EditChoice::Remote))?;
        assert_eq!(
            remote.preview().scene.components(id).unwrap()["Health"]["hp"],
            "120"
        );
        assert!(remote.apply(&mut doc).is_err());
        Ok(())
    }

    #[test]
    fn deletion_conflicts_dependencies_and_local_tombstones() -> io::Result<()> {
        let r = registry();
        let empty = WorldMap::new([16, 16], [32, 32])?;
        let source = || actor("unit", 100, 2);
        let mut map = empty.regenerate([source()], &r, |_| panic!())?.after;
        let id = map.generated_id("unit").unwrap();
        assert!(
            map.regenerate([source(), source()], &r, |_| panic!())
                .is_err()
        );
        let child = map.place("child", [50, 50])?;
        map.scene.stage_parent(child, Some(id));
        assert!(map.regenerate([], &r, |_| Ok(EditChoice::Remote)).is_err());
        map.scene.stage_parent(child, None);
        map.set_label(id, "Local edit")?;
        let detached = map.regenerate([], &r, |_| Ok(EditChoice::Local))?;
        assert_eq!(detached.conflicts.len(), 1);
        assert_eq!(detached.preview().generated_id("unit"), None);
        assert_eq!(detached.preview().label(id), Some("Local edit"));
        let removed = map.regenerate([], &r, |_| Ok(EditChoice::Remote))?;
        assert_eq!(removed.preview().objects.len(), 1);
        map.remove(id);
        let disabled =
            WorldMap::from_tiled(&map.to_tiled()?)?.regenerate([source()], &r, |_| panic!())?;
        assert_eq!(disabled.preview().generated_id("unit"), None);
        Ok(())
    }
}
