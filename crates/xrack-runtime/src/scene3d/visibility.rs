//! Conservative frustum queries for immutable posed scene models.
use crate::{
    Point2D,
    scene3d::bounds::{Bounds3D, BoundsTree},
    scene3d::pick::BoundsSegment,
    scene3d::{SceneCamera, SceneObject},
};
use nalgebra::Vector3;
use std::{
    ops::Range,
    sync::{Arc, Mutex, OnceLock},
};

pub(crate) const INDEX_THRESHOLD: usize = 32;
const LEAF_SIZE: usize = 8;
const FRUSTUM_PLANES: usize = 6;
const MAX_PLANES: usize = FRUSTUM_PLANES + super::MAX_SECTION_PLANES;
const ALL_PLANES: u16 = (1 << MAX_PLANES) - 1;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Plane {
    coefficients: [f64; 4],
    uncertainty: [f64; 4],
}

impl Plane {
    fn new(a: [f32; 4], b: [f32; 4], sign: f64) -> Self {
        let coefficients = std::array::from_fn(|i| f64::from(a[i]) + sign * f64::from(b[i]));
        // The GPU evaluates clip coordinates independently, then compares them.
        // Preserve both terms' rounding error even when their difference is tiny.
        let uncertainty =
            std::array::from_fn(|i| f64::from(a[i].abs()) + sign.abs() * f64::from(b[i].abs()));
        Self {
            coefficients,
            uncertainty,
        }
    }

    pub(super) fn section(equation: [f32; 4]) -> Option<Self> {
        (equation != [0.0; 4]).then(|| Self::new(equation, [0.0; 4], 1.0))
    }

    pub(super) fn crosses(&self, bounds: Bounds3D) -> bool {
        let (minimum, maximum, _) = self.extent(bounds);
        minimum < 0.0 && maximum > 0.0
    }

    pub(super) fn excludes(&self, bounds: Bounds3D) -> bool {
        let (_, maximum, padding) = self.extent(bounds);
        maximum < -padding
    }

    fn extent(&self, bounds: Bounds3D) -> (f64, f64, f64) {
        let mut low = self.coefficients[3];
        let mut high = low;
        let mut error = self.uncertainty[3];
        for axis in 0..3 {
            let a = f64::from(bounds.min[axis]);
            let b = f64::from(bounds.max[axis]);
            let x = self.coefficients[axis] * a;
            let y = self.coefficients[axis] * b;
            low += x.min(y);
            high += x.max(y);
            error += self.uncertainty[axis] * a.abs().max(b.abs());
        }
        (low, high, error * f64::from(32.0 * f32::EPSILON))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Frustum {
    planes: [Plane; MAX_PLANES],
    count: usize,
}

impl Frustum {
    /// Conservative union of the view translated along a prediction
    /// vector, expanded by a world-space retention margin.
    pub(super) fn swept(&self, delta: [f32; 3], margin: f32) -> Self {
        let mut result = self.clone();
        for plane in &mut result.planes[..self.count] {
            let [x, y, z, _] = plane.coefficients;
            let motion =
                x * f64::from(delta[0]) + y * f64::from(delta[1]) + z * f64::from(delta[2]);
            let extra = (-motion).max(0.) + f64::from(margin) * (x * x + y * y + z * z).sqrt();
            plane.coefficients[3] += extra;
            plane.uncertainty[3] += extra;
        }
        result
    }

    pub(crate) fn with_scoped_planes(&self, sections: &super::SectionPlanes, rank: u16) -> Self {
        let mut result = Self {
            planes: self.planes,
            count: self.count,
        };
        for (index, row) in sections.indexed_for_rank(rank) {
            if !sections.matches_rank(index, 0)
                && let Some(plane) = Plane::section(row)
            {
                result.planes[result.count] = plane;
                result.count += 1;
            }
        }
        result
    }

    fn with_sections(camera: &SceneCamera, base: [Plane; FRUSTUM_PLANES]) -> Self {
        let mut base = base.into_iter();
        let mut sections = camera
            .sections()
            .indexed_for_rank(0)
            .filter_map(|(_, plane)| Plane::section(plane));
        Self {
            planes: std::array::from_fn(|_| {
                base.next()
                    .or_else(|| sections.next())
                    .unwrap_or_else(|| Plane::new([0.0; 4], [0.0; 4], 1.0))
            }),
            count: FRUSTUM_PLANES + camera.sections().indexed_for_rank(0).count(),
        }
    }

    pub(crate) fn new(camera: &SceneCamera) -> Self {
        let [x, y, z, w] = camera.clip_rows();
        Self::with_sections(
            camera,
            [
                Plane::new(w, x, 1.0),
                Plane::new(w, x, -1.0),
                Plane::new(w, y, 1.0),
                Plane::new(w, y, -1.0),
                Plane::new(z, [0.0; 4], 1.0),
                Plane::new(w, z, -1.0),
            ],
        )
    }

    pub(crate) fn selection(camera: &SceneCamera, [start, end]: [Point2D; 2]) -> Option<Self> {
        let [sx, sy, ex, ey] = [start.x.0, start.y.0, end.x.0, end.y.0];
        if ![sx, sy, ex, ey].into_iter().all(f64::is_finite) {
            return None;
        }
        let [x, y, width, height] = camera.content_rect();
        let clamp = |low: f64, high: f64, offset: f64, size: f64| {
            [
                (low - offset).clamp(0.0, size),
                (high - offset).clamp(0.0, size),
            ]
        };
        let [left, right] = clamp(sx.min(ex), sx.max(ex), x, width);
        let [top, bottom] = clamp(sy.min(ey), sy.max(ey), y, height);
        if left >= right || top >= bottom {
            return None;
        }
        let [left, right] = [left, right].map(|v| 2.0 * (v / width) - 1.0);
        let [top, bottom] = [top, bottom].map(|v| 1.0 - 2.0 * (v / height));
        let [x, y, z, w] = camera.clip_rows();
        Some(Self::with_sections(
            camera,
            [
                Plane::new(x, w, -left),
                Plane::new(x.map(|v| -v), w, right),
                Plane::new(y, w, -bottom),
                Plane::new(y.map(|v| -v), w, top),
                Plane::new(z, [0.0; 4], 1.0),
                Plane::new(w, z, -1.0),
            ],
        ))
    }

    /// Visit the vertices of the convex intersection with a finite world box.
    pub(crate) fn clipped_box(&self, bounds: crate::Bounds3D, mut visit: impl FnMut(Vector3<f64>)) {
        if !bounds.valid() {
            return;
        }
        let point = |p: crate::Point3D| Vector3::new(p.x, p.y, p.z);
        let (min, max) = (point(bounds.min()), point(bounds.max()));
        let center = point(bounds.center());
        let (lower, upper) = (center - min, max - center);
        let half = lower.sup(&upper);
        let mut planes = [(Vector3::zeros(), 0.0); MAX_PLANES + 6];
        for axis in 0..3 {
            let mut normal = Vector3::zeros();
            normal[axis] = 1.0;
            planes[axis * 2] = (normal, lower[axis]);
            planes[axis * 2 + 1] = (-normal, upper[axis]);
        }

        let mut count = 6;
        for plane in &self.planes[..self.count] {
            let [x, y, z, w] = plane.coefficients;
            let normal = Vector3::new(x, y, z);
            let magnitude = normal.norm();
            let offset = normal.dot(&center) + w;
            let reach = normal.abs().dot(&half);
            if offset < -reach {
                return;
            }
            if offset < reach && magnitude > 0.0 {
                planes[count] = (normal / magnitude, offset / magnitude);
                count += 1;
            }
        }
        if count == 6 {
            for index in 0..8 {
                visit(Vector3::from(std::array::from_fn(|axis| {
                    if index & (1 << axis) == 0 {
                        min[axis]
                    } else {
                        max[axis]
                    }
                })));
            }
            return;
        }
        let planes = &planes[..count];
        let tolerance = 256.0 * f64::EPSILON * half.amax().max(1.0);
        // The clipped volume can include frustum corners and face intersections
        // that do not touch any of the original twelve box edges.
        for (i, &(a, x)) in planes.iter().enumerate() {
            for (j, &(b, y)) in planes.iter().enumerate().skip(i + 1) {
                let ab = a.cross(&b);
                for &(c, z) in &planes[j + 1..] {
                    let determinant = ab.dot(&c);
                    if determinant.abs() <= 32.0 * f64::EPSILON {
                        continue;
                    }
                    let p = -(b.cross(&c) * x + c.cross(&a) * y + ab * z) / determinant;
                    if p.iter().all(|coordinate| coordinate.is_finite())
                        && planes
                            .iter()
                            .all(|(normal, offset)| normal.dot(&p) + offset >= -tolerance)
                    {
                        visit(center + p);
                    }
                }
            }
        }
    }

    pub(crate) fn triangle_intersects(&self, points: [[f32; 3]; 3], planes: u16) -> bool {
        self.clip_polygon(points, planes, |_| {})
    }

    pub(crate) fn clipped_quad(
        &self,
        points: [[f32; 3]; 4],
        visit: impl FnMut(Vector3<f64>),
    ) -> bool {
        self.clip_polygon(points, ALL_PLANES, visit)
    }

    pub(crate) fn clipped_segment(
        &self,
        [start, end]: [crate::Point3D; 2],
    ) -> Option<[crate::Point3D; 2]> {
        let distance = |p: crate::Point3D, [a, b, c, d]: [f64; 4]| a * p.x + b * p.y + c * p.z + d;
        let (mut entry, mut exit) = (0.0_f64, 1.0_f64);
        for plane in &self.planes[..self.count] {
            let a = distance(start, plane.coefficients);
            let b = distance(end, plane.coefficients);
            if !a.is_finite() || !b.is_finite() || a < 0.0 && b < 0.0 {
                return None;
            }
            if a < 0.0 {
                entry = entry.max(a / (a - b));
            } else if b < 0.0 {
                exit = exit.min(a / (a - b));
            }
        }
        (entry <= exit).then(|| {
            [entry, exit].map(|t| {
                crate::Point3D::new(
                    start.x + t * (end.x - start.x),
                    start.y + t * (end.y - start.y),
                    start.z + t * (end.z - start.z),
                )
            })
        })
    }

    fn clip_polygon<const N: usize>(
        &self,
        points: [[f32; 3]; N],
        planes: u16,
        mut visit: impl FnMut(Vector3<f64>),
    ) -> bool {
        // A convex triangle or quad gains at most one vertex per clipping plane.
        let mut polygon = [[0.0; 3]; 4 + MAX_PLANES];
        let mut clipped = [[0.0; 3]; 4 + MAX_PLANES];
        polygon[..N].copy_from_slice(&points.map(|p| p.map(f64::from)));
        let mut count = N;
        for (index, plane) in self.planes[..self.count].iter().enumerate() {
            if planes & (1 << index) == 0 {
                continue;
            }
            let [a, b, c, d] = plane.coefficients;
            let distance = |[x, y, z]: [f64; 3]| a * x + b * y + c * z + d;
            let mut values = [0.0; 4 + MAX_PLANES];
            for (value, &point) in values[..count].iter_mut().zip(&polygon[..count]) {
                *value = distance(point);
            }
            let values = &values[..count];
            if values.iter().all(|&value| value >= 0.0) {
                continue;
            }
            if values.iter().all(|&value| value < 0.0) {
                return false;
            }
            let mut len = 0;
            for next in 0..count {
                let previous = if next == 0 { count - 1 } else { next - 1 };
                let a = values[previous];
                let b = values[next];
                if a < 0.0 && b > 0.0 || a > 0.0 && b < 0.0 {
                    let t = a / (a - b);
                    let Some(point) = clipped.get_mut(len) else {
                        return false;
                    };
                    *point = std::array::from_fn(|axis| {
                        t * polygon[next][axis] + (1.0 - t) * polygon[previous][axis]
                    });
                    len += 1;
                }
                if b >= 0.0 {
                    let Some(point) = clipped.get_mut(len) else {
                        return false;
                    };
                    *point = polygon[next];
                    len += 1;
                }
            }
            if len == 0 {
                return false;
            }
            count = len;
            std::mem::swap(&mut polygon, &mut clipped);
        }
        for &point in &polygon[..count] {
            visit(Vector3::from(point));
        }
        true
    }

    pub(crate) fn bounds_planes(&self, bounds: Bounds3D) -> Option<u16> {
        self.intersecting_planes(bounds, ALL_PLANES)
    }

    pub(crate) fn intersects(&self, bounds: Bounds3D) -> bool {
        self.intersecting_planes(bounds, ALL_PLANES).is_some()
    }

    /// Return the planes that still intersect the bounds, or reject the bounds.
    pub(crate) fn intersecting_planes(&self, bounds: Bounds3D, active: u16) -> Option<u16> {
        let mut remaining = active & ((1 << self.count) - 1);
        for (index, plane) in self.planes[..self.count].iter().enumerate() {
            let bit = 1 << index;
            if active & bit == 0 {
                continue;
            }
            let (low, high, padding) = plane.extent(bounds);
            if high < -padding {
                return None;
            }
            if low > padding {
                remaining &= !bit;
            }
        }
        Some(remaining)
    }
}

#[doc(hidden)]
#[derive(Debug)]
pub struct VisibilityIndex {
    union: Bounds3D,
    objects: Box<[Bounds3D]>,
    tree: OnceLock<BoundsTree<usize>>,
    links: OnceLock<RefitLinks>,
    view: Mutex<Option<RetainedView>>,
}

#[derive(Debug)]
struct RetainedView {
    frustum: Frustum,
    visible: Arc<SceneVisibility>,
    pending: Vec<u32>,
}

/// Built once per retained partition. Node indices are assigned in preorder,
/// so descending indices always visit children before their parents.
#[derive(Debug)]
struct RefitLinks {
    leaves: Vec<usize>,
    parents: Vec<usize>,
}

impl RefitLinks {
    fn new(tree: &BoundsTree<usize>) -> Self {
        let mut leaves = vec![0; tree.items.len()];
        let mut parents = vec![0; tree.nodes.len()];
        for (index, node) in tree.nodes.iter().enumerate() {
            if let Some(children) = node.children {
                for child in children {
                    parents[child] = index;
                }
            } else {
                for &row in &tree.items[node.range.clone()] {
                    leaves[row] = index;
                }
            }
        }
        Self { leaves, parents }
    }
}

impl VisibilityIndex {
    pub(super) fn refit(&mut self, objects: &[SceneObject], changed: &[u32]) -> Option<usize> {
        self.refit_bounds(objects.len(), changed, |i| {
            objects.get(i).map(SceneObject::world_bounds)
        })
    }

    pub(super) fn refit_bounds(
        &mut self,
        len: usize,
        changed: &[u32],
        mut get: impl FnMut(usize) -> Option<Bounds3D>,
    ) -> Option<usize> {
        if changed.is_empty() {
            return Some(0);
        }
        if len != self.objects.len() || changed.len() > len / 4 {
            return None;
        }
        let links = self.links.get_or_init(|| RefitLinks::new(self.tree()));
        let tree = self.tree.get_mut()?;
        let mut touched = Vec::new();
        for &row in changed {
            let index = row as usize;
            let bounds = get(index)?;
            if !bounds.is_finite() {
                return None;
            }
            if self.objects[index] == bounds {
                continue;
            }
            self.objects[index] = bounds;
            let mut n = links.leaves[index];
            loop {
                touched.push(n);
                if n == 0 {
                    break;
                }
                n = links.parents[n];
            }
        }
        touched.sort_unstable();
        touched.dedup();
        for &index in touched.iter().rev() {
            let node = &tree.nodes[index];
            let bounds = if let Some([a, b]) = node.children {
                tree.nodes[a].bounds.union(tree.nodes[b].bounds)
            } else {
                tree.items[node.range.clone()]
                    .iter()
                    .map(|&row| self.objects[row])
                    .reduce(Bounds3D::union)?
            };
            tree.nodes[index].bounds = bounds;
        }
        self.union = tree.nodes.first()?.bounds;
        let view = self
            .view
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(old) = view {
            if old.pending.len() + changed.len() > len / 4 {
                *view = None;
            } else {
                old.pending.extend_from_slice(changed);
            }
        }
        Some(touched.len())
    }

    // A different lens, pose, clip rect or section plane requires a fresh query.
    // The mask is shared with the renderer until a bit actually changes.
    pub(super) fn retained_view(
        &self,
        camera: &SceneCamera,
    ) -> (Arc<SceneVisibility>, Option<usize>) {
        self.links.get_or_init(|| RefitLinks::new(self.tree()));
        let frustum = Frustum::new(camera);
        let mut view = self
            .view
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(old) = view.as_mut().filter(|v| v.frustum == frustum) {
            let count = old.pending.len();
            for i in old.pending.drain(..) {
                let inside = frustum.intersects(self.objects[i as usize]);
                if old.visible.contains(i) != inside {
                    Arc::make_mut(&mut old.visible).flip(self.objects.len(), i as usize, inside);
                }
            }
            return (old.visible.clone(), Some(count));
        }
        let visible = Arc::new(self.visibility(camera));
        *view = Some(RetainedView {
            frustum,
            visible: visible.clone(),
            pending: Vec::new(),
        });
        (visible, None)
    }

    pub fn new(objects: &[SceneObject]) -> Option<Self> {
        Self::from_bounds(objects.iter().map(SceneObject::world_bounds).collect())
    }

    pub(super) fn from_bounds(bounds: Box<[Bounds3D]>) -> Option<Self> {
        if !bounds.iter().all(|bounds| bounds.is_finite()) {
            return None;
        }
        let union = bounds.iter().copied().reduce(Bounds3D::union)?;
        Some(Self {
            union,
            objects: bounds,
            tree: OnceLock::new(),
            links: OnceLock::new(),
            view: Mutex::default(),
        })
    }

    /// Query a moving stream without building an index for a single view.
    /// Runs with equal local bounds and basis are tested together first.
    pub fn visibility_for_instances(
        objects: &[SceneObject],
        camera: &SceneCamera,
    ) -> SceneVisibility {
        let frustum = Frustum::new(camera);
        let count = objects.len();
        let mut words = vec![0_u64; count.div_ceil(64)];
        let mut visible = 0;
        let mut mark = |index: usize| {
            words[index / 64] |= 1 << (index % 64);
            visible += 1;
        };
        let basis = |rows: [[f32; 4]; 3]| rows.map(|[a, b, c, _]| [a, b, c]);
        let mut first = 0;
        while first < count {
            let rows = objects[first].transform_rows();
            let linear = basis(rows);
            let bounds = objects[first].render_bounds();
            let mut low = rows.map(|row| row[3]);
            let mut high = low;
            let mut end = first + 1;
            while let Some(object) = objects.get(end) {
                let next = object.transform_rows();
                if basis(next) != linear || object.render_bounds() != bounds {
                    break;
                }
                for axis in 0..3 {
                    low[axis] = low[axis].min(next[axis][3]);
                    high[axis] = high[axis].max(next[axis][3]);
                }
                end += 1;
            }
            let local = Bounds3D {
                min: bounds.0,
                max: bounds.1,
            };
            let at = |translation: [f32; 3]| {
                local.transform(std::array::from_fn(|axis| {
                    let [x, y, z] = linear[axis];
                    [x, y, z, translation[axis]]
                }))
            };
            // Each axis of the conservative world interval is monotone
            // with translation. Its two extremes enclose the whole run.
            let run = at(low).union(at(high));
            if !run.is_finite() {
                return SceneVisibility::all(count);
            }
            match frustum.bounds_planes(run) {
                None => {}
                Some(0) => (first..end).for_each(&mut mark),
                Some(_) if end == first + 1 => mark(first),
                Some(planes) => {
                    for (index, object) in objects[first..end].iter().enumerate() {
                        if frustum
                            .intersecting_planes(object.world_bounds(), planes)
                            .is_some()
                        {
                            mark(first + index);
                        }
                    }
                }
            }
            first = end;
        }
        match visible {
            0 => SceneVisibility::none(),
            n if n == count => SceneVisibility::all(n),
            n => SceneVisibility {
                visible: n,
                mask: Mask::Mixed(words.into()),
            },
        }
    }

    pub fn visibility(&self, camera: &SceneCamera) -> SceneVisibility {
        let count = self.objects.len();
        let frustum = Frustum::new(camera);
        let Some(planes) = frustum.intersecting_planes(self.union, ALL_PLANES) else {
            return SceneVisibility::none();
        };
        if planes == 0 {
            return SceneVisibility::all(count);
        }
        let mut words = vec![0_u64; count.div_ceil(64)];
        let mut visible = 0;
        self.visit_visible(&frustum, planes, &mut |index, _| {
            words[index / 64] |= 1 << (index % 64);
            visible += 1;
        });
        match visible {
            0 => SceneVisibility::none(),
            n if n == count => SceneVisibility::all(n),
            n => SceneVisibility {
                visible: n,
                mask: Mask::Mixed(words.into()),
            },
        }
    }

    pub(crate) fn visit_selection(&self, frustum: &Frustum, mut visit: impl FnMut(usize, u16)) {
        if let Some(planes) = frustum.bounds_planes(self.union) {
            self.visit_visible(frustum, planes, &mut visit);
        }
    }

    fn visit_visible(&self, frustum: &Frustum, planes: u16, visit: &mut impl FnMut(usize, u16)) {
        if planes == 0 {
            for index in 0..self.objects.len() {
                visit(index, 0);
            }
        } else if self.objects.len() >= INDEX_THRESHOLD {
            self.visit(self.tree(), 0, frustum, planes, visit);
        } else {
            for (index, &bounds) in self.objects.iter().enumerate() {
                if let Some(remaining) = frustum.intersecting_planes(bounds, planes) {
                    visit(index, remaining);
                }
            }
        }
    }

    fn tree(&self) -> &BoundsTree<usize> {
        self.tree.get_or_init(|| {
            BoundsTree::new(
                self.objects
                    .iter()
                    .copied()
                    .zip(0..self.objects.len())
                    .collect(),
                LEAF_SIZE,
            )
        })
    }

    pub(crate) fn visit_sweep(
        &self,
        mut span: BoundsSegment,
        mut visit: impl FnMut(usize, f64) -> f64,
    ) {
        if span.entry(self.union).is_none() {
            return;
        }
        if self.objects.len() >= INDEX_THRESHOLD {
            span.visit(self.tree(), |&index, closest| visit(index, closest));
        } else {
            for (index, &bounds) in self.objects.iter().enumerate() {
                if span.entry(bounds).is_some() {
                    span.max = visit(index, span.max);
                }
            }
        }
    }

    pub(crate) fn visit_nearest(
        &self,
        point: Vector3<f64>,
        mut limit: f64,
        mut visit: impl FnMut(usize, f64) -> f64,
    ) {
        if self.union.distance_squared(point) > limit {
            return;
        }
        if self.objects.len() >= INDEX_THRESHOLD {
            self.tree().visit_nearest(
                limit,
                |bounds| bounds.distance_squared(point),
                |&index, limit| {
                    if self.objects[index].distance_squared(point) <= limit {
                        visit(index, limit)
                    } else {
                        limit
                    }
                },
            );
        } else {
            for (index, &bounds) in self.objects.iter().enumerate() {
                if bounds.distance_squared(point) <= limit {
                    limit = visit(index, limit);
                }
            }
        }
    }

    fn visit(
        &self,
        tree: &BoundsTree<usize>,
        index: usize,
        frustum: &Frustum,
        planes: u16,
        mark: &mut impl FnMut(usize, u16),
    ) {
        let node = &tree.nodes[index];
        let Some(planes) = frustum.intersecting_planes(node.bounds, planes) else {
            return;
        };
        if planes == 0 {
            for &index in &tree.items[node.range.clone()] {
                mark(index, 0);
            }
        } else if let Some([a, b]) = node.children {
            self.visit(tree, a, frustum, planes, mark);
            self.visit(tree, b, frustum, planes, mark);
        } else {
            for &index in &tree.items[node.range.clone()] {
                if let Some(remaining) = frustum.intersecting_planes(self.objects[index], planes) {
                    mark(index, remaining);
                }
            }
        }
    }
}

/// Camera visibility in GPU instance order. Unchecked offscreen bounds remain conservative.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneVisibility {
    visible: usize,
    mask: Mask,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Mask {
    All,
    None,
    Mixed(Box<[u64]>),
}

impl SceneVisibility {
    fn flip(&mut self, count: usize, index: usize, inside: bool) {
        if inside {
            self.visible += 1;
        } else {
            self.visible -= 1;
        }
        if self.visible == count {
            self.mask = Mask::All;
            return;
        }
        if self.visible == 0 {
            self.mask = Mask::None;
            return;
        }
        if !matches!(self.mask, Mask::Mixed(_)) {
            let fill = if matches!(self.mask, Mask::All) {
                u64::MAX
            } else {
                0
            };
            let mut words = vec![fill; count.div_ceil(64)];
            if !count.is_multiple_of(64) {
                words[count / 64] &= (1u64 << (count % 64)) - 1;
            }
            self.mask = Mask::Mixed(words.into());
        }
        if let Mask::Mixed(words) = &mut self.mask {
            words[index / 64] ^= 1u64 << (index % 64);
        }
    }

    pub(crate) fn from_layers(objects: &[SceneObject], layers: u64) -> Self {
        if layers == 0 {
            return Self::none();
        }
        Self::matching(objects, |object| object.layers & layers != 0)
    }

    pub(crate) fn matching(
        objects: &[SceneObject],
        included: impl Fn(&SceneObject) -> bool,
    ) -> Self {
        let mut words = vec![0u64; objects.len().div_ceil(64)];
        let mut count = 0;
        for (index, object) in objects.iter().enumerate() {
            if included(object) {
                words[index / 64] |= 1 << (index % 64);
                count += 1;
            }
        }
        match count {
            0 => Self::none(),
            count if count == objects.len() => Self::all(count),
            visible => Self {
                visible,
                mask: Mask::Mixed(words.into()),
            },
        }
    }

    /// The indices are distinct and in the same instance order as the geometry.
    pub(crate) fn excluding(count: usize, indices: impl Iterator<Item = usize>) -> Self {
        let mut indices = indices.peekable();
        if indices.peek().is_none() {
            return Self::all(count);
        }
        let mut words = vec![u64::MAX; count.div_ceil(64)];
        if let Some(last) = words.last_mut() {
            *last >>= (64 - count % 64) % 64;
        }
        let mut visible = count;
        for index in indices {
            words[index / 64] &= !(1 << (index % 64));
            visible -= 1;
        }
        if visible == 0 {
            Self::none()
        } else {
            Self {
                visible,
                mask: Mask::Mixed(words.into()),
            }
        }
    }

    #[doc(hidden)]
    pub fn intersect(a: &std::sync::Arc<Self>, b: &std::sync::Arc<Self>) -> std::sync::Arc<Self> {
        match (&a.mask, &b.mask) {
            (Mask::None, _) | (_, Mask::All) => a.clone(),
            (_, Mask::None) | (Mask::All, _) => b.clone(),
            (Mask::Mixed(a_words), Mask::Mixed(b_words)) => {
                let words: Box<[_]> = a_words.iter().zip(b_words).map(|(&a, &b)| a & b).collect();
                let visible = words.iter().map(|word| word.count_ones() as usize).sum();
                if visible == a.visible {
                    a.clone()
                } else if visible == b.visible {
                    b.clone()
                } else if visible == 0 {
                    std::sync::Arc::new(Self::none())
                } else {
                    std::sync::Arc::new(Self {
                        visible,
                        mask: Mask::Mixed(words),
                    })
                }
            }
        }
    }

    #[doc(hidden)]
    pub fn union(a: &std::sync::Arc<Self>, b: &std::sync::Arc<Self>) -> std::sync::Arc<Self> {
        match (&a.mask, &b.mask) {
            (Mask::All, _) | (_, Mask::None) => a.clone(),
            (_, Mask::All) | (Mask::None, _) => b.clone(),
            (Mask::Mixed(a_words), Mask::Mixed(b_words)) => {
                let words: Box<[_]> = a_words.iter().zip(b_words).map(|(&a, &b)| a | b).collect();
                let visible = words.iter().map(|word| word.count_ones() as usize).sum();
                if visible == a.visible {
                    a.clone()
                } else if visible == b.visible {
                    b.clone()
                } else {
                    std::sync::Arc::new(Self {
                        visible,
                        mask: Mask::Mixed(words),
                    })
                }
            }
        }
    }
    pub fn all(count: usize) -> Self {
        Self {
            visible: count,
            mask: Mask::All,
        }
    }

    pub fn none() -> Self {
        Self {
            visible: 0,
            mask: Mask::None,
        }
    }

    pub fn visible_count(&self) -> usize {
        self.visible
    }

    pub fn contains(&self, index: u32) -> bool {
        match &self.mask {
            Mask::All => true,
            Mask::None => false,
            Mask::Mixed(words) => {
                let index = index as usize;
                words
                    .get(index / 64)
                    .is_some_and(|word| word & (1 << (index % 64)) != 0)
            }
        }
    }

    /// Keep the original order and storage of GPU instances, splitting on holes.
    pub fn runs(&self, range: Range<u32>) -> impl Iterator<Item = Range<u32>> + '_ {
        let mut cursor = range.start;
        std::iter::from_fn(move || {
            if cursor >= range.end {
                return None;
            }
            match &self.mask {
                Mask::All => Some(std::mem::replace(&mut cursor, range.end)..range.end),
                Mask::None => None,
                Mask::Mixed(words) => {
                    let start = next_bit(words, cursor, range.end, true);
                    if start == range.end {
                        return None;
                    }
                    cursor = next_bit(words, start, range.end, false);
                    Some(start..cursor)
                }
            }
        })
    }
}

fn next_bit(words: &[u64], start: u32, end: u32, value: bool) -> u32 {
    let start_word = start / 64;
    for word_index in start_word..end.div_ceil(64) {
        let bits = words[word_index as usize];
        let mut matches = if value { bits } else { !bits };
        if word_index == start_word {
            matches &= u64::MAX << (start % 64);
        }
        if matches != 0 {
            return (word_index * 64 + matches.trailing_zeros()).min(end);
        }
    }
    end
}

#[cfg(test)]
mod selection_tests {
    use super::*;
    use crate::{
        Length,
        scene3d::camera::{CameraNode, SceneCameraSettings},
    };
    use nalgebra::UnitQuaternion;

    #[test]
    fn moving_instance_runs_match_the_index_at_frustum_boundaries() {
        use crate::{Color, scene3d::Mesh3D};

        let settings =
            SceneCameraSettings::orthographic(4.0, 2.0, 0.5, 15.0).expect("valid test camera");
        let objects: Vec<_> = (0..120)
            .map(|index| {
                let placement = f64::from(index % 40) * 0.1 - 1.95;
                let (offset, scale) = match index / 40 {
                    0 => (0.0, [0.6, 0.4, 0.3]),
                    1 => (20.0, [-0.6, 0.4, 0.3]),
                    _ => (0.0, [0.03; 3]),
                };
                SceneObject::from_mesh(
                    index.to_string(),
                    Mesh3D::Box,
                    [placement + offset, 0.0, 0.0],
                    scale,
                    [0.0; 3],
                    Color(0xffff_ffff),
                )
                .expect("valid test placement")
            })
            .collect();
        let index = VisibilityIndex::new(&objects).expect("finite test geometry");
        for x in [0.0, 0.5, -0.5, 20.0, 40.0] {
            let camera = SceneCamera::from_node(
                &CameraNode {
                    eye: Vector3::new(x, 0.0, 8.0),
                    rotation: UnitQuaternion::identity(),
                    settings: settings.clone(),
                    lod_bias: 1.0,
                    layers: 1,
                },
                [400.0, 200.0],
            )
            .expect("valid frame");
            assert_eq!(
                VisibilityIndex::visibility_for_instances(&objects, &camera),
                index.visibility(&camera),
            );
        }
    }

    #[test]
    fn selection_clips_triangles_and_respects_letterbox_and_depth() {
        let settings =
            SceneCameraSettings::orthographic(2.0, 2.0, 0.5, 10.0).expect("valid test camera");
        let camera = SceneCamera::from_node(
            &CameraNode {
                eye: Vector3::new(0.0, 0.0, 8.0),
                rotation: UnitQuaternion::identity(),
                settings,
                lod_bias: 1.0,
                layers: 1,
            },
            [300.0, 200.0],
        )
        .expect("valid frame");
        let point = |x, y| Point2D::new(Length(x), Length(y));
        assert_eq!(camera.content_rect(), [50.0, 0.0, 200.0, 200.0]);
        assert!(Frustum::selection(&camera, [point(5.0, 10.0), point(49.0, 190.0)]).is_none());
        let region = Frustum::selection(&camera, [point(140.0, 90.0), point(160.0, 110.0)])
            .expect("inside active camera");
        let big = [[-2.0, -1.0, 0.0], [2.0, -1.0, 0.0], [0.0, 2.0, 0.0]];
        assert!(region.triangle_intersects(big, ALL_PLANES));
        assert!(!region.triangle_intersects(big.map(|[x, y, _]| [x, y, 7.6]), ALL_PLANES));
        assert!(!region.triangle_intersects(big.map(|[x, y, _]| [x, y, -2.2]), ALL_PLANES));

        let diagonal = [[-1.8, -0.6, 0.0], [-1.8, 1.8, 0.0], [1.2, 1.8, 0.0]];
        let bounds = diagonal
            .map(Bounds3D::point)
            .into_iter()
            .reduce(Bounds3D::union)
            .expect("three vertices");
        assert!(region.intersects(bounds));
        assert!(!region.triangle_intersects(diagonal, ALL_PLANES));
        let crossing_near = [[-2.0, -1.0, 7.8], [2.0, -1.0, 7.8], [0.0, 2.0, 6.5]];
        assert!(region.triangle_intersects(crossing_near, ALL_PLANES));
    }
}
