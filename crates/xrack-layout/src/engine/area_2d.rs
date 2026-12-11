use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, VecDeque},
    rc::{Rc, Weak},
};

use nalgebra::{Matrix2, Vector2};
use xrack_runtime::{
    Area2DContact, Area2DSignal, ItemKind, Length, MountedItem, Node, Point2D, SceneDelegateCommit,
    SceneFeature, Vector2D,
};

use crate::{LayoutNode, LayoutSpace, Rect, Transform2D};

type Pair = (u64, u64);
type LocalTransform = Transform2D<LayoutSpace, LayoutSpace>;
type AreaOccupancy = BTreeMap<u64, (MountedItem, Rc<[Area2DContact]>)>;

#[derive(Default)]
pub(super) struct Area2DFrame {
    state: Rc<RefCell<Contacts>>,
    output: Option<(Weak<Node>, Rc<Node>)>,
}

#[derive(Default)]
struct Contacts {
    generation: u64,
    reported: BTreeMap<Pair, Rc<str>>,
    listeners: BTreeMap<u64, MountedItem>,
    pending: VecDeque<Transition>,
    occupancy: AreaOccupancy,
    pending_occupancy: Option<AreaOccupancy>,
    motion: BTreeMap<u64, Collider>,
    pending_motion: Option<MotionSample>,
    crossings: VecDeque<Transition>,
}

struct MotionSample {
    poses: BTreeMap<u64, Collider>,
    crossings: Vec<Transition>,
}

struct Transition {
    pair: Pair,
    tag: Rc<str>,
    signal: Area2DSignal,
    fraction: f64,
}

impl Area2DFrame {
    pub(super) fn prepare(
        &mut self,
        scene: Rc<Node>,
        layout: &LayoutNode,
        generation: u64,
    ) -> Rc<Node> {
        if self.state.borrow().generation != generation {
            self.state.borrow_mut().update(&scene, layout, generation);
            self.output = None;
        }
        let has_pending = {
            let state = self.state.borrow();
            !state.pending.is_empty()
                || state.pending_occupancy.is_some()
                || state.pending_motion.is_some()
                || !state.crossings.is_empty()
        };
        if !has_pending {
            return scene;
        }
        if let Some((source, output)) = &self.output
            && source.as_ptr() == Rc::as_ptr(&scene)
        {
            return output.clone();
        }
        let state = Rc::downgrade(&self.state);
        let mut output = (*scene).clone();
        output.push_scene_delegate_commit(SceneDelegateCommit::delivery(move || {
            deliver(&state, generation)
        }));
        let output = Rc::new(output);
        self.output = Some((Rc::downgrade(&scene), output.clone()));
        output
    }
}

fn deliver(state: &Weak<RefCell<Contacts>>, generation: u64) -> bool {
    let Some(state) = state.upgrade() else {
        return false;
    };
    let publications = {
        let mut state = state.borrow_mut();
        if state.generation != generation {
            return false;
        }
        // Advancing the motion baseline is part of accepting this frame. Keep
        // its crossing events if a callback requires a fresh layout mid-delivery.
        if let Some(sample) = state.pending_motion.take() {
            state.motion = sample.poses;
            state.crossings.extend(sample.crossings);
        }
        state.take_occupancy()
    };
    let mut changed = false;
    for (area, contacts) in publications {
        changed |= area.publish_area_2d_occupancy(contacts);
    }
    if changed {
        return true;
    }
    loop {
        let (event, listener) = {
            let mut state = state.borrow_mut();
            if state.generation != generation {
                return false;
            }
            let Some(event) = state
                .pending
                .pop_front()
                .or_else(|| state.crossings.pop_front())
            else {
                return false;
            };
            match event.signal {
                Area2DSignal::Entered => {
                    state.reported.insert(event.pair, event.tag.clone());
                }
                Area2DSignal::Exited => {
                    state.reported.remove(&event.pair);
                }
                Area2DSignal::Crossed => {}
            }
            let listener = state.listeners.get(&event.pair.0).cloned();
            (event, listener)
        };
        if let Some(listener) = listener
            && let Ok(other) = i64::try_from(event.pair.1)
            && listener.deliver_area_2d_event(event.signal, &event.tag, other, event.fraction)
        {
            return true;
        }
    }
}

#[derive(Default)]
struct Snapshot {
    next_world: usize,
    listeners: BTreeMap<u64, MountedItem>,
    occupancy: BTreeMap<u64, MountedItem>,
    worlds: BTreeMap<usize, Vec<Collider>>,
}

#[derive(Clone, Copy)]
struct AreaWorld {
    index: usize,
    stable: Option<u64>,
}

#[derive(Clone, Copy, PartialEq)]
struct MotionPose {
    world: u64,
    epoch: i64,
    size: [f32; 2],
    linear: [f32; 4],
}

#[derive(Clone)]
struct Collider {
    id: u64,
    tag: Rc<str>,
    layer: u32,
    mask: u32,
    shape: AreaGeometry,
    crossed: bool,
    pose: Option<MotionPose>,
}

impl Snapshot {
    fn read(
        &mut self,
        node: &Node,
        item: &LayoutNode,
        mut world: AreaWorld,
        parent: LocalTransform,
    ) {
        if !item.visible
            || !item.enabled
            || node.scene_texture_only()
            || !node.contains_scene_feature(SceneFeature::Area2D)
        {
            return;
        }
        let transform =
            if node.kind == ItemKind::Camera2D || xrack_runtime::is_window_overlay(node.kind) {
                self.next_world += 1;
                world = AreaWorld {
                    index: self.next_world,
                    stable: node
                        .mounted_item()
                        .filter(|item| item.is_live())
                        .map(|item| item.id().raw()),
                };
                LocalTransform::IDENTITY
            } else {
                LocalTransform::for_node(node, item.bounds).then(parent)
            };
        if node.kind == ItemKind::Area2D
            && let Some(mount) = node.mounted_item().filter(|mount| mount.is_live())
        {
            let id = mount.id().raw();
            let listener = mount.observes_area_2d();
            let occupancy = mount.observes_area_2d_occupancy();
            if listener {
                self.listeners.insert(id, mount.clone());
            }
            if occupancy {
                self.occupancy.insert(id, mount.clone());
            }
            let kind = node.text("area-shape").unwrap_or("rectangle");
            if let Some(shape) = AreaGeometry::new(kind, item.bounds, transform) {
                let bits = |property| u32::try_from(node.int(property).unwrap_or(1)).unwrap_or(0);
                let mask = if (listener || occupancy) && node.boolean("monitoring", true) {
                    bits("collision-mask")
                } else {
                    0
                };
                let pose = world.stable.map(|world| {
                    let [a, b, c, d, _, _] = transform.coefficients();
                    MotionPose {
                        world,
                        epoch: node.int("area-sweep-epoch").unwrap_or_default(),
                        size: [item.bounds.width, item.bounds.height],
                        linear: [a, b, c, d],
                    }
                });
                self.worlds.entry(world.index).or_default().push(Collider {
                    id,
                    tag: Rc::from(
                        node.text("area-tag")
                            .or_else(|| node.element_id())
                            .unwrap_or_default(),
                    ),
                    layer: if node.boolean("monitorable", true) {
                        bits("collision-layer")
                    } else {
                        0
                    },
                    mask,
                    shape,
                    crossed: mask != 0 && mount.observes_area_2d_crossings(),
                    pose,
                });
            }
        }
        for (index, child) in node.materialized_children() {
            if let Some(child_layout) = item.child_at(index) {
                self.read(child, child_layout, world, transform);
            }
        }
    }

    fn capture_motion(&self) -> BTreeMap<u64, Collider> {
        let mut poses = BTreeMap::new();
        let mut duplicates = BTreeSet::new();
        for shapes in self
            .worlds
            .values()
            .filter(|shapes| shapes.iter().any(|area| area.crossed))
        {
            for area in shapes.iter().filter(|area| area.pose.is_some()) {
                if poses.insert(area.id, area.clone()).is_some() {
                    duplicates.insert(area.id);
                }
            }
        }
        poses.retain(|id, _| !duplicates.contains(id));
        poses
    }

    fn overlaps(&mut self) -> BTreeMap<Pair, Rc<str>> {
        let mut result = BTreeMap::new();
        for mut shapes in std::mem::take(&mut self.worlds).into_values() {
            shapes.sort_unstable_by(|a, b| {
                a.shape.min[0]
                    .total_cmp(&b.shape.min[0])
                    .then(a.id.cmp(&b.id))
            });
            for (index, a) in shapes.iter().enumerate() {
                for b in &shapes[index + 1..] {
                    if b.shape.min[0] >= a.shape.max[0] {
                        break;
                    }
                    let a_monitors = a.mask & b.layer != 0;
                    let b_monitors = b.mask & a.layer != 0;
                    if a.id == b.id || !(a_monitors || b_monitors) || !a.shape.overlaps(&b.shape) {
                        continue;
                    }
                    if a_monitors {
                        result.insert((a.id, b.id), b.tag.clone());
                    }
                    if b_monitors {
                        result.insert((b.id, a.id), a.tag.clone());
                    }
                }
            }
        }
        result
    }
}

impl Contacts {
    fn update(&mut self, scene: &Node, layout: &LayoutNode, generation: u64) {
        let mut snapshot = Snapshot::default();
        snapshot.read(
            scene,
            layout,
            AreaWorld {
                index: 0,
                stable: Some(0),
            },
            LocalTransform::IDENTITY,
        );
        let poses = snapshot.capture_motion();
        self.pending_motion = (!self.motion.is_empty() || !poses.is_empty()).then(|| {
            let crossings = collect_crossings(&self.motion, &poses);
            MotionSample { poses, crossings }
        });
        let overlaps = snapshot.overlaps();
        let listeners = snapshot.listeners;
        self.generation = generation;
        self.reported
            .retain(|pair, _| listeners.contains_key(&pair.0));
        self.listeners = listeners;
        let mut watched: BTreeMap<_, _> = snapshot
            .occupancy
            .into_iter()
            .map(|(id, area)| (id, (area, Vec::new())))
            .collect();
        for (&(id, other), tag) in &overlaps {
            if let Some((_, contacts)) = watched.get_mut(&id)
                && let Ok(handle) = i64::try_from(other)
            {
                contacts.push(Area2DContact {
                    handle,
                    tag: tag.clone(),
                });
            }
        }
        let occupancy: AreaOccupancy = watched
            .into_iter()
            .map(|(id, (area, contacts))| (id, (area, contacts.into())))
            .collect();
        self.pending_occupancy = (self.occupancy != occupancy).then_some(occupancy);
        self.pending.clear();
        self.pending.extend(
            self.reported
                .iter()
                .filter(|(pair, _)| !overlaps.contains_key(pair))
                .map(|(&pair, tag)| Transition {
                    pair,
                    tag: tag.clone(),
                    signal: Area2DSignal::Exited,
                    fraction: 0.0,
                }),
        );
        self.pending.extend(
            overlaps
                .into_iter()
                .filter(|(pair, _)| {
                    self.listeners.contains_key(&pair.0) && !self.reported.contains_key(pair)
                })
                .map(|(pair, tag)| Transition {
                    pair,
                    tag,
                    signal: Area2DSignal::Entered,
                    fraction: 0.0,
                }),
        );
    }

    fn take_occupancy(&mut self) -> Vec<(MountedItem, Rc<[Area2DContact]>)> {
        let Some(next) = self.pending_occupancy.take() else {
            return Vec::new();
        };
        let previous = std::mem::replace(&mut self.occupancy, next);
        let removed = previous
            .iter()
            .filter(|(id, _)| !self.occupancy.contains_key(id))
            .map(|(_, (area, _))| (area.clone(), Rc::default()));
        let changed = self
            .occupancy
            .iter()
            .filter(|(id, state)| previous.get(id) != Some(*state))
            .map(|(_, state)| state.clone());
        removed.chain(changed).collect()
    }
}

struct MovingArea<'a> {
    before: &'a Collider,
    after: &'a Collider,
    motion: PlaneVector,
    min: [f64; 2],
    max: [f64; 2],
}

impl MovingArea<'_> {
    fn monitors(&self, other: &Self) -> bool {
        self.before.crossed
            && self.after.crossed
            && self.before.mask & other.before.layer != 0
            && self.after.mask & other.after.layer != 0
    }
}

fn collect_crossings(
    before: &BTreeMap<u64, Collider>,
    after: &BTreeMap<u64, Collider>,
) -> Vec<Transition> {
    let mut worlds: BTreeMap<u64, Vec<MovingArea<'_>>> = BTreeMap::new();
    for (&id, end) in after {
        let (Some(start), Some(pose)) = (before.get(&id), end.pose) else {
            continue;
        };
        if start.pose != Some(pose)
            || std::mem::discriminant(&start.shape.shape)
                != std::mem::discriminant(&end.shape.shape)
        {
            continue;
        }
        let a = &start.shape;
        let b = &end.shape;
        worlds.entry(pose.world).or_default().push(MovingArea {
            before: start,
            after: end,
            motion: sub(b.min, a.min).into(),
            min: [a.min[0].min(b.min[0]), a.min[1].min(b.min[1])],
            max: [a.max[0].max(b.max[0]), a.max[1].max(b.max[1])],
        });
    }
    let mut events = Vec::new();
    for mut areas in worlds.into_values() {
        areas.sort_unstable_by(|a, b| {
            a.min[0]
                .total_cmp(&b.min[0])
                .then(a.after.id.cmp(&b.after.id))
        });
        for (i, a) in areas.iter().enumerate() {
            for b in &areas[i + 1..] {
                if b.min[0] >= a.max[0] {
                    break;
                }
                let a_monitors = a.monitors(b);
                let b_monitors = b.monitors(a);
                let relative = a.motion - b.motion;
                if !(a_monitors || b_monitors)
                    || relative == PlaneVector::zeros()
                    || a.min[1] >= b.max[1]
                    || b.min[1] >= a.max[1]
                    || a.before.shape.overlaps(&b.before.shape)
                    || a.after.shape.overlaps(&b.after.shape)
                {
                    continue;
                }
                let Some(fraction) = a.before.shape.crossing_fraction(&b.before.shape, relative)
                else {
                    continue;
                };
                for (monitors, listener, other) in [(a_monitors, a, b), (b_monitors, b, a)] {
                    if monitors {
                        events.push(Transition {
                            pair: (listener.after.id, other.after.id),
                            tag: other.after.tag.clone(),
                            signal: Area2DSignal::Crossed,
                            fraction,
                        });
                    }
                }
            }
        }
    }
    events.sort_unstable_by(|a, b| a.fraction.total_cmp(&b.fraction).then(a.pair.cmp(&b.pair)));
    events
}

type PlaneVector = Vector2<f64>;

#[derive(Clone)]
struct AreaGeometry {
    min: [f64; 2],
    max: [f64; 2],
    shape: AreaShape,
}

#[derive(Clone)]
enum AreaShape {
    Rectangle(Quad),
    Ellipse(Ellipse),
    Capsule { middle: Quad, caps: [Ellipse; 2] },
}

#[derive(Clone, Copy)]
enum ConvexPiece<'a> {
    Rectangle(&'a Quad),
    Ellipse(&'a Ellipse),
}

impl AreaGeometry {
    fn new(kind: &str, bounds: Rect, transform: LocalTransform) -> Option<Self> {
        if kind == "rectangle" {
            let quad = Quad::new(bounds, transform)?;
            return Some(Self {
                min: quad.min,
                max: quad.max,
                shape: AreaShape::Rectangle(quad),
            });
        }
        let [x, y, width, height] =
            [bounds.x, bounds.y, bounds.width, bounds.height].map(f64::from);
        let radii = PlaneVector::new(width / 2.0, height / 2.0);
        let center = PlaneVector::new(x, y) + radii;
        let world =
            xrack_runtime::Transform2D::from_coefficients(transform.coefficients().map(f64::from));
        match kind {
            "ellipse" => Self::ellipse(center, radii, world),
            "capsule" if width == height => Self::ellipse(center, radii, world),
            "capsule" => {
                let radius = radii.min();
                let cap_radii = PlaneVector::repeat(radius);
                let offset = radii - cap_radii;
                let strip = if width > height {
                    [x + radius, y, width - height, height]
                } else {
                    [x, y + radius, width, height - width]
                };
                let middle = Quad::from_local(strip, world)?;
                let caps = [
                    Ellipse::new(center - offset, cap_radii, world)?,
                    Ellipse::new(center + offset, cap_radii, world)?,
                ];
                let (first_min, first_max) = caps[0].bounds();
                let (last_min, last_max) = caps[1].bounds();
                Some(Self {
                    min: [first_min[0].min(last_min[0]), first_min[1].min(last_min[1])],
                    max: [first_max[0].max(last_max[0]), first_max[1].max(last_max[1])],
                    shape: AreaShape::Capsule { middle, caps },
                })
            }
            _ => None,
        }
    }

    fn ellipse(
        center: PlaneVector,
        radii: PlaneVector,
        world: xrack_runtime::Transform2D,
    ) -> Option<Self> {
        let ellipse = Ellipse::new(center, radii, world)?;
        let (min, max) = ellipse.bounds();
        Some(Self {
            min,
            max,
            shape: AreaShape::Ellipse(ellipse),
        })
    }

    fn pieces(&self) -> impl Iterator<Item = ConvexPiece<'_>> {
        let pieces = match &self.shape {
            AreaShape::Rectangle(quad) => [Some(ConvexPiece::Rectangle(quad)), None, None],
            AreaShape::Ellipse(ellipse) => [Some(ConvexPiece::Ellipse(ellipse)), None, None],
            AreaShape::Capsule { middle, caps } => [
                Some(ConvexPiece::Rectangle(middle)),
                Some(ConvexPiece::Ellipse(&caps[0])),
                Some(ConvexPiece::Ellipse(&caps[1])),
            ],
        };
        pieces.into_iter().flatten()
    }

    fn overlaps(&self, other: &Self) -> bool {
        self.min[0] < other.max[0]
            && other.min[0] < self.max[0]
            && self.min[1] < other.max[1]
            && other.min[1] < self.max[1]
            && self
                .pieces()
                .any(|first| other.pieces().any(|second| first.overlaps(second)))
    }

    fn crossing_fraction(&self, other: &Self, motion: PlaneVector) -> Option<f64> {
        self.pieces()
            .flat_map(|first| {
                other
                    .pieces()
                    .filter_map(move |second| first.entry_fraction(second, motion))
            })
            .min_by(f64::total_cmp)
    }
}

impl ConvexPiece<'_> {
    fn overlaps(self, other: Self) -> bool {
        match (self, other) {
            (Self::Rectangle(a), Self::Rectangle(b)) => a.overlaps(b),
            (Self::Ellipse(a), Self::Ellipse(b)) => a.overlaps_ellipse(b),
            (Self::Ellipse(ellipse), Self::Rectangle(quad))
            | (Self::Rectangle(quad), Self::Ellipse(ellipse)) => ellipse.overlaps_quad(quad),
        }
    }

    fn entry_fraction(self, other: Self, motion: PlaneVector) -> Option<f64> {
        match (self, other) {
            (Self::Rectangle(a), Self::Rectangle(b)) => a.entry_fraction(b, motion),
            (Self::Ellipse(ellipse), peer) => ellipse.entry_fraction(peer, motion),
            (peer, Self::Ellipse(ellipse)) => ellipse.entry_fraction(peer, -motion),
        }
    }
}

#[derive(Clone)]
struct Ellipse {
    center: PlaneVector,
    axes: Matrix2<f64>,
}

// Overlap excludes tangency. Allow for rounding in the normalized unit circle.
const UNIT_INTERIOR: f64 = 1.0 - 1e-12;

impl Ellipse {
    fn entry_fraction(&self, other: ConvexPiece<'_>, motion: PlaneVector) -> Option<f64> {
        // The initial shapes are disjoint. A partial sweep adds an end ellipse
        // and a central strip. As the prefix grows, its hit test is monotone.
        let local = self.axes.try_inverse()? * motion;
        let distance = local.x.hypot(local.y);
        if distance == 0.0 || !distance.is_finite() {
            return None;
        }
        let perpendicular = self.axes * (PlaneVector::new(-local.y, local.x) / distance);
        let first = self.center - perpendicular;
        let last = self.center + perpendicular;
        let hits_prefix = |fraction: f64| {
            let delta = motion * fraction;
            let end = Self {
                center: self.center + delta,
                axes: self.axes,
            };
            ConvexPiece::Ellipse(&end).overlaps(other)
                || Quad::from_corners([first, first + delta, last + delta, last].map(Into::into))
                    .is_some_and(|strip| ConvexPiece::Rectangle(&strip).overlaps(other))
        };
        if !hits_prefix(1.0) {
            return None;
        }
        let mut low = 0.0;
        let mut high = 1.0;
        for _ in 0..36 {
            let middle = (low + high) / 2.0;
            if hits_prefix(middle) {
                high = middle;
            } else {
                low = middle;
            }
        }
        Some(high)
    }

    fn new(
        center: PlaneVector,
        radii: PlaneVector,
        transform: xrack_runtime::Transform2D,
    ) -> Option<Self> {
        if radii.x <= 0.0 || radii.y <= 0.0 {
            return None;
        }
        let point = transform.map_point(Point2D::new(Length(center.x), Length(center.y)));
        let center = PlaneVector::new(point.x.0, point.y.0);
        let map = |x, y| {
            let vector = transform.map_vector(Vector2D::new(Length(x), Length(y)));
            PlaneVector::new(vector.x.0, vector.y.0)
        };
        let axes = Matrix2::from_columns(&[map(radii.x, 0.0), map(0.0, radii.y)]);
        if !center
            .iter()
            .chain(axes.iter())
            .all(|value| value.is_finite())
        {
            return None;
        }
        axes.try_inverse()?;
        Some(Self { center, axes })
    }

    fn bounds(&self) -> ([f64; 2], [f64; 2]) {
        let extent = PlaneVector::new(
            self.axes[(0, 0)].hypot(self.axes[(0, 1)]),
            self.axes[(1, 0)].hypot(self.axes[(1, 1)]),
        );
        ((self.center - extent).into(), (self.center + extent).into())
    }

    fn overlaps_quad(&self, quad: &Quad) -> bool {
        let Some(inverse) = self.axes.try_inverse() else {
            return false;
        };
        let corners = quad
            .corners
            .map(|[x, y]| inverse * (PlaneVector::new(x, y) - self.center));
        if corners
            .iter()
            .any(|point| !point.iter().all(|value| value.is_finite()))
        {
            return false;
        }
        let scale = corners
            .iter()
            .fold(1.0_f64, |scale, point| scale.max(point.amax()));
        let corners = corners.map(|point| point / scale);
        let mut edges = (0..4).map(|index| (corners[index], corners[(index + 1) % 4]));
        let winding = (corners[1] - corners[0]).perp(&(corners[3] - corners[0]));
        if winding != 0.0
            && edges
                .clone()
                .all(|(a, b)| a.perp(&b) * winding.signum() >= 0.0)
        {
            return true;
        }
        edges.any(|(a, b)| {
            let edge = b - a;
            let length_squared = edge.norm_squared();
            let t = if length_squared > 0.0 {
                (-a.dot(&edge) / length_squared).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let nearest = a + edge * t;
            nearest.x.hypot(nearest.y) * scale < UNIT_INTERIOR
        })
    }

    fn overlaps_ellipse(&self, other: &Self) -> bool {
        let Some(inverse) = self.axes.try_inverse() else {
            return false;
        };
        let center = inverse * (other.center - self.center);
        let axes = inverse * other.axes;
        let width = axes[(0, 0)].hypot(axes[(0, 1)]);
        let height = axes[(1, 0)].hypot(axes[(1, 1)]);
        if center.x.abs() >= 1.0 + width || center.y.abs() >= 1.0 + height {
            return false;
        }
        let scale = center.amax().max(axes.amax()).max(1.0);
        if !scale.is_finite() {
            return false;
        }

        // Normalize the first ellipse to a unit circle and use the other ellipse's principal axes.
        let decomposition = (axes / scale).svd(true, false);
        let Some(rotation) = decomposition.u else {
            return false;
        };
        let radii = decomposition.singular_values;
        if radii.min() <= 0.0 {
            return false;
        }
        let offset = rotation.transpose() * (center / scale);
        if radii.x == radii.y {
            return (offset.x.hypot(offset.y) - radii.x) * scale < UNIT_INTERIOR;
        }
        if offset.component_div(&radii).norm_squared() <= 1.0 {
            return true;
        }

        // Outside the ellipse the closest point lies on its boundary. The length of
        // the normalized boundary coordinates decreases monotonically with lambda.
        let squared = radii.component_mul(&radii);
        let weighted = radii.component_mul(&offset);
        let mut low = 0.0;
        let mut high = weighted.x.hypot(weighted.y);
        if high == 0.0 {
            return false;
        }
        for _ in 0..56 {
            let middle = (low + high) / 2.0;
            if weighted
                .component_div(&squared.add_scalar(middle))
                .norm_squared()
                > 1.0
            {
                low = middle;
            } else {
                high = middle;
            }
        }
        let nearest = offset
            .component_mul(&PlaneVector::repeat(high).component_div(&squared.add_scalar(high)));
        nearest.x.hypot(nearest.y) * scale < UNIT_INTERIOR
    }
}

#[derive(Clone)]
struct Quad {
    min: [f64; 2],
    max: [f64; 2],
    corners: [[f64; 2]; 4],
}

impl Quad {
    fn new(bounds: Rect, transform: LocalTransform) -> Option<Self> {
        let transform =
            xrack_runtime::Transform2D::from_coefficients(transform.coefficients().map(f64::from));
        Self::from_local(
            [bounds.x, bounds.y, bounds.width, bounds.height].map(f64::from),
            transform,
        )
    }

    fn from_local(
        [left, top, width, height]: [f64; 4],
        transform: xrack_runtime::Transform2D,
    ) -> Option<Self> {
        if width <= 0.0 || height <= 0.0 {
            return None;
        }
        let corners = [
            [left, top],
            [left + width, top],
            [left + width, top + height],
            [left, top + height],
        ]
        .map(|[x, y]| {
            let point = transform.map_point(Point2D::new(Length(x), Length(y)));
            [point.x.0, point.y.0]
        });
        Self::from_corners(corners)
    }

    fn from_corners(corners: [[f64; 2]; 4]) -> Option<Self> {
        if corners.iter().flatten().any(|value| !value.is_finite()) {
            return None;
        }
        let [x1, y1] = sub(corners[1], corners[0]);
        let [x2, y2] = sub(corners[3], corners[0]);
        if x1 * y2 == x2 * y1 {
            return None;
        }
        let (min, max) = corners
            .iter()
            .fold((corners[0], corners[0]), |(min, max), &p| {
                (
                    [min[0].min(p[0]), min[1].min(p[1])],
                    [max[0].max(p[0]), max[1].max(p[1])],
                )
            });
        Some(Self { min, max, corners })
    }

    fn overlaps(&self, other: &Self) -> bool {
        if self.min[1] >= other.max[1] || other.min[1] >= self.max[1] {
            return false;
        }
        self.entry_fraction(other, PlaneVector::zeros()).is_some()
    }

    fn entry_fraction(&self, other: &Self, motion: PlaneVector) -> Option<f64> {
        // The overlap interval on each separating axis is linear under translation.
        let mut first = 0.0_f64;
        let mut last = 1.0_f64;
        let overlaps = [self, other].into_iter().all(|quad| {
            [quad.corners[1], quad.corners[3]]
                .into_iter()
                .all(|corner| {
                    let [x, y] = sub(corner, quad.corners[0]);
                    let origin = self.corners[0];
                    let project = |p| {
                        let [px, py] = sub(p, origin);
                        px * -y + py * x
                    };
                    let range = |corners: [[f64; 2]; 4]| {
                        corners
                            .into_iter()
                            .map(project)
                            .fold((f64::INFINITY, f64::NEG_INFINITY), |(min, max), value| {
                                (min.min(value), max.max(value))
                            })
                    };
                    let (amin, amax) = range(self.corners);
                    let (bmin, bmax) = range(other.corners);
                    let velocity = motion.x * -y + motion.y * x;
                    if velocity == 0.0 {
                        return amin < bmax && bmin < amax;
                    }
                    let begin = (bmin - amax) / velocity;
                    let end = (bmax - amin) / velocity;
                    first = first.max(begin.min(end));
                    last = last.min(begin.max(end));
                    first < last
                })
        });
        overlaps.then_some(first)
    }
}

fn sub(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrow_phase_rejects_empty_space_inside_a_rotated_bound() {
        let diagonal = 0.5_f32.sqrt();
        let rotation =
            LocalTransform::from_coefficients([diagonal, diagonal, -diagonal, diagonal, 0.0, 0.0]);
        let bar = Quad::new(Rect::new(0.0, 0.0, 20.0, 2.0), rotation).unwrap();
        let outside = Quad::new(Rect::new(1.0, 9.0, 2.0, 2.0), LocalTransform::IDENTITY).unwrap();
        let intersects =
            Quad::new(Rect::new(5.0, 5.0, 2.0, 2.0), LocalTransform::IDENTITY).unwrap();
        assert!(!bar.overlaps(&outside));
        assert!(bar.overlaps(&intersects));
    }

    #[test]
    fn curved_shapes_reject_tangency_and_empty_bounding_box_corners() {
        let circle = |x, y| {
            Ellipse::new(
                PlaneVector::new(x, y),
                PlaneVector::repeat(1.0),
                xrack_runtime::Transform2D::IDENTITY,
            )
            .unwrap()
        };
        let origin = circle(0.0, 0.0);
        let tangent = 2.0_f64.sqrt();
        assert!(!origin.overlaps_ellipse(&circle(tangent, tangent)));
        assert!(!origin.overlaps_ellipse(&circle(1.5, 1.5)));
        assert!(origin.overlaps_ellipse(&circle(1.4, 1.4)));
        assert!(origin.overlaps_ellipse(&circle(0.0, 0.0)));

        let capsule = AreaGeometry::new(
            "capsule",
            Rect::new(0.0, 0.0, 20.0, 8.0),
            LocalTransform::IDENTITY,
        )
        .unwrap();
        let square = |x, y| {
            AreaGeometry::new(
                "rectangle",
                Rect::new(x, y, 1.0, 1.0),
                LocalTransform::IDENTITY,
            )
            .unwrap()
        };
        assert!(!capsule.overlaps(&square(0.0, 0.0)));
        assert!(!capsule.overlaps(&square(19.0, 7.0)));
        assert!(capsule.overlaps(&square(0.1, 3.5)));
        assert!(capsule.overlaps(&square(10.0, 0.1)));
        assert!(capsule.overlaps(&square(18.9, 3.5)));
        assert!(!capsule.overlaps(&square(-1.0, 3.5)));
    }

    #[test]
    fn ellipse_overlaps_use_the_full_affine_transform() {
        let diagonal = 0.5_f32.sqrt();
        let skewed = LocalTransform::from_coefficients([diagonal, diagonal, -0.8, 1.2, 0.0, 0.0]);
        let oval = AreaGeometry::new("ellipse", Rect::new(-5.0, -0.5, 10.0, 1.0), skewed).unwrap();
        let target = |kind, x, y| {
            AreaGeometry::new(kind, Rect::new(x, y, 0.4, 0.4), LocalTransform::IDENTITY).unwrap()
        };
        for kind in ["rectangle", "ellipse", "capsule"] {
            let corner = target(kind, -3.0, 2.6);
            let centerline = target(kind, -2.1, -2.1);
            assert!(!oval.overlaps(&corner));
            assert!(!corner.overlaps(&oval));
            assert!(oval.overlaps(&centerline));
            assert!(centerline.overlaps(&oval));
        }
        let zero_scale = LocalTransform::from_coefficients([1.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        assert!(AreaGeometry::new("ellipse", Rect::new(0.0, 0.0, 10.0, 5.0), zero_scale).is_none());
    }

    #[test]
    fn translated_rectangles_ellipses_and_capsules_cross_without_endpoint_overlap() {
        let shape = |kind, x| {
            AreaGeometry::new(kind, Rect::new(x, 0.0, 8.0, 3.0), LocalTransform::IDENTITY).unwrap()
        };
        for moving in ["rectangle", "ellipse", "capsule"] {
            for gate in ["rectangle", "ellipse", "capsule"] {
                let target = shape(gate, 0.0);
                let start = shape(moving, -20.0);
                assert!(!start.overlaps(&target));
                assert!(!shape(moving, 20.0).overlaps(&target));
                for entry in [
                    start.crossing_fraction(&target, PlaneVector::new(40.0, 0.0)),
                    target.crossing_fraction(&start, PlaneVector::new(-40.0, 0.0)),
                ] {
                    assert!(
                        entry.is_some_and(|fraction| (fraction - 0.3).abs() < 1e-8),
                        "{moving} through {gate}: {entry:?}"
                    );
                }
                assert!(
                    start
                        .crossing_fraction(&target, PlaneVector::new(11.0, 0.0))
                        .is_none()
                );
            }
        }
    }

    #[test]
    fn a_sweep_that_only_touches_the_edge_is_not_a_crossing() {
        let shape = |kind, x, y| {
            AreaGeometry::new(kind, Rect::new(x, y, 4.0, 4.0), LocalTransform::IDENTITY).unwrap()
        };
        for kind in ["rectangle", "ellipse"] {
            let target = shape(kind, 0.0, 0.0);
            let tangent = shape(kind, -10.0, 4.0);
            let inside = shape(kind, -10.0, 3.9);
            assert!(
                tangent
                    .crossing_fraction(&target, PlaneVector::new(20.0, 0.0))
                    .is_none()
            );
            assert!(
                inside
                    .crossing_fraction(&target, PlaneVector::new(20.0, 0.0))
                    .is_some()
            );
        }

        let gate = AreaGeometry::new(
            "capsule",
            Rect::new(0.0, 0.0, 12.0, 4.0),
            LocalTransform::IDENTITY,
        )
        .unwrap();
        let tangent = shape("ellipse", -10.0, 4.0);
        assert!(
            tangent
                .crossing_fraction(&gate, PlaneVector::new(30.0, 0.0))
                .is_none()
        );
    }
}
