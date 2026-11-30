//! Scene placement, posed bounds, and nearest-surface queries.

use nalgebra::Vector3;

use super::SceneObject;
use crate::scene3d::{
    ClosestSurface, SceneTransform, bounds::Bounds3D, surface::closest_triangle_point,
};

impl SceneObject {
    pub(crate) fn relative_to(mut self, root: SceneTransform) -> Option<Self> {
        self.transform = self.transform.relative_to(root)?;
        Some(self)
    }

    pub(crate) fn with_parent_transform(mut self, parent: SceneTransform) -> Option<Self> {
        self.transform = parent.child(self.transform)?;
        Some(self)
    }

    fn render_bounds(&self) -> ([f32; 3], [f32; 3]) {
        let (min, max) = self.bounds();
        let expansion = self.mesh.shader_displacement();
        (
            min.map(|point| point - expansion),
            max.map(|point| point + expansion),
        )
    }

    pub(crate) fn world_bounds(&self) -> Bounds3D {
        let (min, max) = self.render_bounds();
        Bounds3D { min, max }.transform(self.transform_rows())
    }

    /// Corners of the transformed mesh bounds.
    pub fn bounds_corners(&self) -> [[f32; 3]; 8] {
        let (min, max) = self.render_bounds();
        let transform = self.transform_rows();
        std::array::from_fn(|corner| {
            let [x, y, z] = std::array::from_fn(|axis| {
                if corner & (1 << axis) == 0 {
                    min[axis]
                } else {
                    max[axis]
                }
            });
            transform.map(|[a, b, c, d]| a * x + b * y + c * z + d)
        })
    }

    /// Rows of the model-to-world affine transform, including translation.
    pub fn transform_rows(&self) -> [[f32; 4]; 3] {
        self.transform.rows()
    }

    /// Whether this object's model-to-world transform reverses orientation.
    pub fn is_reflected(&self) -> bool {
        self.transform.reflected
    }

    pub(super) fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        if let Some(skin) = &self.skin {
            skin.bounds
        } else if let Some(morph) = &self.morph {
            morph.bounds
        } else {
            self.mesh.bounds()
        }
    }

    pub(in crate::scene3d) fn closest_surface(
        &self,
        point: Vector3<f64>,
        limit: f64,
    ) -> Option<ClosestSurface> {
        let pose = self.pick_pose();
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
