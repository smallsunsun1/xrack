use std::{
    cell::RefCell,
    collections::{BTreeMap, VecDeque},
    rc::{Rc, Weak},
};

use xrack_runtime::{
    Area2DSignal, ItemKind, Length, MountedItem, Node, Point2D, SceneDelegateCommit, SceneFeature,
};

use crate::{LayoutNode, LayoutSpace, Rect, Transform2D};

type Pair = (u64, u64);
type LocalTransform = Transform2D<LayoutSpace, LayoutSpace>;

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
}

struct Transition {
    pair: Pair,
    tag: Rc<str>,
    signal: Area2DSignal,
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
        if self.state.borrow().pending.is_empty() {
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
    loop {
        let (event, listener) = {
            let mut state = state.borrow_mut();
            if state.generation != generation {
                return false;
            }
            let Some(event) = state.pending.pop_front() else {
                return false;
            };
            match event.signal {
                Area2DSignal::Entered => {
                    state.reported.insert(event.pair, event.tag.clone());
                }
                Area2DSignal::Exited => {
                    state.reported.remove(&event.pair);
                }
            }
            let listener = state.listeners.get(&event.pair.0).cloned();
            (event, listener)
        };
        if let Some(listener) = listener
            && let Ok(other) = i64::try_from(event.pair.1)
            && listener.deliver_area_2d(event.signal, &event.tag, other)
        {
            return true;
        }
    }
}

#[derive(Default)]
struct Snapshot {
    next_world: usize,
    listeners: BTreeMap<u64, MountedItem>,
    worlds: BTreeMap<usize, Vec<Collider>>,
}

struct Collider {
    id: u64,
    tag: Rc<str>,
    layer: u32,
    mask: u32,
    shape: Quad,
}

impl Snapshot {
    fn read(&mut self, node: &Node, item: &LayoutNode, mut world: usize, parent: LocalTransform) {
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
                world = self.next_world;
                LocalTransform::IDENTITY
            } else {
                LocalTransform::for_node(node, item.bounds).then(parent)
            };
        if node.kind == ItemKind::Area2D
            && let Some(mount) = node.mounted_item().filter(|mount| mount.is_live())
        {
            let id = mount.id().raw();
            let listener = mount.observes_area_2d();
            if listener {
                self.listeners.insert(id, mount.clone());
            }
            if let Some(shape) = Quad::new(item.bounds, transform) {
                let bits = |property| u32::try_from(node.int(property).unwrap_or(1)).unwrap_or(0);
                self.worlds.entry(world).or_default().push(Collider {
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
                    mask: if listener && node.boolean("monitoring", true) {
                        bits("collision-mask")
                    } else {
                        0
                    },
                    shape,
                });
            }
        }
        for (index, child) in node.materialized_children() {
            if let Some(child_layout) = item.child_at(index) {
                self.read(child, child_layout, world, transform);
            }
        }
    }

    fn overlaps(self) -> (BTreeMap<u64, MountedItem>, BTreeMap<Pair, Rc<str>>) {
        let mut result = BTreeMap::new();
        for mut shapes in self.worlds.into_values() {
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
        (self.listeners, result)
    }
}

impl Contacts {
    fn update(&mut self, scene: &Node, layout: &LayoutNode, generation: u64) {
        let mut snapshot = Snapshot::default();
        snapshot.read(scene, layout, 0, LocalTransform::IDENTITY);
        let (listeners, overlaps) = snapshot.overlaps();
        self.generation = generation;
        self.reported
            .retain(|pair, _| listeners.contains_key(&pair.0));
        self.listeners = listeners;
        self.pending.clear();
        self.pending.extend(
            self.reported
                .iter()
                .filter(|(pair, _)| !overlaps.contains_key(pair))
                .map(|(&pair, tag)| Transition {
                    pair,
                    tag: tag.clone(),
                    signal: Area2DSignal::Exited,
                }),
        );
        self.pending.extend(
            overlaps
                .into_iter()
                .filter(|(pair, _)| !self.reported.contains_key(pair))
                .map(|(pair, tag)| Transition {
                    pair,
                    tag,
                    signal: Area2DSignal::Entered,
                }),
        );
    }
}

struct Quad {
    min: [f64; 2],
    max: [f64; 2],
    corners: [[f64; 2]; 4],
}

impl Quad {
    fn new(bounds: Rect, transform: LocalTransform) -> Option<Self> {
        if bounds.width <= 0.0 || bounds.height <= 0.0 {
            return None;
        }
        let transform =
            xrack_runtime::Transform2D::from_coefficients(transform.coefficients().map(f64::from));
        let [left, top, width, height] =
            [bounds.x, bounds.y, bounds.width, bounds.height].map(f64::from);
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
        // A pair of edge normals per parallelogram is sufficient for SAT.
        [self, other].into_iter().all(|quad| {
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
                    amin < bmax && bmin < amax
                })
        })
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
}
