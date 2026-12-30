//! Surface reconstruction shares the same density estimate in canvas and
//! world space. No image warp is used to move the liquid silhouette.
use super::*;
use crate::art2d::Mesh;
use xrack_runtime::scene3d::{
    Mesh3D, MeshDielectric, MeshPart, MeshPbr, MeshTopology, MeshTransmission, MeshVertex,
};

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WaterSkin {
    pub color: [f32; 4],
    pub ior: f32,
    pub roughness: f32,
    pub transmission: f32,
    pub threshold: f32,
}
impl Default for WaterSkin {
    fn default() -> Self {
        Self {
            color: [0.09, 0.59, 0.83, 1.],
            ior: 1.333,
            roughness: 0.13,
            transmission: 0.68,
            threshold: 0.5,
        }
    }
}
#[derive(Clone, Copy, Default)]
struct Point {
    p: V3,
    level: f32,
    foam: f32,
    gradient: V3,
}
fn intersect(a: Point, b: Point, iso: f32) -> Point {
    let t = ((iso - a.level) / (b.level - a.level)).clamp(0., 1.);
    Point {
        p: add(a.p, scale(sub(b.p, a.p), t)),
        level: iso,
        foam: a.foam + t * (b.foam - a.foam),
        gradient: add(a.gradient, scale(sub(b.gradient, a.gradient), t)),
    }
}
impl Liquid {
    fn density(&self) -> (Vec<Point>, [usize; 3]) {
        let tank = self.state.tank;
        let dim = tank.dimensions();
        let [w, h, d] = tank.cells.map(|v| v as usize);
        let stride = [1, w + 1, (w + 1) * (h + 1)];
        let mut grid = vec![Point::default(); stride[2] * if dim == 2 { 1 } else { d + 1 }];
        for (i, v) in grid.iter_mut().enumerate() {
            let c = [i % (w + 1), i % (stride[2]) / stride[1], i / stride[2]];
            v.p = std::array::from_fn(|k| tank.origin[k] + c[k] as f32 * tank.spacing);
        }
        for p in self.particles() {
            let v = sub(p.position, tank.origin).map(|x| x / tank.spacing);
            let mut base = 0;
            let mut frac = [0.; 3];
            for k in 0..dim {
                let x = (v[k] as usize).min(tank.cells[k] as usize - 1);
                frac[k] = (v[k] - x as f32).clamp(0., 1.);
                base += x * stride[k];
            }
            for index in 0..1 << dim {
                let mut weight = 1. / (1 << dim) as f32;
                let mut i = base;
                for k in 0..dim {
                    if (index >> k) & 1 == 0 {
                        weight *= 1. - frac[k];
                    } else {
                        i += stride[k];
                        weight *= frac[k];
                    }
                }
                grid[i].level += weight;
                grid[i].foam += weight * p.foam;
            }
        }
        for (i, v) in grid.iter_mut().enumerate() {
            if v.level > 0. {
                v.foam /= v.level;
            }
            if dim == 3 {
                let x = i % stride[1];
                let y = i % stride[2] / stride[1];
                let z = i / stride[2];
                if x == 0 || y == 0 || z == 0 || x == w || y == h || z == d {
                    v.level = 0.;
                }
            }
        }
        if dim == 3 {
            // Interpolate the outward density gradient across tetrahedral
            // boundaries to keep specular highlights continuous.
            for i in 0..grid.len() {
                let coords = [i % stride[1], i % stride[2] / stride[1], i / stride[2]];
                let grad = std::array::from_fn(|k| {
                    let before = if coords[k] > 0 { i - stride[k] } else { i };
                    let after = if coords[k] < [w, h, d][k] {
                        i + stride[k]
                    } else {
                        i
                    };
                    grid[before].level - grid[after].level
                });
                grid[i].gradient = grad;
            }
        }
        (grid, stride)
    }
    /// Clip each grid triangle against the free surface.
    pub fn canvas(&self, iso: f32) -> Result<Option<Mesh>, String> {
        let t = self.state.tank;
        check(
            t.dimensions() == 2 && (0.001..=2.).contains(&iso),
            "Expected a 2D density field",
        )?;
        let (points, s) = self.density();
        let mut mesh = Mesh::default();
        for y in 0..t.cells[1] as usize {
            for x in 0..t.cells[0] as usize {
                let a = y * s[1] + x;
                let b = a + 1;
                let c = a + s[1];
                let d = c + 1;
                for tri in [[a, b, d], [a, d, c]] {
                    let mut vertices = [Point::default(); 4];
                    let mut n = 0;
                    for i in 0..3 {
                        let (p, q) = (points[tri[i]], points[tri[(i + 1) % 3]]);
                        if p.level >= iso {
                            vertices[n] = p;
                            n += 1;
                        }
                        if (p.level >= iso) != (q.level >= iso) {
                            vertices[n] = intersect(p, q, iso);
                            n += 1;
                        }
                    }
                    if n < 3 {
                        continue;
                    }
                    let start = mesh.points.len() as u32;
                    check(
                        start < 262140,
                        "Canvas liquid mesh exceeded the draw budget",
                    )?;
                    for p in &vertices[..n] {
                        mesh.points.push([p.p[0], p.p[1]]);
                        mesh.uv.push(std::array::from_fn(|k| {
                            (p.p[k] - t.origin[k]) / (t.cells[k] as f32 * t.spacing)
                        }));
                    }
                    for i in 2..n as u32 {
                        mesh.indices.extend([start, start + i - 1, start + i]);
                    }
                }
            }
        }
        if mesh.indices.is_empty() {
            return Ok(None);
        }
        mesh.validate()?;
        Ok(Some(mesh))
    }
    pub fn sheet(&self, style: WaterSkin) -> Result<Option<Mesh3D>, String> {
        let Some(section) = self.canvas(style.threshold)? else {
            return Ok(None);
        };
        let mut out = vec![];
        for tri in section.indices.as_chunks::<3>().0 {
            let points = tri.map(|j| {
                let [x, y] = section.points[j as usize];
                Point {
                    p: [x, y, 0.],
                    level: style.threshold,
                    foam: 0.,
                    gradient: [0.; 3],
                }
            });
            style.triangle(&mut out, points, [0., 0., 1.])?;
        }
        style.finish(out)
    }
    pub fn mesh(&self, style: WaterSkin) -> Result<Option<Mesh3D>, String> {
        let t = self.state.tank;
        check(
            t.dimensions() == 3 && (0.001..=2.).contains(&style.threshold),
            "Expected a 3D density field",
        )?;
        let (samples, stride) = self.density();
        let mut out = vec![];
        let [w, h, d] = t.cells.map(|v| v as usize);
        for z in 0..d {
            for y in 0..h {
                for x in 0..w {
                    let cell = x + y * stride[1] + z * stride[2];
                    let cube: [Point; 8] = std::array::from_fn(|i| {
                        samples[cell + (i & 1) + ((i >> 1) & 1) * stride[1] + (i >> 2) * stride[2]]
                    });
                    if cube.iter().all(|p| p.level < style.threshold)
                        || cube.iter().all(|p| p.level >= style.threshold)
                    {
                        continue;
                    }
                    for tet in [
                        [0, 1, 3, 7],
                        [0, 3, 2, 7],
                        [0, 2, 6, 7],
                        [0, 6, 4, 7],
                        [0, 4, 5, 7],
                        [0, 5, 1, 7],
                    ] {
                        let points = tet.map(|i| cube[i]);
                        let mut crossings = vec![];
                        let mut direction = [0.; 3];
                        for a in 0..4 {
                            if points[a].level < style.threshold {
                                continue;
                            }
                            for b in 0..4 {
                                if points[b].level >= style.threshold {
                                    continue;
                                }
                                crossings.push(intersect(points[a], points[b], style.threshold));
                                direction = add(direction, sub(points[b].p, points[a].p));
                            }
                        }
                        if crossings.len() < 3 {
                            continue;
                        }
                        if crossings.len() == 4 {
                            crossings.swap(2, 3);
                        }
                        for i in 2..crossings.len() {
                            style.triangle(
                                &mut out,
                                [crossings[0], crossings[i - 1], crossings[i]],
                                direction,
                            )?;
                        }
                    }
                }
            }
        }
        style.finish(out)
    }
}
impl Basin {
    /// Reconstruct the same wet and dry slopes used by the solver. The bed
    /// occupies the cell centers shared with the surface, including dry land.
    pub fn bed_mesh(
        &self,
        submerged: [f32; 4],
        exposed: [f32; 4],
    ) -> Result<Option<Mesh3D>, String> {
        self.validate()?;
        check(
            submerged
                .into_iter()
                .chain(exposed)
                .all(|v| (0.0..=1.).contains(&v)),
            "Invalid bed color",
        )?;
        let [w, h] = self.size.map(|n| n as usize);
        if w < 2 || h < 2 {
            return Ok(None);
        }
        check(
            (w - 1) * (h - 1) <= 250_000,
            "Partition the water bed into smaller patches",
        )?;
        let bed = |i: usize| {
            let [x, z] = self.center(i);
            [x, self.cells[i].bed, z]
        };
        let mut vertices = Vec::with_capacity((w - 1) * (h - 1) * 6);
        for j in 1..h {
            for i in 1..w {
                let q = j * w + i;
                for face in [[q - w - 1, q - 1, q], [q - w - 1, q, q - w]] {
                    let [a, b, c] = face.map(bed);
                    let normal = unit(cross(sub(b, a), sub(c, a)));
                    for idx in face {
                        let position = bed(idx);
                        let v = self.cells[idx];
                        let t = if v.wall {
                            0.
                        } else {
                            (v.depth / (self.spacing * 2.4)).clamp(0., 1.)
                        };
                        let color =
                            std::array::from_fn(|k| exposed[k] + (submerged[k] - exposed[k]) * t);
                        vertices.push(MeshVertex {
                            position,
                            normal,
                            uv: [position[0], position[2]],
                            uv1: [0.; 2],
                            color,
                        });
                    }
                }
            }
        }
        let mut material = crate::terrain::surface_material(None, true);
        let mut pbr = MeshPbr::principled();
        pbr.metallic = 0.;
        pbr.roughness = 0.86;
        material.pbr = Some(pbr);
        let part = MeshPart {
            vertices: 0..vertices.len(),
            topology: MeshTopology::Triangles,
            material: 0,
            lighting: Default::default(),
            volume_inverse: None,
        };
        Mesh3D::imported(vertices, vec![], vec![part], vec![material])
            .map(Some)
            .map_err(str::to_owned)
    }

    /// Clip each partially wet face at the intersection of its water level and
    /// the sloped bed. Both triangles sharing an edge compute the same point.
    pub fn mesh(&self, style: WaterSkin) -> Result<Option<Mesh3D>, String> {
        self.validate()?;
        style.validate()?;
        let [w, h] = self.size.map(|v| v as usize);
        if w < 2 || h < 2 {
            return Ok(None);
        }
        let mut out = vec![];
        let wet = |i: usize| !self.cells[i].wall && self.cells[i].depth > 1e-5;
        let point = |i: usize| {
            let [x, z] = self.center(i);
            let c = self.cells[i];
            let [u, v] = c.velocity();
            let speed = u.hypot(v);
            Point {
                p: [x, c.level(), z],
                level: c.depth,
                foam: (speed * 0.24 + (1. - c.depth / self.spacing).max(0.) * 0.23).clamp(0., 1.),
                gradient: [0.; 3],
            }
        };
        let edge = |a: usize, b: usize| {
            let (left, right) = if wet(a) { (a, b) } else { (b, a) };
            let mut shore = point(left);
            let delta = self.cells[right].bed - self.cells[left].bed;
            let f = if self.cells[right].wall {
                0.5
            } else if delta > shore.level {
                shore.level / delta
            } else {
                1.
            };
            let other = point(right);
            for k in [0, 2] {
                shore.p[k] += f * (other.p[k] - shore.p[k]);
            }
            shore.foam = shore.foam.max(0.36);
            shore.level = if self.cells[right].wall {
                shore.level
            } else {
                (shore.level - f * delta).max(0.)
            };
            shore
        };
        for j in 1..h {
            for i in 1..w {
                let q = j * w + i;
                for face in [[q - w - 1, q - 1, q], [q - w - 1, q, q - w]] {
                    let mut vertices = [Point::default(); 4];
                    let mut count = 0;
                    for k in 0..3 {
                        let (a, b) = (face[k], face[(k + 1) % 3]);
                        if wet(a) {
                            vertices[count] = point(a);
                            count += 1;
                        }
                        if wet(a) != wet(b) {
                            vertices[count] = edge(a, b);
                            count += 1;
                        }
                    }
                    for k in 2..count {
                        style.triangle(
                            &mut out,
                            [vertices[0], vertices[k - 1], vertices[k]],
                            [0., 1., 0.],
                        )?;
                    }
                }
            }
        }
        // Close the outside edge down to the bed, never across dry cells.
        let mut skirt = |i: usize, j: usize, outward: V3| -> Result<(), String> {
            if !wet(i) && !wet(j) {
                return Ok(());
            }
            let a = if wet(i) { point(i) } else { edge(i, j) };
            let b = if wet(j) { point(j) } else { edge(i, j) };
            let lower = |mut p: Point| {
                p.p[1] -= p.level;
                p.foam = 0.;
                p
            };
            style.triangle(&mut out, [a, b, lower(a)], outward)?;
            style.triangle(&mut out, [lower(a), b, lower(b)], outward)
        };
        for i in 1..w {
            skirt(i - 1, i, [0., 0., -1.])?;
            let last = i + w * (h - 1);
            skirt(last - 1, last, [0., 0., 1.])?;
        }
        for j in 1..h {
            skirt((j - 1) * w, j * w, [-1., 0., 0.])?;
            skirt(j * w - 1, (j + 1) * w - 1, [1., 0., 0.])?;
        }
        style.finish(out)
    }
}
impl WaterSkin {
    fn triangle(
        &self,
        v: &mut Vec<MeshVertex>,
        mut pts: [Point; 3],
        toward: V3,
    ) -> Result<(), String> {
        check(
            v.len() < 1_500_000,
            "Partition this liquid surface into smaller domains",
        )?;
        let [a, b, c] = pts.map(|p| p.p);
        let mut n = cross(sub(b, a), sub(c, a));
        let length = magnitude(n);
        if length < 1e-10 {
            return Ok(());
        }
        if dot(n, toward) < 0. {
            pts.swap(1, 2);
            n = scale(n, -1.);
        }
        // Near an isovalue vertex, valid tiny triangles fall below the
        // vector helper's velocity cutoff. Normalize by their own area.
        let normal = scale(n, 1. / length);
        for p in pts {
            let mut color = self.color;
            for v in &mut color[..3] {
                *v += p.foam.clamp(0., 1.) * (1. - *v);
            }
            v.push(MeshVertex {
                position: p.p,
                normal: if dot(p.gradient, normal) > 1e-6 {
                    unit(p.gradient)
                } else {
                    normal
                },
                uv: [p.p[0], p.p[2]],
                uv1: [0.; 2],
                color,
            });
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<(), String> {
        check(
            self.color.into_iter().all(|v| (0.0..=1.).contains(&v))
                && (1.0..=3.).contains(&self.ior)
                && (0.0..=1.).contains(&self.transmission)
                && (0.0..=1.).contains(&self.roughness)
                && (0.001..=2.).contains(&self.threshold),
            "Invalid water material",
        )
    }
    fn finish(&self, vertices: Vec<MeshVertex>) -> Result<Option<Mesh3D>, String> {
        if vertices.is_empty() {
            return Ok(None);
        }
        self.validate()?;
        let mut m = crate::terrain::surface_material(None, true);
        let mut p = MeshPbr::principled();
        p.roughness = self.roughness;
        p.metallic = 0.;
        p.transmission = Some(Box::new(MeshTransmission {
            factor: self.transmission,
            volume: None,
            texture: None,
        }));
        p.dielectric = Some(Box::new(MeshDielectric {
            ior: self.ior,
            specular: 1.,
            tint: 0.,
            color: [1.; 3],
            specular_texture: None,
            color_texture: None,
        }));
        m.pbr = Some(p);
        let part = MeshPart {
            vertices: 0..vertices.len(),
            topology: MeshTopology::Triangles,
            material: 0,
            lighting: Default::default(),
            volume_inverse: None,
        };
        Mesh3D::imported(vertices, vec![], vec![part], vec![m])
            .map(Some)
            .map_err(str::to_owned)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_iso_edges_keep_unit_normals() -> Result<(), String> {
        let style = WaterSkin::default();
        let mut vertices = vec![];
        let face = [[0., 0., 0.], [0., 0., 0.0002], [0.0002, 0., 0.]].map(|p| Point {
            p,
            ..Default::default()
        });
        style.triangle(&mut vertices, face, [0., 1., 0.])?;
        assert_eq!(vertices.len(), 3);
        assert!(
            vertices
                .iter()
                .all(|v| (magnitude(v.normal) - 1.).abs() < 1e-6)
        );
        assert!(style.finish(vertices)?.is_some());
        Ok(())
    }
}
