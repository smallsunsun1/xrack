//! Nearest points on the posed mesh surface.

use nalgebra::Vector3;

use crate::scene3d::{ClosestSurface, surface::closest_triangle_point, visibility::Plane};

use super::super::SceneObject;

impl SceneObject {
    pub(in crate::scene3d) fn closest_surface(
        &self,
        point: Vector3<f64>,
        limit: f64,
        section: Option<&Plane>,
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
            let triangle = [a, b, c];
            let (weights, distance_squared) = if let Some(plane) = section {
                let Some(hit) = nearest_on_section(point, triangle, plane) else {
                    return limit;
                };
                hit
            } else {
                closest_triangle_point(point, triangle)
            };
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
            tree.visit_nearest(point, self.transform_rows(), limit, section, inspect);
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

fn nearest_on_section(
    point: Vector3<f64>,
    triangle: [Vector3<f64>; 3],
    plane: &Plane,
) -> Option<([f64; 3], f64)> {
    let distances = triangle.map(|vertex| plane.signed_distance(vertex));
    let retained = distances.into_iter().filter(|value| *value >= 0.0).count();
    if retained == 0 {
        return None;
    }
    let nearest = closest_triangle_point(point, triangle);
    if retained == 3 {
        return Some(nearest);
    }
    let signed = nearest
        .0
        .into_iter()
        .zip(distances)
        .map(|(w, d)| w * d)
        .sum::<f64>();
    if signed >= 0.0 {
        return Some(nearest);
    }

    // When the unconstrained nearest point is discarded, the closest
    // remaining point lies on the intersection of the triangle and plane.
    let mut crossings = [(0, 1), (1, 2), (2, 0)].into_iter().filter_map(|(a, b)| {
        let da = distances[a];
        let db = distances[b];
        if (da < 0.0) == (db < 0.0) {
            return None;
        }
        let t = da / (da - db);
        let mut weights = [0.0; 3];
        weights[a] = 1.0 - t;
        weights[b] = t;
        Some((triangle[a] + (triangle[b] - triangle[a]) * t, weights))
    });
    let (from, from_weights) = crossings.next()?;
    let (to, to_weights) = crossings.next()?;
    let edge = to - from;
    let length = edge.norm_squared();
    let t = if length > 0.0 {
        ((point - from).dot(&edge) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let weights = std::array::from_fn(|index| {
        (to_weights[index] - from_weights[index]).mul_add(t, from_weights[index])
    });
    Some((weights, (point - from - edge * t).norm_squared()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn section_nearest_preserves_triangle_weights_at_edges_and_tangencies() {
        let triangle = [
            Vector3::new(-2.0, 0.0, 0.0),
            Vector3::new(2.0, 0.0, 0.0),
            Vector3::new(0.0, 2.0, 0.0),
        ];
        let source = Vector3::new(-0.5, 0.5, 3.0);
        for (equation, expected) in [
            ([1.0, 0.0, 0.0, -0.5], Some(([0.25, 0.5, 0.25], 10.0))),
            ([1.0, 0.0, 0.0, -2.0], Some(([0.0, 1.0, 0.0], 15.5))),
            ([1.0, 0.0, 0.0, -3.0], None),
            ([0.0, -1.0, 0.0, 0.0], Some(([0.625, 0.375, 0.0], 9.25))),
        ] {
            let section = Plane::section(equation).expect("nonzero normal");
            let actual = nearest_on_section(source, triangle, &section);
            if let (Some((weights, distance)), Some((expected_weights, expected_distance))) =
                (actual, expected)
            {
                assert!(
                    weights
                        .into_iter()
                        .zip(expected_weights)
                        .all(|(a, b)| (a - b).abs() < 1e-12)
                );
                assert!((distance - expected_distance).abs() < 1e-12);
            } else {
                assert_eq!(actual, expected);
            }
        }
    }
}
