//! Retain the broad phase across fixed steps. Keep only the first pose of
//! each changed participant so repeated syncs cannot lose a crossing.
use super::{
    Area2D, Collider2D, CollisionObject, GroundSurface, Projection, RayCast2D, Space2D,
    space::Entry, sub,
};
use crate::{
    map::Placement,
    navigation::TopDownController,
    physics::{Body, CharacterMotor, Colliders, CollisionLayers, Rider},
    platform::PlatformController2D,
    transform::{GlobalTransform, LocalTransform},
};
use std::collections::BTreeMap;
use xrack_ecs::{Entity, Revision, World};

pub(super) struct Changes {
    cursor: Revision,
    before: BTreeMap<CollisionObject, Option<Entry>>,
    dirty: bool,
}
impl Changes {
    pub(super) fn initial(w: &World) -> Self {
        Self {
            cursor: w.revision(),
            before: BTreeMap::new(),
            dirty: true,
        }
    }
    pub(super) fn needs_query(&self) -> bool {
        self.dirty
    }
    pub(super) fn commit(&mut self, w: &World) {
        self.cursor = w.revision();
        self.dirty = false;
        self.before.clear();
    }
}

impl Space2D {
    /// Borrow the current index without aliasing a World resource. The
    /// AreaPlugin finishes the same snapshot after physics. Calls before
    /// then may publish resolved displacements with moved().
    pub fn with_current<R>(world: &mut World, visit: impl FnOnce(&mut World, &mut Self) -> R) -> R {
        let mut space = world
            .remove_resource::<Self>()
            .unwrap_or_else(|| Self::capture(world));
        space.sync(world);
        let result = visit(world, &mut space);
        world.insert_resource(space);
        result
    }

    fn sync(&mut self, w: &World) {
        let cursor = self.changes.cursor;
        if cursor == w.revision() {
            return;
        }
        // Removal and identity changes need reconciliation. Unrelated ECS
        // churn (e.g. damage or orders) does not invalidate the spatial grid.
        if w.component_changed::<crate::physics::spaces::Member>(cursor)
            || w.membership_changed::<crate::physics::spaces::Member>(cursor)
            || w.component_changed::<Placement>(cursor)
            || w.membership_changed::<Collider2D>(cursor)
            || w.membership_changed::<TopDownController>(cursor)
            || w.membership_changed::<PlatformController2D>(cursor)
            || w.membership_changed::<CharacterMotor>(cursor)
            || w.membership_changed::<Body>(cursor)
            || w.membership_changed::<Colliders>(cursor)
            || w.membership_changed::<Rider>(cursor)
            || w.membership_changed::<GroundSurface>(cursor)
            || w.membership_changed::<Area2D>(cursor)
            || w.membership_changed::<CollisionLayers>(cursor)
            || w.membership_changed::<LocalTransform>(cursor)
            || w.membership_changed::<GlobalTransform>(cursor)
        {
            let mut fresh = Self::capture(w);
            if w.revision().same_world(cursor) {
                fresh.changes.before = std::mem::take(&mut self.changes.before);
                for (&k, v) in &fresh.entries {
                    let old = self.entries.get(&k);
                    if old != Some(v) {
                        fresh.changes.before.entry(k).or_insert(old.copied());
                    }
                }
            }
            *self = fresh;
            return;
        }
        // Reparenting two colocated objects can change the ray exclusions
        // without moving the probe or either body in world coordinates.
        self.changes.dirty |= w.component_changed::<RayCast2D>(cursor)
            || w.component_changed::<Area2D>(cursor)
            || (w.structure_changed(cursor) && w.query::<RayCast2D>().next().is_some());
        let mut changed = Vec::new();
        macro_rules! track {
            ($($ty:ty),+) => {
                $(changed.extend(w.changed::<$ty>(cursor).map(|(id,_)|id));)+
            };
        }
        track!(
            LocalTransform,
            GlobalTransform,
            Collider2D,
            TopDownController,
            PlatformController2D,
            CharacterMotor,
            Body,
            Colliders,
            Area2D,
            CollisionLayers,
            RayCast2D
        );
        changed.sort_unstable();
        changed.dedup();
        for id in changed {
            self.moved(w, id);
        }
        self.changes.cursor = w.revision();
    }

    /// Publish one resolved movement before advancing the next actor.
    pub fn moved(&mut self, w: &World, actor: Entity) {
        if w.has::<RayCast2D>(actor) {
            self.changes.dirty = true;
        }
        for role in [false, true] {
            let key = Self::key(w, actor, role);
            let item = Self::entry(w, actor, role);
            let old = self.entries.get(&key).copied();
            if item == old {
                continue;
            }
            self.changes.dirty = true;
            self.changes.before.entry(key).or_insert(old);
            if let Some(new) = item {
                self.max_radius = self.max_radius.max(new.shape.reach());
                self.grid.set(key, new.shape.center());
                self.entries.insert(key, new);
            } else {
                self.grid.remove(key);
                self.entries.remove(&key);
            }
        }
    }

    pub(super) fn previous(&self, key: CollisionObject, item: &Entry) -> Option<Projection> {
        let Some(original) = self.changes.before.get(&key) else {
            return Some(item.shape);
        };
        let old = (*original)?;
        // Only translations can be swept exactly. Shape, filter and
        // visibility edits still produce endpoint enters and exits.
        (old.layers == item.layers
            && old.visible == item.visible
            && old.watching == item.watching
            && old.shape.half_extents() == item.shape.half_extents()
            && old.shape.radius() == item.shape.radius()
            && (old.shape.half_extents() == [0.; 2] || old.shape.axis() == item.shape.axis()))
        .then_some(old.shape)
    }

    pub(super) fn travel(&self) -> f64 {
        self.changes
            .before
            .iter()
            .filter_map(|(key, old)| {
                let [dx, dz] = sub(
                    self.entries.get(key)?.shape.center(),
                    old.as_ref()?.shape.center(),
                );
                Some(dx.abs().max(dz.abs()))
            })
            .fold(0., f64::max)
    }
}
