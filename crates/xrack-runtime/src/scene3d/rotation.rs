//! Rotation tracks projected from live models.
pub use super::prepared::rotation::Quaternion3D;
pub(crate) use super::prepared::rotation::{decompose_rotation_scale, look_at_basis};
use crate::VecModel;
#[cfg(test)]
use crate::{Point3D, Vector3D};
use std::sync::Arc;
/// A snapshot of strictly increasing rotation keys in seconds.
#[derive(Clone, Debug, Default)]
pub struct RotationTrack3D(Arc<[(f64, Quaternion3D)]>);

impl PartialEq for RotationTrack3D {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0.as_ref() == other.0.as_ref()
    }
}

impl RotationTrack3D {
    pub fn new(keys: Vec<(f64, Quaternion3D)>) -> Self {
        if keys
            .iter()
            .any(|(time, _)| !time.is_finite() || *time < 0.0)
            || keys.windows(2).any(|pair| pair[0].0 >= pair[1].0)
        {
            return Self::default();
        }
        Self(keys.into())
    }

    pub(crate) fn from_model<T>(
        model: &VecModel<T>,
        mut project: impl FnMut(&T) -> Option<(f64, Quaternion3D)>,
    ) -> Self {
        let count = model.len();
        let mut keys = Vec::with_capacity(count);
        model.visit_row_data(count, |index, _, row| {
            if keys.len() == index {
                keys.extend(project(row));
            }
        });
        if keys.len() == count {
            Self::new(keys)
        } else {
            Self::default()
        }
    }

    pub fn valid(&self) -> bool {
        !self.0.is_empty()
    }

    pub fn count(&self) -> i64 {
        self.0.len() as i64
    }

    pub fn duration(&self) -> f64 {
        self.0.last().map_or(0.0, |key| key.0)
    }

    /// Clamp to the end keys and interpolate inside a segment on the shortest arc.
    pub fn sample(&self, time: f64) -> Quaternion3D {
        let Some(&(start, first)) = self.0.first() else {
            return Quaternion3D::IDENTITY;
        };
        if time.is_nan() {
            return Quaternion3D::IDENTITY;
        }
        if time <= start {
            return first;
        }
        let right = self.0.partition_point(|(key_time, _)| *key_time < time);
        let Some(&(end, next)) = self.0.get(right) else {
            return self.0[right - 1].1;
        };
        let (begin, previous) = self.0[right - 1];
        previous.slerp(next, (time - begin) / (end - begin))
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn near(value: Vector3D, [x, y, z]: [f64; 3]) {
        assert!((value.x - x).abs() < 1.0e-10, "{value:?}");
        assert!((value.y - y).abs() < 1.0e-10, "{value:?}");
        assert!((value.z - z).abs() < 1.0e-10, "{value:?}");
    }

    #[test]
    fn normalizes_extreme_components_and_antipodes() {
        let unit = Quaternion3D::new(1.0, 0.0, 0.0, 1.0);
        assert_eq!(Quaternion3D::new(1.0e300, 0.0, 0.0, 1.0e300), unit);
        assert_eq!(Quaternion3D::new(-1.0e-300, 0.0, 0.0, -1.0e-300), unit);
        assert_eq!(
            Quaternion3D::new(0.0, 0.0, 0.0, 0.0),
            Quaternion3D::IDENTITY
        );
        assert_eq!(
            Quaternion3D::new(f64::NAN, 0.0, 0.0, 1.0),
            Quaternion3D::IDENTITY
        );
    }

    #[test]
    fn sampled_and_composed_rotations_round_trip_exactly() {
        let check = |q: Quaternion3D| {
            let [x, y, z, w] = q.components();
            assert_eq!(Quaternion3D::new(x, y, z, w), q);
            assert_eq!(Quaternion3D::new(-x, -y, -z, -w), q);
            let norm_squared: f64 = q.components().iter().map(|v| v * v).sum();
            assert!((norm_squared - 1.0).abs() <= 8.0 * f64::EPSILON);
        };
        let quarter = Quaternion3D::from_axis_angle(Vector3D::new(0.0, 1.0, 0.0), -90.0);
        for frame in 0..=12 {
            let t = f64::from(frame) / 12.0;
            check(quarter.slerp(Quaternion3D::IDENTITY, t * t * (3.0 - 2.0 * t)));
        }
        let step = Quaternion3D::from_euler(Vector3D::new(0.8, -1.1, 2.3));
        let mut q = quarter;
        for _ in 0..4096 {
            q = q.then(step);
            check(q);
        }
    }

    #[test]
    fn composes_in_scene_order_and_interpolates_the_shortest_arc() {
        let x = Quaternion3D::from_axis_angle(Vector3D::new(1.0, 0.0, 0.0), 90.0);
        let y = Quaternion3D::from_axis_angle(Vector3D::new(0.0, 1.0, 0.0), 90.0);
        near(
            x.then(y).rotate(Vector3D::new(0.0, 1.0, 0.0)),
            [1.0, 0.0, 0.0],
        );
        near(
            x.then(y).inverse().rotate(Vector3D::new(1.0, 0.0, 0.0)),
            [0.0, 1.0, 0.0],
        );
        let euler = Quaternion3D::from_euler(Vector3D::new(90.0, 90.0, 0.0));
        near(euler.rotate(Vector3D::new(0.0, 1.0, 0.0)), [1.0, 0.0, 0.0]);

        let axis = Vector3D::new(0.0, 0.0, 1.0);
        let first = Quaternion3D::from_axis_angle(axis, 170.0);
        let last = Quaternion3D::from_axis_angle(axis, -170.0);
        near(
            first.slerp(last, 0.5).rotate(Vector3D::new(1.0, 0.0, 0.0)),
            [-1.0, 0.0, 0.0],
        );
        assert_eq!(first.slerp(last, -1.0), first);
        assert_eq!(first.slerp(last, 2.0), last);
    }

    #[test]
    fn aiming_keeps_forward_and_projected_up_orthogonal_at_the_poles() {
        let eye = Point3D::new(0.0, 8.0, 0.0);
        let north = Vector3D::new(0.0, 0.0, -1.0);
        let up = Vector3D::new(0.0, 1.0, 0.0);
        let forward = Vector3D::new(0.0, 0.0, -1.0);
        let target = Point3D::default();
        let aimed = Quaternion3D::look_at(eye, target, north);
        near(aimed.rotate(forward), [0.0, -1.0, 0.0]);
        near(aimed.rotate(up), [0.0, 0.0, -1.0]);

        let pole = Quaternion3D::look_at(eye, target, up);
        near(pole.rotate(forward), [0.0, -1.0, 0.0]);
        near(pole.rotate(up), [1.0, 0.0, 0.0]);
        let rolled = Quaternion3D::look_rotation(forward, Vector3D::new(1.0, 0.0, 0.0));
        near(rolled.rotate(forward), [0.0, 0.0, -1.0]);
        near(rolled.rotate(up), [1.0, 0.0, 0.0]);
        assert_eq!(
            Quaternion3D::look_rotation(forward, Vector3D::new(0.0, f64::NAN, 0.0)),
            Quaternion3D::IDENTITY
        );
    }

    #[test]
    fn aiming_handles_overflowing_differences_and_degenerate_directions() {
        let up = Vector3D::new(0.0, 1.0, 0.0);
        let maximum = f64::MAX;
        let from = Point3D::new(maximum, 0.0, 0.0);
        assert_eq!(
            Quaternion3D::look_at(from, from, up),
            Quaternion3D::IDENTITY
        );
        assert_eq!(
            Quaternion3D::look_rotation(Vector3D::default(), up),
            Quaternion3D::IDENTITY
        );
        let aimed = Quaternion3D::look_at(from, Point3D::new(-maximum, 0.0, 0.0), up);
        near(
            aimed.rotate(Vector3D::new(0.0, 0.0, -1.0)),
            [-1.0, 0.0, 0.0],
        );
        near(aimed.rotate(up), [0.0, 1.0, 0.0]);
    }

    #[test]
    fn track_clamps_and_uses_the_interval_between_nonuniform_keys() {
        let z = Vector3D::new(0.0, 0.0, 1.0);
        let first = Quaternion3D::from_axis_angle(z, 170.0);
        let middle = Quaternion3D::from_axis_angle(z, -170.0);
        let last = Quaternion3D::from_axis_angle(z, -80.0);
        let track = RotationTrack3D::new(vec![(0.5, first), (1.5, middle), (4.5, last)]);
        assert!(track.valid());
        assert_eq!(track.count(), 3);
        assert_eq!(track.duration(), 4.5);
        assert_eq!(track.sample(f64::NEG_INFINITY), first);
        assert_eq!(track.sample(f64::INFINITY), last);
        assert_eq!(track.sample(f64::NAN), Quaternion3D::IDENTITY);
        let x = Vector3D::new(1.0, 0.0, 0.0);
        near(track.sample(1.0).rotate(x), [-1.0, 0.0, 0.0]);
        assert_eq!(track.sample(1.5), middle);
        assert_eq!(track.sample(3.0), middle.slerp(last, 0.5));
        assert_eq!(RotationTrack3D::new(vec![(2.0, last)]).sample(0.0), last);
    }

    #[test]
    fn malformed_keys_never_leave_a_partially_valid_track() {
        let q = Quaternion3D::IDENTITY;
        for keys in [
            vec![],
            vec![(-0.1, q)],
            vec![(f64::NAN, q)],
            vec![(f64::INFINITY, q)],
            vec![(0.0, q), (0.0, q)],
            vec![(1.0, q), (0.5, q)],
        ] {
            let track = RotationTrack3D::new(keys);
            assert!(!track.valid());
            assert_eq!(track.count(), 0);
            assert_eq!(track.duration(), 0.0);
            assert_eq!(track.sample(1.0), q);
        }
    }

    #[test]
    fn rotation_projection_reuses_each_model_revision_and_preserves_snapshots() {
        use crate::scene3d::projection::SceneProjectionCache;

        let model = VecModel::from(vec![0.0, 1.0, 2.0]);
        let shared = model.clone();
        let cache = SceneProjectionCache::new();
        let mut projected = 0;
        let mut key = |time: &f64| {
            projected += 1;
            Some((*time, Quaternion3D::IDENTITY))
        };
        let first = cache.rotation_track(&model, &mut key);
        let same = cache.rotation_track(&shared, &mut key);
        assert_eq!(first, same);
        assert!(model.set_row(2, 1.0));
        let repeated = cache.rotation_track(&shared, &mut key);
        assert!(!repeated.valid());
        assert!(model.set_row(2, 3.0));
        let after = cache.rotation_track(&shared, &mut key);
        assert_eq!(projected, 9);
        assert_eq!(first.duration(), 2.0);
        assert_eq!(after.duration(), 3.0);
    }
}
