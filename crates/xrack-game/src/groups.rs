//! Exact scene groups. Membership is independent of hierarchical combat tags.
//! Senders own their outboxes, so a checkpoint preserves deferred work and a
//! despawn cannot give a replacement entity the previous sender's commands.
use crate::map::{ObjectLayer, WorldMap};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    sync::Arc,
};
use xrack_ecs::{
    Callable, Commands, Component, EditError, Entity, EntityRef, FieldEdit, PropertyValue, Reflect,
    Registry, Revision, Scalar, World,
};

pub const MAX_MESSAGES: usize = 32;
pub const MAX_DELIVERIES: usize = 8192;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Name(String);

impl Default for Name {
    fn default() -> Self {
        Self("actors".into())
    }
}
impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
impl PropertyValue for Name {
    fn parse_field(text: &str) -> Result<Self, EditError> {
        if text.is_empty()
            || text.len() > 96
            || text.trim() != text
            || text.chars().any(char::is_control)
        {
            return Err(EditError::InvalidValue);
        }
        Ok(Self(text.into()))
    }
}

#[derive(
    Default, Clone, Copy, Debug, PartialEq, Eq, Reflect, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Delivery {
    #[default]
    Forward,
    Reverse,
    Unique,
    UniqueReverse,
}
impl Delivery {
    fn reverse(self) -> bool {
        matches!(self, Self::Reverse | Self::UniqueReverse)
    }
    fn unique(self) -> bool {
        matches!(self, Self::Unique | Self::UniqueReverse)
    }
}

#[derive(Clone, Debug, Default, Reflect)]
struct Notice {
    group: Name,
    value: i64,
    delivery: Delivery,
}

type Census = BTreeMap<String, (usize, u32)>;

#[derive(Clone, Debug, Default, Component, Reflect)]
pub struct Groups {
    #[inspect(label = "Group")]
    names: Vec<Name>,
    #[inspect(label = "Deferred notifications", max_items = 32)]
    pending: Vec<Notice>,
    // All instances see the same read-only membership snapshot for a step.
    #[inspect(skip)]
    census: Arc<Census>,
}
impl Groups {
    pub fn valid_name(name: &str) -> bool {
        Name::parse_field(name).is_ok()
    }
    pub fn validate(&self) -> Result<(), EditError> {
        if self.names.len() > xrack_ecs::MAX_LIST_ITEMS || self.pending.len() > MAX_MESSAGES {
            return Err(EditError::CollectionLimit);
        }
        if self.names.iter().collect::<BTreeSet<_>>().len() != self.names.len() {
            return Err(EditError::InvalidValue);
        }
        Ok(())
    }
    pub fn names(&self) -> impl ExactSizeIterator<Item = &str> {
        self.names.iter().map(|name| name.0.as_str())
    }
    pub fn contains(&self, name: &str) -> bool {
        self.names().any(|n| n == name)
    }
    pub fn join(&mut self, name: &str) -> Result<bool, EditError> {
        if self.contains(name) {
            return Ok(false);
        }
        if self.names.len() >= xrack_ecs::MAX_LIST_ITEMS {
            return Err(EditError::CollectionLimit);
        }
        self.names.push(Name::parse_field(name)?);
        Ok(true)
    }
    pub fn leave(&mut self, name: &str) -> bool {
        let count = self.names.len();
        self.names.retain(|n| n.0 != name);
        self.names.len() != count
    }
    /// Queries reflect the last scene boundary. A local join/leave is
    /// immediately visible through contains, before the next global census.
    pub fn size(&self, name: &str) -> usize {
        self.census.get(name).map_or(0, |entry| entry.0)
    }
    pub fn first(&self, name: &str) -> Option<u32> {
        self.census.get(name).map(|entry| entry.1)
    }
    /// Queue a typed signal for the next drain. No arbitrary method name or
    /// address is taken from a script. Unique delivery keeps the first value.
    pub fn notify(&mut self, group: &str, value: i64, delivery: Delivery) -> Result<(), EditError> {
        if self.pending.len() >= MAX_MESSAGES {
            return Err(EditError::CollectionLimit);
        }
        self.pending.push(Notice {
            group: Name::parse_field(group)?,
            value,
            delivery,
        });
        Ok(())
    }
    pub fn pending(&self) -> usize {
        self.pending.len()
    }
    pub fn cancel_pending(&mut self) {
        self.pending.clear();
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupMessage {
    pub sender: Entity,
    pub recipient: Entity,
    pub group: String,
    pub value: i64,
}

/// Nonserialized scene index. Reconcile at scene activation and before each
/// drain. Runtime edits to the authored sibling order should call rebuild.
#[derive(Default)]
pub struct GroupIndex {
    revision: Revision,
    order: BTreeMap<Entity, (usize, Vec<Name>)>,
    senders: Vec<Entity>,
    census: Arc<Census>,
    members: BTreeMap<String, Vec<Entity>>,
}

impl GroupIndex {
    pub fn members(&self, group: &str) -> &[Entity] {
        self.members.get(group).map_or(&[], Vec::as_slice)
    }

    pub fn rebuild(
        &mut self,
        world: &mut World,
        scene: &WorldMap,
        layer: &ObjectLayer,
    ) -> Result<(), EditError> {
        let mut members = BTreeMap::<String, Vec<Entity>>::new();
        let mut order = BTreeMap::new();
        let mut senders = Vec::new();
        let mut census = Census::new();
        if world.query::<Groups>().next().is_some() {
            for (key, _) in scene.hierarchy() {
                let Some(id) = layer.resolve(world, EntityRef::new(key)) else {
                    continue;
                };
                let Some(groups) = world.get::<Groups>(id) else {
                    continue;
                };
                groups.validate()?;
                order.insert(id, (order.len(), groups.names.clone()));
                if !groups.pending.is_empty() {
                    senders.push(id);
                }
                for name in groups.names() {
                    members.entry(name.to_owned()).or_default().push(id);
                    census.entry(name.to_owned()).or_insert((0, key)).0 += 1;
                }
            }
        }
        if *self.census != census {
            self.census = Arc::new(census);
        }
        for &id in order.keys() {
            if world
                .get::<Groups>(id)
                .is_some_and(|g| !Arc::ptr_eq(&self.census, &g.census))
                && let Some(groups) = world.get_mut::<Groups>(id)
            {
                groups.census = Arc::clone(&self.census);
            }
        }
        self.senders = senders;
        self.order = order;
        self.members = members;
        self.revision = world.revision();
        Ok(())
    }

    /// Drain producers in tree order, and requests from each producer in
    /// call order. Validate the entire fan-out before sending a single event.
    pub fn dispatch(
        &mut self,
        world: &mut World,
        scene: &WorldMap,
        layer: &ObjectLayer,
    ) -> Result<usize, EditError> {
        if world.structure_changed(self.revision) {
            self.rebuild(world, scene, layer)?;
        } else if world.component_changed::<Groups>(self.revision) {
            // Most edits just enqueue work. Rescan the hierarchy only if
            // membership or the actual instance changed.
            let mut changed = false;
            for (id, groups) in world.changed::<Groups>(self.revision) {
                let Some((_, names)) = self.order.get(&id) else {
                    continue;
                };
                if names != &groups.names || !Arc::ptr_eq(&self.census, &groups.census) {
                    changed = true;
                    break;
                }
                if !groups.pending.is_empty() {
                    self.senders.push(id);
                }
            }
            if changed {
                self.rebuild(world, scene, layer)?;
            } else {
                self.senders.sort_unstable_by_key(|id| self.order[id].0);
                self.senders.dedup();
            }
        }
        if self.senders.is_empty() {
            self.revision = world.revision();
            return Ok(0);
        }
        let mut unique = BTreeSet::new();
        let mut deliveries = Vec::new();
        let mut requests = 0;
        for &sender in &self.senders {
            let Some(groups) = world.get::<Groups>(sender) else {
                continue;
            };
            if groups.pending.is_empty() {
                continue;
            }
            requests += groups.pending.len();
            if requests > MAX_DELIVERIES {
                return Err(EditError::CollectionLimit);
            }
            for notice in &groups.pending {
                let name = notice.group.0.as_str();
                if notice.delivery.unique() && !unique.insert(name) {
                    continue;
                }
                let targets = self.members(name);
                if targets.len() > MAX_DELIVERIES - deliveries.len() {
                    return Err(EditError::CollectionLimit);
                }
                let mut emit = |&recipient: &Entity| {
                    deliveries.push(GroupMessage {
                        sender,
                        recipient,
                        group: name.to_owned(),
                        value: notice.value,
                    })
                };
                if notice.delivery.reverse() {
                    targets.iter().rev().for_each(&mut emit);
                } else {
                    targets.iter().for_each(&mut emit);
                }
            }
        }
        for sender in self.senders.drain(..) {
            if let Some(group) = world.get_mut::<Groups>(sender) {
                group.cancel_pending();
            }
        }
        self.revision = world.revision();
        let count = deliveries.len();
        for message in deliveries {
            world.send(message);
        }
        Ok(count)
    }

    /// Invoke an explicitly registered method or query as one transaction.
    /// Skip missing receivers. A rejected argument or method aborts all edits.
    pub fn call(
        &self,
        world: &mut World,
        name: &str,
        method: &Callable,
        args: &[Scalar],
        reverse: bool,
    ) -> Result<Vec<(Entity, Option<Scalar>)>, EditError> {
        if method.is_event() || !world.revision().same_world(self.revision) {
            return Err(EditError::InvalidValue);
        }
        let mut pending = Commands::default();
        let mut results = Vec::new();
        let members = self.members(name);
        for i in 0..members.len() {
            let id = members[if reverse { members.len() - i - 1 } else { i }];
            if !world.get::<Groups>(id).is_some_and(|g| g.contains(name)) {
                continue;
            }
            let mut receiver = match method.receiver(world, id) {
                Ok(r) => r,
                Err(EditError::MissingComponent) => continue,
                Err(e) => return Err(e),
            };
            results.push((id, method.invoke(&mut receiver, args)?));
            receiver.stage(&mut pending);
        }
        pending.apply(world);
        Ok(results)
    }

    /// Set a reflected field atomically on every member. A missing field or
    /// component rejects the batch instead of leaving a partly changed group.
    pub fn set(
        &self,
        world: &mut World,
        reg: &Registry,
        name: &str,
        component: &str,
        field: &str,
        value: &str,
    ) -> Result<(), EditError> {
        if !world.revision().same_world(self.revision) {
            return Err(EditError::InvalidEntity);
        }
        let targets: Vec<_> = self
            .members(name)
            .iter()
            .copied()
            .filter(|&id| world.get::<Groups>(id).is_some_and(|g| g.contains(name)))
            .collect();
        reg.patch_batch(
            world,
            targets
                .into_iter()
                .map(|id| (id, component, FieldEdit::Set(field, value))),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xrack_ecs::Inspection;
    type Test = Result<(), Box<dyn std::error::Error>>;
    #[derive(Clone, Debug, Default, Reflect, Component)]
    struct Counter {
        value: u8,
    }
    #[test]
    fn notification_order_tracks_hierarchy_and_component_generations() -> Test {
        let mut scene = WorldMap::new([16; 2], [8; 2])?;
        let child = scene.place("child", [25; 2])?;
        let root = scene.place("root", [21; 2])?;
        let second = scene.place("secondary", [32; 2])?;
        scene.reparent(child, Some(root))?;
        let mut layer = ObjectLayer::default();
        let mut w = World::new();
        layer.sync(&mut w, &scene)?;
        let [a, b, c] = [root, child, second].map(|id| layer.entity(id).unwrap());
        let mut groups = Groups::default();
        assert!(groups.join("crew.red")?);
        assert!(!groups.join("crew.red")?);
        assert!(!groups.contains("crew"));
        for id in [a, b, c] {
            w.insert(id, groups.clone()).unwrap();
        }
        let mut index = GroupIndex::default();
        index.rebuild(&mut w, &scene, &layer)?;
        assert_eq!(index.members("crew.red"), [a, b, c]);
        assert_eq!(w.get::<Groups>(b).unwrap().first("crew.red"), Some(root));
        let before = w.revision();
        assert_eq!(index.dispatch(&mut w, &scene, &layer)?, 0);
        assert_eq!(before, w.revision());
        for (source, value, order) in [
            (c, 3, Delivery::Unique),
            (a, 1, Delivery::UniqueReverse),
            (a, 2, Delivery::Forward),
        ] {
            w.get_mut::<Groups>(source)
                .unwrap()
                .notify("crew.red", value, order)?;
        }
        assert_eq!(index.dispatch(&mut w, &scene, &layer)?, 6);
        let messages = w
            .current_events::<GroupMessage>()
            .iter()
            .map(|m| (m.sender, m.recipient, m.value))
            .collect::<Vec<_>>();
        assert_eq!(
            messages,
            [
                (a, c, 1),
                (a, b, 1),
                (a, a, 1),
                (a, a, 2),
                (a, b, 2),
                (a, c, 2)
            ]
        );
        w.advance_events();
        let sender = w.get_mut::<Groups>(b).unwrap();
        sender.notify("crew.red", 4, Delivery::Forward)?;
        let fields = Inspection::collect(sender).stored;
        assert_eq!(Groups::from_fields(&fields)?.pending(), 1);
        w.get_mut::<Groups>(c).unwrap().leave("crew.red");
        assert_eq!(index.dispatch(&mut w, &scene, &layer)?, 2);
        assert_eq!(w.get::<Groups>(c).unwrap().size("crew.red"), 2);
        w.advance_events();
        w.get_mut::<Groups>(b)
            .unwrap()
            .notify("crew.red", 9, Delivery::Forward)?;
        assert!(scene.remove(child));
        layer.sync(&mut w, &scene)?;
        let replacement = scene.place("replacement", [13; 2])?;
        layer.sync(&mut w, &scene)?;
        let new = layer.entity(replacement).unwrap();
        w.insert(new, groups).unwrap();
        assert_ne!(new, b);
        assert_eq!(index.dispatch(&mut w, &scene, &layer)?, 0);
        assert_eq!(index.members("crew.red"), [a, new]);
        assert!(w.current_events::<GroupMessage>().is_empty());
        Ok(())
    }

    #[test]
    fn a_rejected_method_or_field_cannot_partially_update_a_group() -> Test {
        let mut scene = WorldMap::new([2; 2], [4; 2])?;
        let ids = [scene.place("a", [0; 2])?, scene.place("b", [2; 2])?];
        let mut layer = ObjectLayer::default();
        let mut w = World::new();
        layer.sync(&mut w, &scene)?;
        let [a, b] = ids.map(|id| layer.entity(id).unwrap());
        for id in [a, b] {
            let mut groups = Groups::default();
            groups.join("party")?;
            w.insert(id, groups).unwrap();
        }
        let mut reg = Registry::default();
        reg.register::<Counter>("counter")?;
        reg.register_method::<Counter, (i64,), i64>("counter", "raise", &["delta"], |c, (n,)| {
            c.value = c
                .value
                .checked_add(n.try_into().map_err(|_| EditError::InvalidValue)?)
                .ok_or(EditError::InvalidValue)?;
            Ok(c.value.into())
        })?;
        let mut index = GroupIndex::default();
        index.rebuild(&mut w, &scene, &layer)?;
        w.insert(a, Counter { value: 1 }).unwrap();
        assert!(
            index
                .set(&mut w, &reg, "party", "counter", "value", "15")
                .is_err()
        );
        assert_eq!(w.get::<Counter>(a).unwrap().value, 1);
        w.insert(b, Counter { value: 255 }).unwrap();
        let method = reg.callable("raise").unwrap();
        let before = w.revision();
        assert_eq!(
            index.call(&mut w, "party", method, &[Scalar::Int(1)], false),
            Err(EditError::InvalidValue)
        );
        assert_eq!(w.revision(), before);
        index.set(&mut w, &reg, "party", "counter", "value", "15")?;
        assert_eq!(
            index.call(&mut w, "party", method, &[Scalar::Int(5)], true)?,
            [(b, Some(Scalar::Int(20))), (a, Some(Scalar::Int(20)))]
        );
        assert_eq!(w.get::<Counter>(a).unwrap().value, 20);
        assert!(
            index
                .call(&mut World::new(), "party", method, &[Scalar::Int(1)], false)
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn excessive_fanout_is_rejected_before_publication_and_can_be_retried() -> Test {
        let mut w = World::new();
        let mut map = WorldMap::new([32; 2], [32; 2])?;
        let mut groups = Groups::default();
        groups.join("crew")?;
        for name in ["", " leading", "trailing ", "bad\nvalue"] {
            assert!(groups.join(name).is_err());
        }
        for _ in 0..=MAX_DELIVERIES / MAX_MESSAGES {
            map.place("member", [2; 2])?;
        }
        let mut layer = ObjectLayer::default();
        layer.sync(&mut w, &map)?;
        for p in &map.objects {
            w.insert(layer.entity(p.id).unwrap(), groups.clone())
                .unwrap();
        }
        let actor = layer.entity(map.objects[0].id).unwrap();
        let sender = w.get_mut::<Groups>(actor).unwrap();
        for i in 0..MAX_MESSAGES {
            sender.notify("crew", i as i64, Delivery::Forward)?;
        }
        assert_eq!(
            sender.notify("crew", 0, Delivery::Forward),
            Err(EditError::CollectionLimit)
        );
        let mut index = GroupIndex::default();
        assert_eq!(
            index.dispatch(&mut w, &map, &layer),
            Err(EditError::CollectionLimit)
        );
        assert_eq!(w.get::<Groups>(actor).unwrap().pending(), MAX_MESSAGES);
        assert!(w.current_events::<GroupMessage>().is_empty());
        w.get_mut::<Groups>(actor).unwrap().cancel_pending();
        w.get_mut::<Groups>(actor)
            .unwrap()
            .notify("crew", 10, Delivery::Forward)?;
        assert_eq!(index.dispatch(&mut w, &map, &layer)?, map.objects.len());
        Ok(())
    }
}
