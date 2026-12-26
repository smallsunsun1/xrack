//! XZ broad phase. Query results are sorted by the caller's stable key, so
//! spatial partitioning does not change tie breaks between adjacent cells.
use crate::transform::GlobalTransform;
use crate::{AnimationState, Instance3D, SceneFrame, SceneRow};
use std::collections::HashMap;
use std::hash::Hash;
use xrack_ecs::{Entity, Revision, World};

pub struct SpatialGrid<K> {
    size: f64,
    points: HashMap<K, [f64; 2]>,
    cells: HashMap<[i32; 2], Vec<K>>,
}
impl<K: Copy + Ord + Hash> SpatialGrid<K> {
    pub fn new(cell_side: f64) -> Self {
        Self {
            size: if cell_side.is_finite() && cell_side > 0. {
                cell_side
            } else {
                1.
            },
            points: HashMap::new(),
            cells: HashMap::new(),
        }
    }
    fn cell(&self, p: [f64; 2]) -> [i32; 2] {
        p.map(|v| (v / self.size).floor() as i32)
    }
    pub fn remove(&mut self, key: K) -> bool {
        let Some(p) = self.points.remove(&key) else {
            return false;
        };
        let cell = self.cell(p);
        if let Some(bucket) = self.cells.get_mut(&cell) {
            bucket.retain(|&k| k != key);
            if bucket.is_empty() {
                self.cells.remove(&cell);
            }
        }
        true
    }
    pub fn set(&mut self, key: K, point: [f64; 2]) -> bool {
        if !point.iter().all(|x| x.is_finite()) {
            return false;
        }
        let cell = self.cell(point);
        if let Some(&old) = self.points.get(&key) {
            if self.cell(old) == cell {
                self.points.insert(key, point);
                return true;
            }
            self.remove(key);
        }
        self.points.insert(key, point);
        self.cells.entry(cell).or_default().push(key);
        true
    }
    /// Inclusive center bounds. Pad by object extents to keep partial objects.
    pub fn query(&self, min: [f64; 2], max: [f64; 2], out: &mut Vec<K>) {
        out.clear();
        self.visit(min, max, |key| out.push(key));
        out.sort_unstable();
    }
    /// Unordered, allocation-free traversal for reductions with an explicit
    /// tie break (e.g. closest hit). Use query for ordered event delivery.
    pub fn visit(&self, min: [f64; 2], max: [f64; 2], mut visit: impl FnMut(K)) {
        self.visit_cells(min, max, |key| {
            let p = self.points[&key];
            if p[0] >= min[0] && p[0] <= max[0] && p[1] >= min[1] && p[1] <= max[1] {
                visit(key);
            }
        });
    }
    /// Broad-phase candidates only. A caller with a packed position table
    /// can apply its own exact test without another hash lookup per candidate.
    pub(crate) fn visit_cells(&self, min: [f64; 2], max: [f64; 2], mut visit: impl FnMut(K)) {
        if (0..2).any(|i| !min[i].is_finite() || !max[i].is_finite() || min[i] > max[i]) {
            return;
        }
        let a = self.cell(min);
        let b = self.cell(max);
        let span = |n: usize| u64::from(a[n].abs_diff(b[n])) + 1;
        if span(0).saturating_mul(span(1)) > self.points.len() as u64 {
            for &key in self.points.keys() {
                visit(key);
            }
        } else {
            for x in a[0]..=b[0] {
                for z in a[1]..=b[1] {
                    if let Some(bucket) = self.cells.get(&[x, z]) {
                        for &key in bucket {
                            visit(key);
                        }
                    }
                }
            }
        }
    }
    pub fn nearby(&self, center: [f64; 2], radius: f64, out: &mut Vec<K>) {
        self.query(center.map(|v| v - radius), center.map(|v| v + radius), out);
        out.retain(|k| {
            let [x, z] = self.points[k];
            (x - center[0]).hypot(z - center[1]) <= radius
        });
    }
}

/// Keep one index across simulation steps and camera queries. Entity order
/// is creation order, including after a recycled slot receives a new generation.
pub struct SceneIndex<K> {
    cursor: Revision,
    grid: SpatialGrid<Entity>,
    scratch: Vec<Entity>,
    kind: std::marker::PhantomData<K>,
}
impl<K: Copy + Send + Sync + 'static> SceneIndex<K> {
    pub fn new(world: &World, cell_side: f64) -> Self {
        let mut index = Self {
            cursor: Revision::default(),
            grid: SpatialGrid::new(cell_side),
            scratch: Vec::new(),
            kind: std::marker::PhantomData,
        };
        index.sync(world);
        index
    }
    pub fn sync(&mut self, world: &World) {
        let cursor = self.cursor;
        if cursor == world.revision() {
            return;
        }
        let global = world.lookup::<GlobalTransform>();
        let retired = world.removed_since::<Instance3D<K>>(cursor);
        let detached = world.removed_since::<GlobalTransform>(cursor);
        if retired.is_none() || detached.is_none() {
            self.grid.cells.clear();
            self.grid.points.clear();
            let instances = world.query::<Instance3D<K>>();
            self.grid.points.reserve(instances.size_hint().0);
            for (id, obj) in instances {
                let p = global(id).map_or(obj.transform, |g| g.current).origin();
                let point = [p.x, p.z];
                if point.iter().all(|v| v.is_finite()) {
                    let cell = self.grid.cell(point);
                    self.grid.points.insert(id, point);
                    self.grid.cells.entry(cell).or_default().push(id);
                }
            }
        } else {
            let instances = world.lookup::<Instance3D<K>>();
            for id in retired
                .into_iter()
                .flatten()
                .chain(detached.into_iter().flatten())
            {
                match instances(id) {
                    None => {
                        self.grid.remove(id);
                    }
                    Some(obj) => {
                        let p = global(id).map_or(obj.transform, |g| g.current).origin();
                        if !self.grid.set(id, [p.x, p.z]) {
                            self.grid.remove(id);
                        }
                    }
                }
            }
            for (id, obj) in world.changed::<Instance3D<K>>(cursor) {
                if global(id).is_none() {
                    let p = obj.transform.origin();
                    if !self.grid.set(id, [p.x, p.z]) {
                        self.grid.remove(id);
                    }
                }
            }
            for (id, g) in world.changed::<GlobalTransform>(cursor) {
                if instances(id).is_some() {
                    let p = g.current.origin();
                    if !self.grid.set(id, [p.x, p.z]) {
                        self.grid.remove(id);
                    }
                }
            }
        }
        self.cursor = world.revision();
    }
    pub fn view(&mut self, world: &World, min: [f64; 2], max: [f64; 2]) -> SceneFrame<K> {
        self.sync(world);
        self.grid.query(min, max, &mut self.scratch);
        let instances = world.lookup::<Instance3D<K>>();
        let animation = world.lookup::<AnimationState>();
        let global = world.lookup::<GlobalTransform>();
        let mut rows = Vec::with_capacity(self.scratch.len());
        for &entity in &self.scratch {
            if let Some(mut instance) = instances(entity).copied() {
                if let Some(g) = global(entity) {
                    instance.transform = g.current;
                }
                rows.push(SceneRow {
                    entity,
                    instance,
                    animation: animation(entity).copied(),
                });
            }
        }
        SceneFrame { rows }
    }
}

#[test]
fn moving_between_cells_and_view_order() {
    let mut grid = SpatialGrid::new(2.);
    let mut hits = vec![];
    for i in 0..80 {
        grid.set(i, [i as f64 - 40., 0.]);
    }
    grid.set(79, [-0.1, -0.5]);
    grid.remove(40);
    grid.nearby([0., 0.], 1., &mut hits);
    assert_eq!(hits, [39, 41, 79]);
    grid.query([-1e30; 2], [1e30; 2], &mut hits);
    assert_eq!(hits.len(), 79);
    let mut w = World::new();
    let mut ids = vec![];
    for x in [1., -1., 3.] {
        ids.push(w.spawn((Instance3D {
            prefab: 1_u8,
            transform: crate::transform::LocalTransform::at(x, 0., 0.).0,
        },)));
    }
    let mut index = SceneIndex::<u8>::new(&w, 1.);
    let frame = index.view(&w, [-2.; 2], [2.; 2]);
    assert_eq!(
        frame
            .rows()
            .iter()
            .map(|row| row.entity)
            .collect::<Vec<_>>(),
        ids[..2]
    );

    use crate::transform::{LocalTransform, TransformGraph};
    w.get_mut::<Instance3D<u8>>(ids[0]).unwrap().transform = LocalTransform::at(4., 0., 0.).0;
    assert_eq!(index.view(&w, [-2.; 2], [2.; 2]).rows().len(), 1);
    let mut graph = TransformGraph::default();
    w.insert(ids[0], LocalTransform::at(1., 0., 1.)).unwrap();
    graph.sync(&mut w, 1);
    assert_eq!(index.view(&w, [-2.; 2], [2.; 2]).rows().len(), 2);
    w.insert(ids[0], LocalTransform::at(8., 0., 1.)).unwrap();
    graph.sync(&mut w, 2);
    assert_eq!(index.view(&w, [-2.; 2], [2.; 2]).rows().len(), 1);
    w.remove::<LocalTransform>(ids[0]);
    graph.sync(&mut w, 3);
    w.despawn(ids[1]);
    let new = w.spawn((Instance3D {
        prefab: 2_u8,
        transform: LocalTransform::at(1., 0., 0.).0,
    },));
    assert_eq!(index.view(&w, [-2.; 2], [2.; 2]).rows()[0].entity, new);
    assert!(
        index
            .view(&World::new(), [-2.; 2], [2.; 2])
            .rows()
            .is_empty()
    );
}
