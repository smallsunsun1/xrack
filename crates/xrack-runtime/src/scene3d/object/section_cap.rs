//! Seal closed section contours on posed, opaque triangle meshes.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use lyon_tessellation::{FillRule, math::point, path::Path};
use nalgebra::{Vector2, Vector3};

use super::SceneObject;
use crate::{
    Color,
    scene3d::{
        MAX_SECTION_PLANES, Mesh3D, MeshAlphaMode, MeshVertex, SceneCamera, SectionPlanes,
        bounds::Bounds3D,
        lighting::linear_color,
        mesh::{extrusion::fill_outline, primitives::vertex},
        section::SectionPolygon,
        visibility::Plane,
    },
};

// Bound work for interactive plane edits and allocations in the tessellator.
const MAX_CUT_TRIANGLES: usize = 48_000;
const MAX_CONTOUR_VERTICES: usize = 16_384;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::scene3d) struct SectionCap {
    pub planes: SectionPlanes,
    fallback_color: Option<Color>,
    pub layers: u64,
}

impl SectionCap {
    pub fn for_camera(camera: &SceneCamera) -> Option<Self> {
        let section = Self {
            planes: *camera.sections(),
            fallback_color: camera.section_cap_color(),
            layers: camera.layer_mask(),
        };
        (0..section.planes.active().len())
            .any(|index| section.color(index).is_some())
            .then_some(section)
    }

    fn color(&self, index: usize) -> Option<Color> {
        self.planes
            .cap_color(index)
            .or(self.fallback_color)
            .filter(|color| color.0 as u8 != 0)
    }
}

#[derive(Debug, PartialEq)]
pub(in crate::scene3d) struct SectionSource {
    pub object_index: usize,
    // Cumulative triangle-vertex counts, including empty slots for open planes.
    ends: [usize; MAX_SECTION_PLANES],
}

impl SceneObject {
    pub(in crate::scene3d) fn section_cap(
        &self,
        section: SectionCap,
        source_index: usize,
        budget: &mut usize,
    ) -> Option<Self> {
        if self.layers & section.layers == 0 || self.tint_alpha() < 1.0 {
            return None;
        }
        let bounds = self.world_bounds();
        let rank = self.section_rank();
        if !bounds.is_finite() || section.planes.excludes(bounds, rank) {
            return None;
        }
        let mut triangles = 0;
        for (vertices, material) in self.mesh.triangle_sections() {
            if material.is_some_and(|material| {
                material.effective_alpha_mode() != MeshAlphaMode::Opaque
                    || material.is_blended()
                    || material.transmission_blur().is_some()
                    || material.vertex_program().is_some()
            }) {
                return None;
            }
            triangles += vertices.len() / 3;
        }
        if triangles == 0 || triangles > MAX_CUT_TRIANGLES {
            return None;
        }
        let cutting = section
            .planes
            .indexed_for_rank(rank)
            .filter_map(|(index, plane)| {
                if section.planes.active()[..index]
                    .iter()
                    .enumerate()
                    .any(|(prior, &row)| row == plane && section.planes.matches_rank(prior, rank))
                {
                    return None;
                }
                let color = section.color(index)?;
                Plane::section(plane)
                    .is_some_and(|plane| plane.crosses(bounds))
                    .then_some((index, plane, color))
            });
        let work = triangles * cutting.clone().count();
        if work == 0 || work > *budget {
            return None;
        }
        *budget -= work;
        let mut vertices = Vec::new();
        let mut ends = [0; MAX_SECTION_PLANES];
        for (index, plane, color) in cutting {
            let Some(mut face) = self.cap_face(plane, &section.planes, bounds) else {
                continue;
            };
            let [r, g, b] = linear_color(color);
            for vertex in &mut face {
                vertex.color = [r, g, b, 1.0];
            }
            vertices.extend(face);
            ends[index..].fill(vertices.len());
        }
        let mesh = Mesh3D::prepare_section_cap(vertices)?;
        let mut cap = Self::from_transform(
            self.id.clone(),
            mesh,
            self.world_transform(),
            Color(0xffffffff),
        );
        cap.source_row = self.source_row;
        cap.lighting_index = self.lighting_index;
        cap.section_rank = self.section_rank;
        cap.layers = self.layers;
        cap.pickable = self.pickable;
        cap.imported_placement = self.imported_placement;
        cap.instancing_lod = self.instancing_lod;
        cap.lod_coverage = self.lod_coverage;
        cap.section_source = Some(Arc::new(SectionSource {
            object_index: source_index,
            ends,
        }));
        cap.casts_shadow = self.casts_shadow;
        cap.receives_shadow = false;
        cap.casts_reflections = self.casts_reflections;
        cap.receives_reflections = false;
        cap.collidable = false;
        cap.motion_vector_enabled = false;
        Some(cap)
    }

    /// Cap colors are vertex attributes and leave their opaque depth coverage unchanged.
    #[doc(hidden)]
    pub fn same_shadow_caster_mesh(&self, other: &Self) -> bool {
        self.mesh.same_shadow_mesh(&other.mesh)
            || (self.section_source.is_some()
                && other.section_source.is_some()
                && self
                    .mesh
                    .vertices()
                    .iter()
                    .map(|vertex| vertex.position)
                    .eq(other.mesh.vertices().iter().map(|vertex| vertex.position)))
    }

    pub(in crate::scene3d) fn section_plane_index(&self, vertex: usize) -> Option<u8> {
        self.section_source
            .as_ref()?
            .ends
            .iter()
            .position(|&end| vertex < end)
            .map(|index| index as u8)
    }

    fn cap_face(
        &self,
        plane: [f32; 4],
        sections: &SectionPlanes,
        bounds: Bounds3D,
    ) -> Option<Vec<MeshVertex>> {
        let [a, b, c, offset] = plane.map(f64::from);
        let normal = Vector3::new(a, b, c);
        let min = Vector3::from(bounds.min.map(f64::from));
        let max = Vector3::from(bounds.max.map(f64::from));
        let center = (max + min) * 0.5;
        let extent = (max - min) * 0.5;
        let distance = normal.dot(&center) + offset;
        if distance.abs() >= normal.abs().dot(&extent) {
            return None;
        }
        let unit = normal.normalize();
        let axis = if unit.x.abs() < 0.8 {
            Vector3::x()
        } else {
            Vector3::y()
        };
        let right = unit.cross(&axis).normalize();
        let down = right.cross(&unit);
        let point_on_plane = center - normal * (distance / normal.norm_squared());
        let weld = extent.amax() * 1e-6;
        let mut contour = Contour::new(weld);
        let mut retained = false;
        let mut removed = false;
        for triangle in self.posed_triangles() {
            let triangle = triangle.map(|point| Vector3::from(point.map(f64::from)));
            let signed = triangle.map(|point| normal.dot(&point) + offset);
            retained |= signed.into_iter().any(|value| value > 0.0);
            removed |= signed.into_iter().any(|value| value < 0.0);
            let mut crossings = [(0, 1), (1, 2), (2, 0)].into_iter().filter_map(|(a, b)| {
                if (signed[a] < 0.0) == (signed[b] < 0.0) {
                    return None;
                }
                let t = signed[a] / (signed[a] - signed[b]);
                let point = triangle[a] + (triangle[b] - triangle[a]) * t - point_on_plane;
                Some(Vector2::new(right.dot(&point), down.dot(&point)))
            });
            if let (Some(a), Some(b)) = (crossings.next(), crossings.next()) {
                contour.insert_segment(a, b)?;
            }
        }
        if !retained || !removed {
            return None;
        }
        let path = contour.closed_paths()?;
        let outline = fill_outline(&path, FillRule::EvenOdd)?;
        let (uv_min, uv_max) = outline.vertices.iter().fold(
            ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]),
            |(minimum, maximum), point| {
                (
                    [minimum[0].min(point.x), minimum[1].min(point.y)],
                    [maximum[0].max(point.x), maximum[1].max(point.y)],
                )
            },
        );

        // Convert the tessellation back to the source mesh's posed local
        // coordinates so a cap hit preserves the object's local space.
        let linear = self.world_linear().cast::<f64>();
        let inverse = linear.try_inverse()?;
        let origin = self.transform.origin.cast::<f64>();
        let local_normal = (linear.transpose() * -unit)
            .normalize()
            .cast::<f32>()
            .into();
        // Bias the cap inward by the f32 evaluation error of the clip equation.
        let magnitude = normal.abs().dot(&(center.abs() + extent)) + offset.abs();
        let bias = magnitude * f64::from(8.0 * f32::EPSILON);
        let mut vertices = Vec::<MeshVertex>::with_capacity(outline.indices.len());
        for &[a, b, c] in outline.indices.as_chunks::<3>().0 {
            let triangle = [a, b, c].map(|index| outline.vertices[usize::from(index)]);
            let area = (triangle[1] - triangle[0]).cross(triangle[2] - triangle[0]);
            if area == 0.0 {
                continue;
            }
            let [a, b, c] = triangle;
            let world = |point: lyon_tessellation::math::Point| {
                point_on_plane + right * f64::from(point.x) + down * f64::from(point.y)
            };
            let triangle = if area > 0.0 { [a, b, c] } else { [a, c, b] };
            let mut clipped = SectionPolygon::triangle(triangle.map(world));
            for (_, other) in sections.indexed_for_rank(self.section_rank()) {
                if other != plane {
                    clipped.clip(other);
                }
            }
            let face = clipped.vertices();
            for pair in face.get(1..).unwrap_or_default().windows(2) {
                for point in [face[0], pair[0], pair[1]] {
                    let on_plane = point.position - point_on_plane;
                    let x = right.dot(&on_plane) as f32;
                    let y = down.dot(&on_plane) as f32;
                    let local = (inverse * (point.position + unit * bias - origin)).cast::<f32>();
                    let uv = [
                        (x - uv_min[0]) / (uv_max[0] - uv_min[0]),
                        (uv_max[1] - y) / (uv_max[1] - uv_min[1]),
                    ];
                    vertices.push(vertex(local.into(), local_normal, uv));
                }
            }
        }
        Some(vertices)
    }
}

struct Contour {
    weld: f64,
    points: Vec<Vector2<f64>>,
    cells: BTreeMap<(i64, i64), Vec<usize>>,
    edges: BTreeSet<[usize; 2]>,
}

impl Contour {
    fn new(weld: f64) -> Self {
        Self {
            weld,
            points: Vec::new(),
            cells: BTreeMap::new(),
            edges: BTreeSet::new(),
        }
    }

    fn vertex(&mut self, point: Vector2<f64>) -> Option<usize> {
        let cell = (point / self.weld).map(f64::floor);
        if !cell
            .iter()
            .all(|value| value.is_finite() && value.abs() < (i64::MAX / 2) as f64)
        {
            return None;
        }
        let [x, y] = <[f64; 2]>::from(cell).map(|value| value as i64);
        for u in x - 1..=x + 1 {
            for v in y - 1..=y + 1 {
                if let Some(index) = self.cells.get(&(u, v)).and_then(|neighbors| {
                    neighbors.iter().copied().find(|&index| {
                        (self.points[index] - point).norm_squared() <= self.weld * self.weld
                    })
                }) {
                    return Some(index);
                }
            }
        }
        let index = self.points.len();
        if index >= MAX_CONTOUR_VERTICES {
            return None;
        }
        self.points.push(point);
        self.cells.entry((x, y)).or_default().push(index);
        Some(index)
    }

    fn insert_segment(&mut self, a: Vector2<f64>, b: Vector2<f64>) -> Option<()> {
        let a = self.vertex(a)?;
        let b = self.vertex(b)?;
        if a != b {
            let edge = [a.min(b), a.max(b)];
            if !self.edges.remove(&edge) {
                self.edges.insert(edge);
            }
        }
        Some(())
    }

    fn closed_paths(self) -> Option<Path> {
        let mut links = vec![Vec::new(); self.points.len()];
        for [a, b] in self.edges {
            links[a].push(b);
            links[b].push(a);
        }
        let mut visited = vec![false; links.len()];
        let mut path = Path::builder();
        let mut any = false;
        for first in 0..links.len() {
            if visited[first] || links[first].is_empty() {
                continue;
            }
            let mut component = vec![first];
            visited[first] = true;
            let mut index = 0;
            while index < component.len() {
                for &next in &links[component[index]] {
                    if !visited[next] {
                        visited[next] = true;
                        component.push(next);
                    }
                }
                index += 1;
            }
            if component.len() < 3 || component.iter().any(|&v| links[v].len() != 2) {
                continue;
            }
            let at = |v: usize| point(self.points[v].x as f32, self.points[v].y as f32);
            path.begin(at(first));
            let mut previous = first;
            let mut current = links[first][0];
            for _ in 1..component.len() {
                path.line_to(at(current));
                let [a, b] = links[current].as_slice() else {
                    return None;
                };
                (previous, current) = (current, if *a == previous { *b } else { *a });
            }
            if current != first {
                return None;
            }
            path.end(true);
            any = true;
        }
        any.then(|| path.build())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cap_closes_a_box_and_leaves_a_plane_open() {
        let mut planes = SectionPlanes::default();
        planes.push([0.0, 0.0, -1.0, 0.2]);
        let section = SectionCap {
            planes,
            fallback_color: Some(Color(0xff8844ff)),
            layers: 1,
        };
        let cube = SceneObject::cuboid("box", [0.0; 3], [2.0, 3.0, 1.0], [0.0; 3], Color(!0))
            .expect("nondegenerate box")
            .with_source_row(7);
        let mut budget = 1024;
        let cap = cube
            .section_cap(section, 0, &mut budget)
            .expect("closed loop");
        assert_eq!(cap.scene_row(), Some(7));
        assert!(!cap.collidable);
        assert!(cap.casts_shadow);
        let noncaster = cube.clone().with_shadows(false, false);
        let unshadowed = noncaster
            .section_cap(section, 0, &mut budget)
            .expect("closed loop");
        assert!(!unshadowed.casts_shadow);
        let mut cap_area = 0.0;
        for triangle in cap.posed_triangles() {
            assert!(triangle.iter().all(|vertex| (vertex[2] - 0.2).abs() < 1e-5));
            let [a, b, c] = triangle.map(Vector3::from);
            cap_area += (b - a).cross(&(c - a)).z / 2.0;
        }
        assert!((cap_area - 6.0).abs() < 1e-5);
        assert!(
            cap.mesh
                .vertices()
                .iter()
                .all(|vertex| vertex.normal[2] > 0.99)
        );

        let sheet = SceneObject::from_mesh(
            "open".into(),
            Mesh3D::builtin("primitive:rectangle").expect("primitive rectangle"),
            [0.0, 0.0, 0.2],
            [1.0; 3],
            [0.0, 30.0, 0.0],
            Color(!0),
        )
        .expect("nondegenerate sheet");
        assert!(sheet.section_cap(section, 1, &mut budget).is_none());
    }

    #[test]
    fn two_caps_are_trimmed_by_each_others_planes() {
        let mut planes = SectionPlanes::default();
        planes.push([0.0, 0.0, -1.0, 0.2]);
        planes.push([1.0, 0.0, 0.0, -0.1]);
        let section = SectionCap {
            planes,
            fallback_color: Some(Color(0xff8844ff)),
            layers: 1,
        };
        let cube = SceneObject::cuboid("box", [0.0; 3], [2.0, 3.0, 1.0], [0.0; 3], Color(!0))
            .expect("nondegenerate box");
        assert!(cube.section_cap(section, 0, &mut 20).is_none());
        let cap = cube
            .section_cap(section, 0, &mut 1024)
            .expect("two clipped caps");
        let mut area = Vector3::zeros();
        for points in cap.posed_triangles() {
            assert!(
                points
                    .iter()
                    .all(|point| point[0] >= 0.1 - 1e-5 && point[2] <= 0.2 + 1e-5)
            );
            let [a, b, c] = points.map(Vector3::from);
            area += (b - a).cross(&(c - a)) * 0.5;
        }
        assert!((area.x + 2.1_f32).abs() < 1e-5);
        assert!((area.z - 2.7_f32).abs() < 1e-5);
    }

    #[test]
    fn closed_hole_survives_an_open_contour() {
        let mut contour = Contour::new(1e-6);
        for radius in [2.0, 1.0] {
            let corners = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]]
                .map(|point| Vector2::from(point) * radius);
            for i in 0..4 {
                contour
                    .insert_segment(corners[i], corners[(i + 1) % 4])
                    .expect("bounded contour");
            }
        }
        contour
            .insert_segment(Vector2::new(3.0, 0.0), Vector2::new(4.0, 1.0))
            .expect("open edge");
        let path = contour.closed_paths().expect("two closed loops");
        let outline = fill_outline(&path, FillRule::EvenOdd).expect("fillable contour with hole");
        let area: f32 = outline
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|&triangle| {
                let [a, b, c] = triangle.map(|index| outline.vertices[usize::from(index)]);
                (b - a).cross(c - a).abs() * 0.5
            })
            .sum();
        assert!((area - 12.0).abs() < 1e-5);
    }
}
