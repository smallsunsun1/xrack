//! Project opaque receiver triangles and reuse meshes across scene snapshots.

use std::sync::{Arc, Mutex};

use nalgebra::Vector3;

use super::SceneObject;
use crate::scene3d::{
    Mesh3D, MeshAlphaMode, MeshVertex, SceneTransform,
    decal::{DecalVolume, PlacedDecal},
    mesh::{geometry::GeometryCache, morph::MorphPose, skin::SkinPose},
};

const MAX_DECAL_VERTICES: usize = 192_000;
type Point = Vector3<f64>;

#[derive(Clone, PartialEq)]
struct Recipe {
    mesh: Mesh3D,
    skin: Option<Arc<SkinPose>>,
    morph: Option<Arc<MorphPose>>,
    relative: SceneTransform,
    volume: DecalVolume,
}

static CACHE: Mutex<GeometryCache<Recipe, { 2 * MAX_DECAL_VERTICES }>> =
    Mutex::new(GeometryCache::new());

impl SceneObject {
    pub(in crate::scene3d) fn project_decal(&self, decal: &PlacedDecal) -> Option<Self> {
        if self.projected_decal
            || self
                .surface_instances
                .as_ref()
                .is_some_and(|source| source.uses_item_texture)
            || self.mesh.shader_displacement() != 0.0
            || self.tint_alpha() < 1.0
        {
            return None;
        }
        let relative = self.world_transform().relative_to(decal.transform)?;
        let recipe = Recipe {
            mesh: self.mesh.clone(),
            skin: self.skin.clone(),
            morph: self.morph.clone(),
            relative,
            volume: decal.decal.volume,
        };
        let cached = CACHE.lock().ok().and_then(|mut cache| cache.get(&recipe));
        let mesh = if let Some(mesh) = cached {
            mesh
        } else {
            let mesh = self.decal_mesh(&recipe)?;
            if let Ok(mut cache) = CACHE.lock() {
                if let Some(existing) = cache.get(&recipe) {
                    existing
                } else {
                    cache.insert(recipe, mesh.clone());
                    mesh
                }
            } else {
                mesh
            }
        };
        let mut object = Self::from_transform(
            self.id.clone(),
            mesh.styled(decal.material.as_ref()),
            self.world_transform(),
            decal.color,
        );
        object.source_row = self.source_row;
        object.section_rank = self.section_rank;
        object.lighting_index = self.lighting_index;
        object.lod_coverage = self.lod_coverage;
        object.instancing_lod = self.instancing_lod;
        object.layers = self.layers & decal.layers;
        object.opacity = decal.opacity;
        object.casts_shadow = false;
        object.receives_shadow = false;
        object.casts_reflections = self.casts_reflections;
        object.receives_reflections = self.receives_reflections;
        object.motion_vector_enabled = false;
        object.pickable = false;
        object.collidable = false;
        object.projected_decal = true;
        Some(object)
    }

    fn decal_mesh(&self, recipe: &Recipe) -> Option<Mesh3D> {
        let deformation = self.vertex_deformation();
        let linear = recipe.relative.linear.cast::<f64>();
        let origin = recipe.relative.origin.cast::<f64>();
        let mut vertices = Vec::new();
        let mut append = |vertex| {
            let mut points = deformation
                .deform::<false>(vertex, *self.mesh.triangle_at(vertex))
                .map(|vertex| origin + linear * Point::from(vertex.position.map(f64::from)));
            if recipe.relative.reflected {
                points.swap(1, 2);
            }
            clip_triangle(points, recipe.volume, &mut vertices);
            vertices.len() > MAX_DECAL_VERTICES
        };

        let opaque = |material: Option<&crate::scene3d::MeshMaterial>| {
            material.is_none_or(|material| {
                material.effective_alpha_mode() == MeshAlphaMode::Opaque
                    && !material.is_blended()
                    && material.transmission_blur().is_none()
                    && material.vertex_program().is_none()
            })
        };
        let overflow = if !deformation.moves_positions()
            && let Some(tree) = self.mesh.pick_tree()
        {
            let inverse = recipe.relative.inverse;
            let offset = -(inverse * recipe.relative.origin);
            let rows = std::array::from_fn(|i| {
                [inverse[(i, 0)], inverse[(i, 1)], inverse[(i, 2)], offset[i]]
            });
            let bounds = recipe.volume.bounds().transform(rows);
            tree.visit_aabb(bounds, |triangle| {
                let material = self
                    .mesh
                    .parts()
                    .get(triangle.part as usize)
                    .and_then(|part| self.mesh.materials().get(part.material));
                opaque(material) && append(triangle.vertex as usize)
            })
        } else {
            self.mesh
                .triangle_sections()
                .filter(|(_, material)| opaque(*material))
                .flat_map(|(range, _)| range.step_by(3))
                .any(append)
        };
        if overflow || vertices.is_empty() {
            return None;
        }
        // Return to the receiver's space so capture-relative scaling and
        // distance LOD use the same origin as the underlying surface.
        let inverse = recipe.relative.inverse.cast::<f64>();
        for vertex in &mut vertices {
            let point = inverse * (Point::from(vertex.position.map(f64::from)) - origin);
            vertex.position = point.cast().into();
            let normal = linear.transpose() * Point::from(vertex.normal.map(f64::from));
            vertex.normal = normal.try_normalize(1e-14)?.cast().into();
        }
        if recipe.relative.reflected {
            for triangle in vertices.chunks_exact_mut(3) {
                triangle.swap(1, 2);
            }
        }
        Mesh3D::prepare_decal(vertices)
    }
}

fn clip_triangle(points: [Point; 3], volume: DecalVolume, vertices: &mut Vec<MeshVertex>) {
    let Some(normal) = (points[1] - points[0])
        .cross(&(points[2] - points[0]))
        .try_normalize(1e-14)
    else {
        return;
    };
    if normal.z < volume.minimum_normal {
        return;
    }

    // Clipping a convex triangle against six half-spaces needs at most nine points.
    let mut polygon = [Point::zeros(); 10];
    polygon[..3].copy_from_slice(&points);
    let mut scratch = [Point::zeros(); 10];
    let mut count = 3;
    for (axis, edge) in volume.half_size.into_iter().enumerate() {
        for sign in [-1.0, 1.0] {
            let signed = |point: Point| sign * point[axis] - edge;
            let mut previous = polygon[count - 1];
            let mut distance = signed(previous);
            let mut next_count = 0;
            for &point in &polygon[..count] {
                let next_distance = signed(point);
                if (distance > 0.0) != (next_distance > 0.0) {
                    let crossing =
                        previous + (point - previous) * (distance / (distance - next_distance));
                    // A point exactly on the plane is also an inside endpoint.
                    if distance != 0.0 && next_distance != 0.0 {
                        scratch[next_count] = crossing;
                        next_count += 1;
                    }
                }
                if next_distance <= 0.0 {
                    scratch[next_count] = point;
                    next_count += 1;
                }
                previous = point;
                distance = next_distance;
            }
            if next_count < 3 {
                return;
            }
            count = next_count;
            std::mem::swap(&mut polygon, &mut scratch);
        }
    }

    let vertex = |mut point: Point| {
        let uv = [
            (0.5 + point.x / (2.0 * volume.half_size[0])).clamp(0.0, 1.0) as f32,
            (0.5 - point.y / (2.0 * volume.half_size[1])).clamp(0.0, 1.0) as f32,
        ];
        point.z += volume.offset;
        MeshVertex {
            position: point.cast().into(),
            normal: normal.cast().into(),
            uv,
            uv1: [0.0; 2],
            color: [1.0; 4],
        }
    };
    for pair in polygon[1..count].windows(2) {
        if (pair[0] - polygon[0])
            .cross(&(pair[1] - polygon[0]))
            .norm_squared()
            > 1e-24
        {
            vertices.extend([vertex(polygon[0]), vertex(pair[0]), vertex(pair[1])]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decal_clips_to_its_box_and_preserves_uvs_across_triangle_edges() -> Result<(), &'static str>
    {
        let volume = DecalVolume::new(crate::Vector3D::new(2.0, 1.0, 0.5), 75.0, 0.001)
            .ok_or("invalid test projector")?;
        let [a, b, c, d] = [
            [-4.0, -3.0, 0.0],
            [4.0, -3.0, 0.0],
            [4.0, 3.0, 0.0],
            [-4.0, 3.0, 0.0],
        ]
        .map(Point::from);
        let mut vertices = Vec::new();
        clip_triangle([a, b, c], volume, &mut vertices);
        clip_triangle([a, c, d], volume, &mut vertices);
        let area: f32 = vertices
            .chunks_exact(3)
            .map(|points| {
                let a = Vector3::from(points[0].position);
                let b = Vector3::from(points[1].position);
                let c = Vector3::from(points[2].position);
                (b - a).cross(&(c - a)).norm() * 0.5
            })
            .sum();
        assert!((area - 2.0).abs() < 1e-6);
        for vertex in &vertices {
            let [x, y, z] = vertex.position;
            assert!((vertex.uv[0] - (x + 1.0) * 0.5).abs() < 1e-6);
            assert!((vertex.uv[1] - (0.5 - y)).abs() < 1e-6);
            assert_eq!(z, 0.001);
        }
        let count = vertices.len();
        clip_triangle([c, b, a], volume, &mut vertices);
        clip_triangle(
            [a, b, c].map(|point| point + Point::z()),
            volume,
            &mut vertices,
        );
        assert_eq!(vertices.len(), count);
        Ok(())
    }
}
