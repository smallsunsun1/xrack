//! Nearest points on the posed mesh surface.

use nalgebra::Vector3;

use crate::scene3d::{
    ClosestSurface, SectionPlanes, section::SectionPolygon, surface::closest_triangle_point,
};

use super::super::SceneObject;

impl SceneObject {
    pub(in crate::scene3d) fn closest_surface(
        &self,
        point: Vector3<f64>,
        limit: f64,
        sections: &SectionPlanes,
    ) -> Option<ClosestSurface> {
        let filtered = sections
            .has_scoped_planes()
            .then(|| sections.for_rank(self.section_rank()));
        let sections = filtered.as_ref().unwrap_or(sections);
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
            let Some((weights, distance_squared)) = nearest_on_section(point, triangle, sections)
            else {
                return limit;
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
            tree.visit_nearest(point, self.transform_rows(), limit, sections, inspect);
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
    sections: &SectionPlanes,
) -> Option<([f64; 3], f64)> {
    let nearest = closest_triangle_point(point, triangle);
    if sections.is_empty() {
        return Some(nearest);
    }
    let [a, b, c] = nearest.0;
    if sections.contains(triangle[0] * a + triangle[1] * b + triangle[2] * c, 0) {
        return Some(nearest);
    }
    let mut polygon = SectionPolygon::triangle(triangle);
    for &row in sections.active() {
        polygon.clip(row);
    }
    let vertices = polygon.vertices();
    let first = *vertices.first()?;

    // Point and segment tangencies are valid retained surfaces. Evaluate
    // these as degenerate triangles through the same weight interpolation.
    let vertex_at = |index: usize| vertices[index.min(vertices.len() - 1)];
    (1..vertices.len().saturating_sub(1).max(2))
        .map(|i| {
            let face = [first, vertex_at(i), vertex_at(i + 1)];
            let (weights, distance) =
                closest_triangle_point(point, face.map(|vertex| vertex.position));
            let [a, b, c] = weights;
            let original = face[0].weights * a + face[1].weights * b + face[2].weights * c;
            (original.into(), distance)
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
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
            let mut section = SectionPlanes::default();
            section.push(equation);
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

    #[test]
    fn section_nearest_reaches_the_joint_edge_of_two_planes() {
        let triangle = [
            Vector3::new(-2.0, 0.0, 0.0),
            Vector3::new(2.0, 0.0, 0.0),
            Vector3::new(0.0, 2.0, 0.0),
        ];
        let mut sections = SectionPlanes::default();
        sections.push([1.0, 0.0, 0.0, -0.5]);
        sections.push([0.0, -1.0, 0.0, 0.25]);
        let (weights, distance) =
            nearest_on_section(Vector3::new(-0.5, 0.5, 3.0), triangle, &sections)
                .expect("two planes leave a corner");
        for (a, b) in weights.into_iter().zip([0.3125, 0.5625, 0.125]) {
            assert!((a - b).abs() < 1e-12);
        }
        assert!((distance - 10.0625).abs() < 1e-12);
    }
}
