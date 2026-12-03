//! Waypoint projection and distance-based sampling shared by both UI backends.

mod sweep;

use std::sync::{Arc, Mutex, OnceLock};

use nalgebra::Vector3;

use super::{
    MAX_IMPORTED_VERTICES, Mesh3D, MeshVertex, hierarchy::SceneTransform,
    mesh::geometry::GeometryCache,
};
use crate::{Color, Point3D, RecordList, Value, VecModel, Vector3D};
pub(super) use sweep::Sweep;

const MAX_PATH_POINTS: usize = 2048;
const SPLINE_STEPS: usize = 32;

#[doc(hidden)]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScenePathPoints(Arc<[Vector3<f64>]>);

impl ScenePathPoints {
    pub fn from_model<T: Clone + 'static>(
        model: &VecModel<T>,
        read: impl Fn(T) -> Option<Point3D>,
    ) -> Self {
        Self(
            (0..model.len().min(MAX_PATH_POINTS))
                .filter_map(|row| model.row_at(row as i64))
                .filter_map(read)
                .map(|point| Vector3::new(point.x, point.y, point.z))
                .filter(|point| {
                    point
                        .iter()
                        .all(|v| v.is_finite() && v.abs() <= 1_000_000.0)
                })
                .collect(),
        )
    }

    pub fn from_records(model: &RecordList) -> Self {
        Self::from_model(model.model(), |row| match row.field("position") {
            Some(Value::Point3D(point)) => Some(*point),
            _ => None,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct ScenePath {
    pub(super) points: ScenePathPoints,
    pub(super) closed: bool,
    pub(super) smooth: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct PathFollower {
    pub(super) target: Box<str>,
    pub(super) progress: f64,
    pub(super) offset: Vector3<f32>,
    pub(super) orient: bool,
    pub(super) up: Option<Vector3D>,
}

#[derive(Debug)]
pub(super) struct PathFrame {
    path: ScenePath,
    transform: SceneTransform,
    prepared: OnceLock<Option<PreparedPath>>,
}

impl PathFrame {
    pub(super) fn new(
        path: ScenePath,
        transform: SceneTransform,
        prepared: Option<Option<PreparedPath>>,
    ) -> Self {
        Self {
            path,
            transform,
            prepared: prepared.map_or_else(OnceLock::new, OnceLock::from),
        }
    }

    pub(super) fn prepared(&self) -> Option<&PreparedPath> {
        self.prepared
            .get_or_init(|| self.path.prepare(self.transform))
            .as_ref()
    }
}

impl PartialEq for PathFrame {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path && self.transform == other.transform
    }
}

type Point = Vector3<f64>;

#[derive(Debug)]
struct Segment {
    start: Point,
    linear: Point,
    quadratic: Point,
    cubic: Point,
}

impl Segment {
    fn line(start: Point, end: Point) -> Self {
        Self {
            start,
            linear: end - start,
            quadratic: Point::zeros(),
            cubic: Point::zeros(),
        }
    }

    fn spline(previous: Point, start: Point, end: Point, next: Point) -> Self {
        let start_tangent = 0.5 * (end - previous);
        let end_tangent = 0.5 * (next - start);
        Self {
            start,
            linear: start_tangent,
            quadratic: 3.0 * (end - start) - 2.0 * start_tangent - end_tangent,
            cubic: 2.0 * (start - end) + start_tangent + end_tangent,
        }
    }

    fn point(&self, t: f64) -> Point {
        self.start + t * (self.linear + t * (self.quadratic + t * self.cubic))
    }

    fn tangent(&self, t: f64) -> Option<Point> {
        (self.linear + t * (2.0 * self.quadratic + 3.0 * t * self.cubic))
            .try_normalize(1e-12)
            .or_else(|| (self.point(1.0) - self.start).try_normalize(1e-12))
    }
}

#[derive(Clone, Copy, Debug)]
struct ArcSample {
    distance: f64,
    segment: usize,
    t: f64,
}

#[derive(Debug)]
pub(super) struct PreparedPath {
    segments: Vec<Segment>,
    distances: Vec<ArcSample>,
    closed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum PathMeshStyle {
    Guide(Color),
    Sweep(Sweep),
}

impl ScenePath {
    pub(super) fn mesh(&self, style: PathMeshStyle) -> Option<Mesh3D> {
        type Recipe = (ScenePath, PathMeshStyle);
        static CACHE: Mutex<GeometryCache<Recipe, MAX_IMPORTED_VERTICES>> =
            Mutex::new(GeometryCache::new());

        let recipe = (self.clone(), style);
        if let Some(mesh) = CACHE.lock().ok().and_then(|mut cache| cache.get(&recipe)) {
            return Some(mesh);
        }
        let path = self.prepare(SceneTransform::identity())?;
        let mesh = match style {
            PathMeshStyle::Guide(color) => path.guide_mesh(color),
            PathMeshStyle::Sweep(sweep) => sweep.mesh(&path.segments, self.closed, self.smooth),
        }?;
        if let Ok(mut cache) = CACHE.lock() {
            if let Some(existing) = cache.get(&recipe) {
                return Some(existing);
            }
            cache.insert(recipe, mesh.clone());
        }
        Some(mesh)
    }
}

impl PreparedPath {
    fn guide_mesh(&self, color: Color) -> Option<Mesh3D> {
        let vertex = |sample: ArcSample| MeshVertex {
            position: self.segments[sample.segment]
                .point(sample.t)
                .cast::<f32>()
                .into(),
            normal: [0.0, 1.0, 0.0],
            uv: [0.0; 2],
            uv1: [0.0; 2],
            color: [1.0; 4],
        };
        let vertices = self
            .distances
            .windows(2)
            .flat_map(|pair| [vertex(pair[0]), vertex(pair[1])])
            .collect();
        Mesh3D::prepare_path_guide(vertices, color)
    }
}

impl ScenePath {
    pub(super) fn prepare(&self, transform: SceneTransform) -> Option<PreparedPath> {
        let linear = transform.linear.cast::<f64>();
        let origin = transform.origin.cast::<f64>();
        let mut points: Vec<_> = self.points.0.iter().map(|p| origin + linear * p).collect();
        points.dedup();
        if self.closed && points.first() == points.last() {
            points.pop();
        }
        let count = points.len();
        if count < 2 {
            return None;
        }
        let segment_count = if self.closed { count } else { count - 1 };
        let steps = if self.smooth { SPLINE_STEPS } else { 1 };
        let mut segments = Vec::with_capacity(segment_count);
        let mut distances = Vec::with_capacity(segment_count * steps + 1);
        distances.push(ArcSample {
            distance: 0.0,
            segment: 0,
            t: 0.0,
        });
        let mut distance = 0.0;
        let mut previous = points[0];
        for index in 0..segment_count {
            let start = points[index];
            let end = points[(index + 1) % count];
            let segment = if self.smooth {
                let before = if self.closed {
                    (index + count - 1) % count
                } else {
                    index.saturating_sub(1)
                };
                let after = if self.closed {
                    (index + 2) % count
                } else {
                    (index + 2).min(count - 1)
                };
                Segment::spline(points[before], start, end, points[after])
            } else {
                Segment::line(start, end)
            };
            for step in 1..=steps {
                let t = step as f64 / steps as f64;
                let point = segment.point(t);
                let next_distance = distance + (point - previous).norm();
                if next_distance > distance {
                    distance = next_distance;
                    distances.push(ArcSample {
                        distance,
                        segment: index,
                        t,
                    });
                }
                previous = point;
            }
            segments.push(segment);
        }
        (distance.is_finite() && distance > 1e-9).then_some(PreparedPath {
            segments,
            distances,
            closed: self.closed,
        })
    }
}

impl PreparedPath {
    pub(super) fn length(&self) -> f64 {
        self.distances.last().map_or(0.0, |sample| sample.distance)
    }

    pub(super) fn sample(&self, progress: f64) -> Option<(Vector3<f32>, Option<Vector3<f32>>)> {
        if !progress.is_finite() {
            return None;
        }
        let progress = if self.closed {
            progress.rem_euclid(1.0)
        } else {
            progress.clamp(0.0, 1.0)
        };
        let distance = progress * self.distances.last()?.distance;
        let index = self
            .distances
            .partition_point(|sample| sample.distance < distance)
            .max(1);
        let [lower, upper] = self.distances.get(index - 1..=index)? else {
            return None;
        };
        let lower_t = if lower.segment == upper.segment {
            lower.t
        } else {
            0.0
        };
        let fraction = (distance - lower.distance) / (upper.distance - lower.distance);
        let t = lower_t + (upper.t - lower_t) * fraction;
        let segment = self.segments.get(upper.segment)?;
        Some((
            segment.point(t).cast(),
            segment.tangent(t).map(|v| v.cast()),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(points: &[[f64; 3]], smooth: bool, closed: bool) -> ScenePath {
        ScenePath {
            points: ScenePathPoints(points.iter().copied().map(Point::from).collect()),
            smooth,
            closed,
        }
    }

    #[test]
    fn closed_sweep_has_matching_seam_frames_and_distinct_uvs() -> Result<(), &'static str> {
        let centerline = path(
            &[
                [0.0, 0.0, 0.0],
                [0.0, 1.5, 0.0],
                [1.0, 2.2, 0.7],
                [2.0, 1.3, 1.5],
                [0.8, 0.2, -0.4],
            ],
            true,
            true,
        );
        let sweep = Sweep::new("tube", 0.4, Vector3D::new(0.0, 1.0, 0.0), 8, true)
            .ok_or("expected a valid tube profile")?;
        let mesh = centerline
            .mesh(PathMeshStyle::Sweep(sweep))
            .ok_or("missing tube")?;
        let vertices = mesh.vertices();
        let ring_width = 8 * 6;
        let last_span = vertices.len() - ring_width;
        for side in 0..8 {
            let first = vertices[side * 6];
            let last = vertices[last_span + side * 6 + 2];
            assert_eq!(first.position, last.position);
            assert_eq!(first.normal, last.normal);
            assert_eq!(first.uv, [0.0, side as f32 / 8.0]);
            assert_eq!(last.uv, [1.0, side as f32 / 8.0]);
        }
        assert!(vertices.iter().all(|vertex| {
            vertex
                .position
                .iter()
                .chain(&vertex.normal)
                .all(|v| v.is_finite())
        }));
        Ok(())
    }

    #[test]
    fn equivalent_path_recipes_reuse_the_mesh_and_caps_add_two_fans() -> Result<(), &'static str> {
        let coordinates = [[0.0; 3], [0.0, 1.0, 0.0]];
        let start = path(&coordinates, false, false);
        let copy = path(&coordinates, false, false);
        let up = Vector3D::new(0.0, 1.0, 0.0);
        let open = Sweep::new("tube", 1.0, up, 8, false).ok_or("invalid tube")?;
        let capped = Sweep::new("tube", 1.0, up, 8, true).ok_or("invalid capped tube")?;
        let first = start
            .mesh(PathMeshStyle::Sweep(open))
            .ok_or("missing open tube")?;
        let cached = copy
            .mesh(PathMeshStyle::Sweep(open))
            .ok_or("missing cached tube")?;
        let closed = start
            .mesh(PathMeshStyle::Sweep(capped))
            .ok_or("missing capped tube")?;
        assert_eq!(first, cached);
        assert_eq!(first.vertices().len(), 8 * 6);
        assert_eq!(closed.vertices().len(), 8 * 12);
        Ok(())
    }

    #[test]
    fn open_linear_progress_measures_world_distance() {
        let (transform, _) =
            SceneTransform::local([2.0, 0.0, 0.0], [3.0, 1.0, 1.0], [0.0; 3], [0.0; 3])
                .unwrap_or_else(|| panic!("valid transform"));
        let path = path(&[[0.0; 3], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0]], false, false)
            .prepare(transform)
            .unwrap_or_else(|| panic!("valid path"));
        assert_eq!(
            path.sample(0.5),
            Some((Vector3::new(4.0, 0.0, 0.0), Some(Vector3::x())))
        );
        assert_eq!(
            path.sample(1.4),
            Some((Vector3::new(5.0, 1.0, 0.0), Some(Vector3::y())))
        );
        assert!(path.sample(f64::NAN).is_none());
    }

    #[test]
    fn closed_spline_wraps_and_ignores_duplicate_knots() {
        let (transform, _) = SceneTransform::local([0.0; 3], [1.0; 3], [0.0; 3], [0.0; 3])
            .unwrap_or_else(|| panic!("valid transform"));
        let points = [
            [0.0; 3],
            [1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0; 3],
        ];
        let spline = path(&points, true, true)
            .prepare(transform)
            .unwrap_or_else(|| panic!("valid path"));
        assert_eq!(spline.sample(-0.25), spline.sample(0.75));
        assert_eq!(spline.sample(1.0), spline.sample(0.0));
        let first = spline.sample(0.0).and_then(|(_, tangent)| tangent);
        let last = spline.sample(0.99999).and_then(|(_, tangent)| tangent);
        assert!(first.zip(last).is_some_and(|(a, b)| a.dot(&b) > 0.999));
        assert!(
            path(&[[3.0; 3]; 3], true, true)
                .prepare(transform)
                .is_none()
        );
    }
}
