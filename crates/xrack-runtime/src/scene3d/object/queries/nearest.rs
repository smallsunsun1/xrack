//! Nearest points on the posed mesh surface.

use nalgebra::Vector3;

use crate::scene3d::{ClosestSurface, surface::closest_triangle_point};

use super::super::SceneObject;

impl SceneObject {
    pub(in crate::scene3d) fn closest_surface(
        &self,
        point: Vector3<f64>,
        limit: f64,
    ) -> Option<ClosestSurface> {
        let pose = self.vertex_deformation();
        let origin = self.transform.origin.cast::<f64>();
        let linear = self.transform.linear.cast::<f64>();
        let mut best: Option<ClosestSurface> = None;
        let mut inspect = |vertex: usize, limit: f64| {
            let triangle = pose.deform::<false>(vertex, *self.mesh.triangle_at(vertex));
            let [a, b, c] =
                triangle.map(|v| linear * Vector3::from(v.position).cast::<f64>() + origin);
            if (b - a).cross(&(c - a)).norm_squared() == 0.0 {
                return limit;
            }
            let (weights, distance_squared) = closest_triangle_point(point, [a, b, c]);
            if distance_squared <= limit
                && (distance_squared < limit || best.is_none_or(|old| vertex < old.vertex))
            {
                let [u, v, w] = weights;
                let position = (a * u + b * v + c * w).cast::<f32>();
                if position.iter().copied().all(f32::is_finite) {
                    best = Some(ClosestSurface {
                        vertex,
                        weights,
                        distance_squared,
                        position,
                    });
                    return distance_squared;
                }
            }
            limit
        };
        if !pose.moves_positions()
            && let Some(tree) = self.mesh.pick_tree()
        {
            tree.visit_nearest(point, self.transform_rows(), limit, inspect);
        } else {
            let mut limit = limit;
            for vertex in self
                .mesh
                .triangle_sections()
                .flat_map(|(range, _)| range.step_by(3))
            {
                limit = inspect(vertex, limit);
            }
        }
        best
    }
}
