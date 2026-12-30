//! Runtime fracture of one closed convex solid. Clip its posed surface by
//! Voronoi half-spaces, seal every cut and center each new render/physics
//! mesh at its own volume centroid. Disconnected objects must be cut separately.
use crate::vfx::{self, V3, V4, add, check, cross, dot, finite, random, scale, sub, unit};
use std::collections::BTreeMap;
use xrack_runtime::{
    Color, MeshAsset3D, PhysicsCollider3D, PhysicsShape3D, PhysicsWorld3D, Point3D, Vector3D,
    scene3d::{Mesh3D, MeshAsset, MeshMaterial, MeshPart, MeshTopology, MeshVertex, SceneObject},
};

mod bodies;
mod cluster;
mod cut;
mod decomposition;
mod structure;
pub use cluster::{Breakable, Collection};
pub use decomposition::{Assembly, Decompose};
pub use structure::*;
#[cfg(test)]
mod tests;
pub use bodies::{BodySet, Contact, Settings};
use cut::{Face, cut, mass, validate};

#[derive(Clone, Debug)]
pub struct Shard {
    /// The source object is frozen in world coordinates at the instant of fracture.
    pub center: V3,
    pub volume: f64,
    pub mesh: Mesh3D,
    pub color: Color,
    pub interior_vertices: usize,
    pub hull: Vec<V3>,
}
impl Shard {
    pub fn collider(&self) -> Result<PhysicsCollider3D, String> {
        let points = self.hull.iter().copied().map(point).collect::<Vec<_>>();
        let piece = PhysicsShape3D::convex_hull(&points).ok_or("Degenerate convex fragment")?;
        Ok(PhysicsCollider3D::from_shapes(vec![piece]))
    }
    pub fn asset(&self) -> MeshAsset3D {
        MeshAsset3D::new(MeshAsset::Static(self.mesh.clone()))
    }
}

#[derive(Clone, Debug)]
pub struct Solid {
    faces: Vec<Face>,
    materials: Vec<MeshMaterial>,
    epsilon: f32,
    pub center: V3,
    pub volume: f64,
    pub color: Color,
}
fn point([x, y, z]: V3) -> Point3D {
    Point3D::new(x.into(), y.into(), z.into())
}
fn triangle_volume(a: V3, b: V3, c: V3) -> f64 {
    let [a, b, c] = [a, b, c].map(|v| v.map(f64::from));
    (a[0] * (b[1] * c[2] - b[2] * c[1])
        + a[1] * (b[2] * c[0] - b[0] * c[2])
        + a[2] * (b[0] * c[1] - b[1] * c[0]))
        / 6.
}
impl Solid {
    pub fn capture(object: &SceneObject) -> Result<Self, String> {
        let mut exterior = crate::terrain::surface_material(None, true);
        exterior.pbr = Some(xrack_runtime::scene3d::MeshPbr::principled());
        let mut materials = vec![exterior];
        let mut ids = BTreeMap::new();
        let mut faces = Vec::new();
        for (triangle, material) in object.surface_triangles() {
            check(
                faces.len() < 4096,
                "Split detailed solids into smaller convex pieces before fracture",
            )?;
            let slot = if let Some(m) = material {
                let key = std::ptr::from_ref(m);
                *ids.entry(key).or_insert_with(|| {
                    materials.push(m.clone());
                    materials.len() - 1
                })
            } else {
                0
            };
            faces.push(Face {
                vertices: triangle.to_vec(),
                slot,
            });
        }
        let epsilon = validate(&mut faces)?;
        let (center, volume) = mass(&faces)?;
        Ok(Self {
            faces,
            materials,
            epsilon,
            center,
            volume,
            color: object.color,
        })
    }
    /// Draw sites uniformly inside the source tetrahedra, weighted by volume.
    /// Bias can concentrate detail near a known interior point.
    pub fn seeds(&self, seed: u32, count: u32, focus: V3, bias: f32) -> Result<Vec<V3>, String> {
        check(
            (1..=64).contains(&count)
                && (0.0..=0.95).contains(&bias)
                && focus.into_iter().all(finite),
            "Invalid fracture seeds",
        )?;
        if bias > 0. {
            for face in &self.faces {
                check(
                    face.signed_distance(focus) <= self.epsilon,
                    "Fracture focus must be inside the solid",
                )?;
            }
        }
        let mut weights = vec![];
        let mut total = 0.;
        for face in &self.faces {
            let [a, b, c] = face.triangle().map(|v| sub(v, self.center));
            total += triangle_volume(a, b, c).abs();
            weights.push(total);
        }
        let mut seeds = Vec::new();
        for index in 0..count {
            let [t, p, q, r] = random(vfx::scramble(seed.wrapping_add(index)));
            let which = weights
                .partition_point(|&x| x <= t as f64 * total)
                .min(weights.len() - 1);
            let [a, b, c] = self.faces[which].triangle();
            let mut u = [p, q, r];
            u.sort_by(f32::total_cmp);
            let mut sample = scale(self.center, u[0]);
            for (v, w) in [(a, u[1] - u[0]), (b, u[2] - u[1]), (c, 1. - u[2])] {
                sample = add(sample, scale(v, w));
            }
            seeds.push(add(scale(sample, 1. - bias), scale(focus, bias)));
        }
        Ok(seeds)
    }
    /// The cut material is a separate slot. Exterior triangles retain UVs,
    /// normals, vertex colors and material settings from the source.
    pub fn fracture(
        &self,
        sites: &[V3],
        interior: MeshMaterial,
        texel_scale: f32,
    ) -> Result<Vec<Shard>, String> {
        check(
            (1..=64).contains(&sites.len())
                && sites.iter().flatten().copied().all(finite)
                && self.faces.len() * sites.len() * sites.len() <= 6_000_000
                && finite(texel_scale)
                && texel_scale > 0.,
            "Invalid or oversized 3D fracture",
        )?;
        for (i, &site) in sites.iter().enumerate() {
            check(
                self.faces
                    .iter()
                    .all(|face| face.signed_distance(site) <= self.epsilon),
                "Fracture site outside the hull",
            )?;
            for v in &sites[..i] {
                let d = sub(site, *v);
                check(
                    dot(d, d) > self.epsilon * self.epsilon * 16.,
                    "Duplicate fracture site",
                )?;
            }
        }
        let slot = self.materials.len();
        let mut materials = self.materials.clone();
        // Bake the actor's color into exterior slots only. An independent
        // cut-face material must not inherit that same tint a second time.
        let filter = xrack_runtime::scene3d::linear_color(self.color);
        for m in &mut materials {
            for (v, k) in m.base_color.iter_mut().zip(filter) {
                *v *= k;
            }
        }
        materials.push(interior);
        let materials: std::sync::Arc<[MeshMaterial]> = materials.into();
        let mut shards = Vec::new();
        let mut sum = 0.;
        for (i, &site) in sites.iter().enumerate() {
            let mut faces = self.faces.clone();
            for (k, &other) in sites.iter().enumerate() {
                if i == k {
                    continue;
                }
                let delta = sub(other, site);
                let plane = add(site, scale(delta, 0.5));
                cut(
                    &mut faces,
                    unit(delta),
                    plane,
                    self.epsilon,
                    slot,
                    texel_scale,
                )?;
            }
            let (center, volume) = mass(&faces)?;
            sum += volume;
            let (mesh, interior_vertices, hull) =
                cut::mesh(faces, center, materials.clone(), self.epsilon)?;
            shards.push(Shard {
                mesh,
                center,
                volume,
                interior_vertices,
                hull,
                color: Color(0xffffff00 | (self.color.0 & 0xff)),
            });
        }
        check(
            (sum - self.volume).abs() <= self.volume * 0.0005,
            "Fracture failed volume conservation",
        )?;
        Ok(shards)
    }
    pub fn break_at(
        &self,
        count: u32,
        seed: u32,
        focus: V3,
        bias: f32,
        tint: V4,
    ) -> Result<Vec<Shard>, String> {
        let sites = self.seeds(seed, count, focus, bias)?;
        check(
            tint.iter().all(|&v| v >= 0. && finite(v)),
            "Invalid fracture tint",
        )?;
        let mut material = crate::terrain::surface_material(None, false);
        material.base_color = tint;
        let mut pbr = xrack_runtime::scene3d::MeshPbr::principled();
        pbr.roughness = 0.84;
        material.pbr = Some(pbr);
        self.fracture(&sites, material, 1.)
    }
}

/// Give a terrain silhouette depth. The same source can be rendered intact,
/// decomposed into a compound collider, or turned into a damage graph.
pub fn extrude(outline: &crate::art2d::Contour, depth: f32, tint: V4) -> Result<Mesh3D, String> {
    check(
        (0.0001..=1e5).contains(&depth) && tint.iter().all(|v| *v >= 0. && finite(*v)),
        "Invalid extrusion",
    )?;
    let flat = crate::art2d::triangulate(outline)?;
    let h = depth * 0.5;
    let mut vertices = vec![];
    let mut add_face = |pts: [V3; 3]| {
        let [a, b, c] = pts;
        let normal = unit(cross(sub(b, a), sub(c, a)));
        vertices.extend(pts.map(|position| MeshVertex {
            position,
            normal,
            uv: [position[0], position[1]],
            uv1: [0.; 2],
            color: [1.; 4],
        }));
    };
    for triangle in flat.indices.as_chunks::<3>().0 {
        let [a, b, c] = triangle.map(|i| flat.points[i as usize]);
        add_face([a, b, c].map(|[x, y]| [x, y, h]));
        add_face([a, c, b].map(|[x, y]| [x, y, -h]));
    }
    let clockwise = outline.signed_area() < 0.;
    for (a, b) in outline.edges() {
        let ([u, v], [x, y]) = if clockwise { (b, a) } else { (a, b) };
        add_face([[u, v, -h], [x, y, -h], [u, v, h]]);
        add_face([[u, v, h], [x, y, -h], [x, y, h]]);
    }
    let part = MeshPart {
        vertices: 0..vertices.len(),
        material: 0,
        topology: MeshTopology::Triangles,
        lighting: Default::default(),
        volume_inverse: None,
    };
    let mut mat = crate::terrain::surface_material(None, false);
    mat.base_color = tint;
    Mesh3D::imported(vertices, vec![], vec![part], vec![mat]).map_err(str::to_owned)
}
