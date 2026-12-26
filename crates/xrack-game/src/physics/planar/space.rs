use super::{Area2D, CollisionObject, Footprint, Projection, Sweep2D, add, dot, shape::basis, sub};
use crate::{
    map::Placement,
    navigation::{Point, TopDownController},
    physics::{Body, CharacterMotor, Colliders, CollisionLayers, Rider, Shape},
    platform::PlatformController2D,
    spatial::SpatialGrid,
    transform::{GlobalTransform, LocalTransform},
};
use std::collections::BTreeMap;
use xrack_ecs::{Component, Entity, Reflect, World};
use xrack_runtime::scene3d::Transform3D;

/// A solid footprint on the gameplay plane. If present, this takes priority
/// over the automatic projection of the actor's 3D body.
#[derive(Component, Reflect, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Collider2D {
    pub enabled: bool,
    pub footprint: Footprint,
}

impl Default for Collider2D {
    fn default() -> Self {
        Self {
            enabled: true,
            footprint: Footprint::default(),
        }
    }
}

/// Mark the 3D floor so its plan view does not block the entire map.
#[derive(Component, Default)]
pub struct GroundSurface;

impl GroundSurface {
    /// Map-backed worlds have one generated ground. Reuse its identity
    /// when a checkpoint has already rebound support or a downward probe.
    pub fn entity(w: &mut World) -> Entity {
        let existing = w.query::<Self>().next().map(|(e, _)| e);
        existing.unwrap_or_else(|| w.spawn((Self,)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Entry {
    pub shape: Projection,
    pub layers: CollisionLayers,
    pub visible: bool,
    pub watching: [bool; 2],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit2D {
    pub target: CollisionObject,
    pub contact: Sweep2D,
}

/// Ray casts, shape casts and areas use an observer mask. Solid movement
/// also respects the target's mask via Query2D::movement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Query2D {
    pub exclude: Option<Entity>,
    pub mask: u32,
    pub bodies: bool,
    pub areas: bool,
    pub moving_layer: Option<u32>,
}

impl Default for Query2D {
    fn default() -> Self {
        Self {
            exclude: None,
            mask: u32::MAX,
            bodies: true,
            areas: false,
            moving_layer: None,
        }
    }
}
impl Query2D {
    pub fn movement(world: &World, actor: Entity) -> Self {
        let layers = CollisionLayers::of(world, actor);
        Self {
            exclude: Some(actor),
            mask: layers.mask,
            moving_layer: Some(layers.layer),
            ..Self::default()
        }
    }
    pub(super) fn accepts(self, key: CollisionObject, entry: &Entry) -> bool {
        Some(key.entity) != self.exclude
            && entry.visible
            && (if key.area { self.areas } else { self.bodies })
            && self.mask & entry.layers.layer != 0
            && self
                .moving_layer
                .is_none_or(|bits| bits & entry.layers.mask != 0)
    }
}

/// Read-only query snapshot. Solids and areas have separate identities even
/// when attached to one actor. Broad phase candidates never determine ties.
#[derive(xrack_ecs::Resource)]
pub struct Space2D {
    spaces: BTreeMap<Entity, Entity>,
    pub(super) entries: BTreeMap<CollisionObject, Entry>,
    pub(super) grid: SpatialGrid<CollisionObject>,
    pub(super) max_radius: f64,
    pub(super) changes: super::index::Changes,
}

pub(super) fn pose(w: &World, e: Entity) -> Option<Transform3D> {
    if w.parent(e).is_some() {
        return w.get::<GlobalTransform>(e).map(|g| g.current);
    }
    w.get::<LocalTransform>(e).map(|t| t.0)
}

impl Space2D {
    pub fn shapes(&self) -> impl Iterator<Item = (CollisionObject, Projection)> + '_ {
        self.entries.iter().map(|(&key, entry)| (key, entry.shape))
    }
    /// Use after propagation for child nodes. Root translations are visible
    /// immediately, including direct inputs issued before the physics step.
    pub fn capture(w: &World) -> Self {
        let mut space = Self {
            spaces: w
                .query::<crate::physics::spaces::Member>()
                .map(|(e, m)| (e, m.0))
                .collect(),
            changes: super::index::Changes::initial(w),
            entries: BTreeMap::new(),
            grid: SpatialGrid::new(4.),
            max_radius: 0.,
        };
        let mut insert = |e, area| {
            if let Some(item) = Self::entry(w, e, area) {
                let key = Self::key(w, e, area);
                space.max_radius = space.max_radius.max(item.shape.reach());
                space.grid.set(key, item.shape.center());
                space.entries.insert(key, item);
            }
        };
        for (e, _) in w.query::<Area2D>() {
            insert(e, true);
        }
        let mut body = |e| insert(e, false);
        for (e, _) in w.query::<Collider2D>() {
            body(e);
        }
        for (e, _) in w.without::<TopDownController, Collider2D>() {
            body(e);
        }
        for (e, _) in w.without::<PlatformController2D, Collider2D>() {
            if !w.has::<TopDownController>(e) {
                body(e);
            }
        }
        for (e, _) in w.without::<CharacterMotor, Collider2D>() {
            if !w.has::<TopDownController>(e) {
                body(e);
            }
        }
        for (e, _) in w.without::<Body, Collider2D>() {
            if !w.has::<TopDownController>(e) && !w.has::<CharacterMotor>(e) {
                body(e);
            }
        }
        space
    }
    pub(super) fn entry(w: &World, e: Entity, area: bool) -> Option<Entry> {
        let (shape, visible, watching) = if area {
            let a = w.get::<Area2D>(e)?;
            (
                a.footprint.at(pose(w, e)?)?,
                a.monitorable,
                [a.monitoring && a.bodies, a.monitoring && a.areas],
            )
        } else {
            (Self::body(w, e)?, true, [false; 2])
        };
        Some(Entry {
            shape,
            layers: CollisionLayers::of(w, e),
            visible,
            watching,
        })
    }
    pub(super) fn key(w: &World, entity: Entity, area: bool) -> CollisionObject {
        CollisionObject {
            id: w.get::<Placement>(entity).map_or(0, |p| p.id),
            entity,
            area,
        }
    }

    pub fn body(w: &World, e: Entity) -> Option<Projection> {
        if w.has::<GroundSurface>(e) || w.has::<Rider>(e) {
            return None;
        }
        let t = pose(w, e)?;
        if let Some(collider) = w.get::<Collider2D>(e) {
            return collider.enabled.then(|| collider.footprint.at(t))?;
        }
        let [center, axis] = basis(t);
        if let Some(c) = w.get::<PlatformController2D>(e) {
            return Projection::rectangle(
                center,
                [f64::from(c.width) * 0.005, f64::from(c.height) * 0.005],
            );
        }
        let controller = w.get::<TopDownController>(e);
        let clearance = controller.map_or(0., TopDownController::clearance);
        if let Some(character) = w.get::<CharacterMotor>(e) {
            return Projection::circle(center, character.radius);
        }
        if let Some(body) = w.get::<Body>(e).filter(|_| !w.has::<Colliders>(e)) {
            return match body.shape {
                Shape::Sphere(r) => Projection::circle(center, r.max(clearance)),
                Shape::Box(extent) => Projection::new(
                    center,
                    [
                        (extent.x * 0.5).max(clearance),
                        (extent.z * 0.5).max(clearance),
                    ],
                    0.,
                    axis,
                ),
            };
        }
        Projection::circle(center, controller?.clearance())
    }

    pub(super) fn visit(
        &self,
        shape: Projection,
        delta: Point,
        extra: f64,
        mut f: impl FnMut(CollisionObject, &Entry),
    ) {
        let a = shape.center();
        let b = add(a, delta);
        let pad = self.max_radius + shape.reach() + extra;
        self.grid.visit(
            std::array::from_fn(|i| a[i].min(b[i]) - pad),
            std::array::from_fn(|i| a[i].max(b[i]) + pad),
            |key| f(key, &self.entries[&key]),
        );
    }

    /// All hits sorted by time, then placement, entity and role. Initial
    /// overlap counts as a hit. Use a zero delta for an overlap query.
    pub fn cast_all(&self, shape: Projection, delta: Point, query: Query2D) -> Vec<Hit2D> {
        let mut hits = Vec::new();
        self.hits_where(shape, delta, query, |_| true, |hit| hits.push(hit));
        hits.sort_unstable_by(compare);
        hits
    }
    pub fn cast(&self, shape: Projection, delta: Point, query: Query2D) -> Option<Hit2D> {
        self.cast_matching(shape, delta, query, |_| true)
    }
    /// Filter potential targets before the narrow phase. An excluded hit
    /// cannot hide an eligible body farther along the path.
    pub fn cast_matching(
        &self,
        shape: Projection,
        delta: Point,
        query: Query2D,
        accept: impl FnMut(CollisionObject) -> bool,
    ) -> Option<Hit2D> {
        let mut best: Option<Hit2D> = None;
        self.hits_where(shape, delta, query, accept, |hit| {
            if best.is_none_or(|old| compare(&hit, &old).is_lt()) {
                best = Some(hit);
            }
        });
        best
    }
    pub fn ray(&self, from: Point, to: Point, query: Query2D) -> Option<Hit2D> {
        self.cast(Projection::circle(from, 0.)?, sub(to, from), query)
    }
    fn hits_where(
        &self,
        shape: Projection,
        delta: Point,
        query: Query2D,
        mut accept: impl FnMut(CollisionObject) -> bool,
        mut f: impl FnMut(Hit2D),
    ) {
        self.visit(shape, delta, 0., |target, e| {
            if query.exclude.and_then(|e| self.spaces.get(&e)) == self.spaces.get(&target.entity)
                && query.accepts(target, e)
                && accept(target)
                && let Some(contact) = shape.cast(delta, e.shape)
                && !(query.moving_layer.is_some()
                    && delta != [0.; 2]
                    && contact.fraction == 0.
                    && dot(delta, contact.normal) >= -1e-12)
            {
                f(Hit2D { target, contact });
            }
        });
    }
}
fn compare(a: &Hit2D, b: &Hit2D) -> std::cmp::Ordering {
    a.contact
        .fraction
        .total_cmp(&b.contact.fraction)
        .then_with(|| a.target.cmp(&b.target))
}
