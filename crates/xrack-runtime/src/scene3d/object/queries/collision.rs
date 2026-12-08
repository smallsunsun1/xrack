//! Shape sweeps and trigger contacts against posed geometry.

use nalgebra::{Matrix3, Vector3};
use std::collections::BTreeSet;

use crate::PhysicsDebugVertex;

use super::super::SceneObject;
use crate::scene3d::{
    MeshVertex,
    cast::{MeshContact, ShapeSweep, TriangleContact, cast_shape_triangle},
    mesh::data::Primitive,
    pick::BoundsSegment,
};

impl SceneObject {
    pub fn with_collidable(mut self, enabled: bool) -> Self {
        self.collidable = enabled;
        self
    }

    #[doc(hidden)]
    pub fn with_trigger(mut self, enabled: bool) -> Self {
        self.trigger = enabled
            && matches!(
                self.mesh.primitive(),
                Some(
                    Primitive::Box
                        | Primitive::Sphere
                        | Primitive::Cylinder
                        | Primitive::Cone
                        | Primitive::Capsule
                )
            );
        self
    }

    pub(crate) fn is_trigger(&self) -> bool {
        self.trigger
    }

    pub(crate) fn sweep_contact(&self, sweep: ShapeSweep, max: f64) -> Option<MeshContact> {
        if !self.collidable || self.trigger {
            return None;
        }
        self.shape_contact(sweep, max)
    }

    pub(crate) fn visit_support_distances(
        &self,
        sweep: ShapeSweep,
        max: f64,
        min_normal_y: f64,
        mut visit: impl FnMut(f64),
    ) {
        if !self.collidable || self.trigger || sweep.span(max).entry(self.world_bounds()).is_none()
        {
            return;
        }
        let linear = self.transform.linear.cast::<f64>();
        let origin = self.transform.origin.cast::<f64>();
        let local = linear
            .try_inverse()
            .map(|inverse| (inverse, inverse * (sweep.origin - origin)));
        let pose = self.vertex_deformation();
        self.visit_sweep_triangles(
            sweep,
            max,
            local,
            !pose.moves_positions(),
            |vertex, limit| {
                let triangle = pose.deform::<false>(vertex, *self.mesh.triangle_at(vertex));
                let world = triangle
                    .map(|point| linear * Vector3::from(point.position.map(f64::from)) + origin);
                if let Some((hit, false)) = cast_shape_triangle(sweep, world, false, limit)
                    && hit.normal.y >= min_normal_y
                {
                    visit(hit.distance);
                }
                limit
            },
        );
    }

    pub(crate) fn trigger_contact(&self, sweep: ShapeSweep, max: f64) -> Option<MeshContact> {
        if !self.trigger {
            return None;
        }
        self.shape_contact(sweep, max)
    }

    pub(in crate::scene3d) fn append_collision_debug(
        &self,
        output: &mut Vec<PhysicsDebugVertex>,
        vertex_limit: usize,
        triangle_budget: &mut usize,
    ) {
        if !self.collidable && !self.trigger {
            return;
        }
        let color = if self.trigger {
            [200, 148, 255, 242]
        } else {
            [92, 232, 193, 230]
        };
        let to_world = |local: [f32; 3]| -> [f32; 3] {
            (self.transform.linear * Vector3::from(local) + self.transform.origin).into()
        };
        let mut append = |points: [[f32; 3]; 2]| {
            output.extend(points.map(|position| PhysicsDebugVertex { position, color }));
            output.len() >= vertex_limit
        };
        if matches!(self.mesh, crate::scene3d::Mesh3D::Box) {
            let corners: [[f32; 3]; 8] = std::array::from_fn(|corner| {
                to_world(std::array::from_fn(|axis| {
                    if corner & (1 << axis) == 0 { -0.5 } else { 0.5 }
                }))
            });
            for (corner, &point) in corners.iter().enumerate() {
                for axis in 0..3 {
                    if corner & (1 << axis) == 0 && append([point, corners[corner | (1 << axis)]]) {
                        return;
                    }
                }
            }
            return;
        }
        let pose = self.vertex_deformation();
        let mut edges = BTreeSet::new();
        for vertex in self
            .mesh
            .triangle_sections()
            .flat_map(|(range, _)| range.step_by(3))
        {
            if *triangle_budget == 0 {
                break;
            }
            *triangle_budget -= 1;
            let world = pose
                .deform::<false>(vertex, *self.mesh.triangle_at(vertex))
                .map(|point| to_world(point.position));
            if !world.into_iter().flatten().all(f32::is_finite) {
                continue;
            }
            for points in [
                [world[0], world[1]],
                [world[1], world[2]],
                [world[2], world[0]],
            ] {
                let mut key = points
                    .map(|point| point.map(|value| if value == 0.0 { 0 } else { value.to_bits() }));
                key.sort_unstable();
                if key[0] != key[1] && edges.insert(key) && append(points) {
                    return;
                }
            }
        }
    }

    fn shape_contact(&self, sweep: ShapeSweep, max: f64) -> Option<MeshContact> {
        if sweep.span(max).entry(self.world_bounds()).is_none() {
            return None;
        }
        let linear = self.transform.linear.cast::<f64>();
        let origin = self.transform.origin.cast::<f64>();
        let inverse = linear.try_inverse();
        let local_center = inverse.map(|inverse| inverse * (sweep.origin - origin));
        let triangles = self.mesh.vertices().as_chunks::<3>().0;
        let inside_faces = |point: Vector3<f64>| {
            triangles.iter().all(|triangle| {
                let [a, b, c] =
                    triangle.map(|vertex| Vector3::from(vertex.position.map(f64::from)));
                let normal = (b - a).cross(&(c - a));
                normal == Vector3::zeros() || normal.dot(&(point - a)) < 0.0
            })
        };
        // Generated primitives are convex solids. Imported geometry contributes
        // its posed surfaces, which may describe open or disconnected meshes.
        let inside = local_center.is_some_and(|point| match self.mesh.primitive() {
            Some(Primitive::Box) => point.abs().max() < 0.5,
            Some(Primitive::Sphere) if point.norm_squared() < 1.0 => {
                triangles.iter().all(|triangle| {
                    let [a, b, c] =
                        triangle.map(|vertex| Vector3::from(vertex.position.map(f64::from)));
                    let normal = (b - a).cross(&(c - a));
                    let plane = normal.dot(&a);
                    plane == 0.0 || normal.dot(&(point - a)) * plane.signum() < 0.0
                })
            }
            Some(Primitive::Cylinder)
                if point.y.abs() < 0.5 && point.x * point.x + point.z * point.z < 0.25 =>
            {
                inside_faces(point)
            }
            Some(Primitive::Cone)
                if point.y > 0.0
                    && point.y < 1.0
                    && point.x * point.x + point.z * point.z < 0.25 * (1.0 - point.y).powi(2) =>
            {
                inside_faces(point)
            }
            Some(Primitive::Capsule) => {
                let (min, max) = self.mesh.bounds();
                (0..3).all(|axis| {
                    point[axis] > f64::from(min[axis]) && point[axis] < f64::from(max[axis])
                }) && inside_faces(point)
            }
            _ => false,
        });
        let pose = self.vertex_deformation();
        let mut best: Option<(usize, TriangleContact, [MeshVertex; 3], bool)> = None;
        self.visit_sweep_triangles(
            sweep,
            max,
            inverse.zip(local_center),
            !inside && !pose.moves_positions(),
            |vertex, closest| {
                let triangle = pose.deform::<false>(vertex, *self.mesh.triangle_at(vertex));
                let world =
                    triangle.map(|p| linear * Vector3::from(p.position.map(f64::from)) + origin);
                if let Some((contact, intersected)) =
                    cast_shape_triangle(sweep, world, inside, closest)
                    && best.as_ref().is_none_or(
                        |(previous_vertex, previous, _, previous_inside)| {
                            contact
                                .distance
                                .total_cmp(&previous.distance)
                                .then_with(|| previous_inside.cmp(&intersected))
                                .then(contact.initial_gap.total_cmp(&previous.initial_gap))
                                .then(vertex.cmp(previous_vertex))
                                .is_lt()
                        },
                    )
                {
                    let distance = contact.distance;
                    best = Some((vertex, contact, triangle, intersected));
                    distance
                } else {
                    closest
                }
            },
        );
        let (vertex, contact, triangle, inside) = best?;
        let local_position = triangle
            .iter()
            .zip(contact.weights)
            .fold(Vector3::zeros(), |sum, (point, weight)| {
                sum + Vector3::from(point.position.map(f64::from)) * weight
            });
        let slot = self
            .mesh
            .material_at(vertex)
            .map_or(0, |material| material.base_uv_slot());
        let triangle = pose.material_vertices(vertex, triangle);
        let uv = std::array::from_fn(|axis| {
            triangle
                .iter()
                .zip(contact.weights)
                .map(|(point, weight)| f64::from(point.texture_coordinates(slot)[axis]) * weight)
                .sum()
        });
        let local_normal = (linear.transpose() * contact.normal)
            .try_normalize(0.0)
            .unwrap_or(contact.normal);
        Some(MeshContact {
            contact,
            local_position,
            local_normal,
            uv,
            inside,
        })
    }

    fn visit_sweep_triangles(
        &self,
        sweep: ShapeSweep,
        max: f64,
        local: Option<(Matrix3<f64>, Vector3<f64>)>,
        use_tree: bool,
        mut visit: impl FnMut(usize, f64) -> f64,
    ) {
        if let Some((inverse, local_center)) = local
            && use_tree
            && let Some(tree) = self.mesh.pick_tree()
        {
            // Inverse-transforming a world sphere gives an ellipsoid. Its
            // coordinate radii conservatively expand every mesh-space BVH node.
            let span = BoundsSegment {
                origin: local_center,
                direction: inverse * sweep.direction,
                min: 0.0,
                max,
                expansion: Vector3::from_fn(|axis, _| {
                    inverse.row(axis).norm() * sweep.radius
                        + inverse[(axis, 1)].abs() * sweep.half_segment
                }),
            };
            tree.visit_expanded(span, |triangle, closest| {
                visit(triangle.vertex as usize, closest)
            });
        } else {
            let mut closest = max;
            for vertex in self
                .mesh
                .triangle_sections()
                .flat_map(|(range, _)| range.step_by(3))
            {
                closest = visit(vertex, closest);
            }
        }
    }
}
