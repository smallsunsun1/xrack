//! Convert a closed posed mesh into independent convex solids. Rectilinear
//! architecture is partitioned exactly. General surfaces use the physics
//! library's convex decomposition and a user-visible volume tolerance.
use super::*;
use std::collections::{BTreeSet, VecDeque};

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Decompose {
    pub resolution: u32,
    pub max_parts: u32,
    pub concavity: f32,
    pub volume_error: f64,
    pub interior: V4,
}
impl Default for Decompose {
    fn default() -> Self {
        Self {
            resolution: 48,
            max_parts: 32,
            concavity: 0.002,
            volume_error: 0.06,
            interior: [0.32, 0.17, 0.08, 1.],
        }
    }
}
#[derive(Clone, Debug)]
pub struct Assembly {
    pub solids: Vec<Solid>,
    pub original_volume: f64,
    pub volume: f64,
    pub approximate: bool,
}
struct Shell {
    points: Vec<V3>,
    indices: Vec<[u32; 3]>,
    faces: Vec<Face>,
    epsilon: f32,
}
fn shells(faces: Vec<Face>) -> Result<Vec<Shell>, String> {
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for v in faces.iter().flat_map(|f| f.vertices.iter()) {
        check(
            v.position.into_iter().all(finite),
            "Invalid decomposition coordinate",
        )?;
        for i in 0..3 {
            lo[i] = lo[i].min(v.position[i]);
            hi[i] = hi[i].max(v.position[i]);
        }
    }
    let eps = (sub(hi, lo).into_iter().fold(0., f32::max) * 1e-6).max(1e-7);
    let mut welded = BTreeMap::new();
    let mut cells = vec![];
    let mut samples = vec![];
    let mut edges = BTreeMap::new();
    for (i, f) in faces.iter().enumerate() {
        let ids = f.triangle().map(|p| {
            let k = sub(p, lo).map(|v| (v / eps).round() as i32);
            *welded.entry(k).or_insert_with(|| {
                let id = samples.len();
                samples.push(p);
                id
            })
        });
        cells.push(ids);
        for j in 0..3 {
            let a = ids[j];
            let b = ids[(j + 1) % 3];
            check(a != b, "Collapsed mesh edge")?;
            edges
                .entry((a.min(b), a.max(b)))
                .or_insert_with(Vec::new)
                .push((i, a < b));
        }
    }
    let mut adj = vec![vec![]; faces.len()];
    for list in edges.into_values() {
        let [(a, d), (b, e)] = list[..] else {
            return Err("Decomposition requires closed two-manifold components".into());
        };
        adj[a].push((b, d == e));
        adj[b].push((a, d == e));
    }
    let mut flipped = vec![None; faces.len()];
    let mut sections = vec![];
    for root in 0..faces.len() {
        if flipped[root].is_some() {
            continue;
        }
        let mut pending = VecDeque::from([(root, false)]);
        let mut shell = Shell {
            points: vec![],
            indices: vec![],
            faces: vec![],
            epsilon: eps,
        };
        let mut vertices = BTreeMap::new();
        while let Some((i, inverse)) = pending.pop_front() {
            if let Some(old) = flipped[i] {
                check(inverse == old, "Mesh is not orientable")?;
                continue;
            }
            flipped[i] = Some(inverse);
            let mut face = faces[i].clone();
            let mut ids = cells[i].map(|v| {
                *vertices.entry(v).or_insert_with(|| {
                    let id = shell.points.len() as u32;
                    shell.points.push(samples[v]);
                    id
                })
            });
            if inverse {
                ids.swap(0, 1);
                face.vertices.swap(0, 1);
            }
            shell.faces.push(face);
            shell.indices.push(ids);
            for &(n, swap) in &adj[i] {
                pending.push_back((n, swap != inverse));
            }
        }
        sections.push(shell);
    }
    Ok(sections)
}
impl Shell {
    fn volume(&self) -> f64 {
        let o = self.points[0];
        self.indices
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| sub(self.points[i as usize], o));
                triangle_volume(a, b, c)
            })
            .sum::<f64>()
            .abs()
    }

    /// Preserve right-angle cuts exactly even if the building instance has
    /// been placed under a rotated parent.
    fn aligned_boxes(&self, max: usize) -> Option<Vec<Vec<[V3; 3]>>> {
        if let Some(v) = self.boxes(max) {
            return Some(v);
        }
        let normal = |f: &Face| {
            let [p, q, r] = f.triangle();
            unit(cross(sub(q, p), sub(r, p)))
        };
        let a = normal(self.faces.first()?);
        let b = normal(self.faces.iter().find(|f| dot(normal(f), a).abs() < 1e-5)?);
        let c = unit(cross(a, b));
        let axes = [a, unit(cross(c, a)), c];
        let base = self.points[0];
        let map = |p| axes.map(|axis| dot(sub(p, base), axis));
        let mut local = Self {
            points: self.points.iter().copied().map(map).collect(),
            indices: self.indices.clone(),
            faces: self.faces.clone(),
            epsilon: self.epsilon * 4.,
        };
        for v in local.faces.iter_mut().flat_map(|f| f.vertices.iter_mut()) {
            v.position = map(v.position);
        }
        let mut blocks = local.boxes(max)?;
        for v in blocks.iter_mut().flatten().flatten() {
            *v = axes
                .iter()
                .zip(*v)
                .fold(base, |p, (&axis, x)| add(p, scale(axis, x)));
        }
        Some(blocks)
    }
    fn boxes(&self, max: usize) -> Option<Vec<Vec<[V3; 3]>>> {
        if self.faces.iter().any(|f| {
            let [a, b, c] = f.triangle();
            !(0..3)
                .any(|i| (a[i] - b[i]).abs() <= self.epsilon && (a[i] - c[i]).abs() <= self.epsilon)
        }) {
            return None;
        }
        let axis: [Vec<f32>; 3] = std::array::from_fn(|i| {
            let mut v = self.points.iter().map(|p| p[i]).collect::<Vec<_>>();
            v.sort_by(f32::total_cmp);
            v.dedup_by(|a, b| (*a - *b).abs() <= self.epsilon);
            v
        });
        let shape = axis.each_ref().map(|a| a.len() - 1);
        let [w, h, d] = shape;
        if shape.contains(&0)
            || w.saturating_mul(h).saturating_mul(d) > 262144
            || h.saturating_mul(d).saturating_mul(self.faces.len()) > 16_000_000
        {
            return None;
        }
        let mut filled = BTreeSet::new();
        let center = |i: usize, k: usize| (axis[i][k] + axis[i][k + 1]) * 0.5;
        for z in 0..d {
            for y in 0..h {
                let mut x_planes = vec![];
                let y0 = center(1, y);
                let z0 = center(2, z);
                for f in &self.faces {
                    let triangle = f.triangle();
                    let p = triangle[0][0];
                    if triangle.iter().any(|v| (v[0] - p).abs() > self.epsilon) {
                        continue;
                    }
                    let edges: [f32; 3] = std::array::from_fn(|i| {
                        let a = triangle[i];
                        let b = triangle[(i + 1) % 3];
                        (a[1] - y0) * (b[2] - z0) - (a[2] - z0) * (b[1] - y0)
                    });
                    if edges.iter().all(|v| *v >= -1e-6) || edges.iter().all(|v| *v <= 1e-6) {
                        x_planes.push(p);
                    }
                }
                x_planes.sort_by(f32::total_cmp);
                x_planes.dedup_by(|a, b| (*a - *b).abs() <= self.epsilon);
                if x_planes.len() % 2 != 0 {
                    return None;
                }
                for x in 0..w {
                    if x_planes.partition_point(|v| *v < center(0, x)) % 2 != 0 {
                        filled.insert([x, y, z]);
                    }
                }
            }
        }
        let mut output = vec![];
        while let Some(&[x, y, z]) = filled.first() {
            if output.len() >= max {
                return None;
            }
            let mut u = x + 1;
            while filled.contains(&[u, y, z]) {
                u += 1;
            }
            let mut v = y + 1;
            while (x..u).all(|i| filled.contains(&[i, v, z])) {
                v += 1;
            }
            let mut t = z + 1;
            while (x..u).all(|i| (y..v).all(|j| filled.contains(&[i, j, t]))) {
                t += 1;
            }
            for i in x..u {
                for j in y..v {
                    for k in z..t {
                        filled.remove(&[i, j, k]);
                    }
                }
            }
            let lo = [axis[0][x], axis[1][y], axis[2][z]];
            let hi = [axis[0][u], axis[1][v], axis[2][t]];
            let corner =
                |id: usize| std::array::from_fn(|i| if id & (1 << i) == 0 { lo[i] } else { hi[i] });
            let mut list = vec![];
            for [a, b, c, d] in [
                [0, 1, 3, 2],
                [4, 5, 7, 6],
                [0, 1, 5, 4],
                [2, 3, 7, 6],
                [0, 2, 6, 4],
                [1, 3, 7, 5],
            ] {
                list.push([a, b, c].map(corner));
                list.push([a, c, d].map(corner));
            }
            output.push(list);
        }
        (!output.is_empty()).then_some(output)
    }
    fn sample(&self, p: V3) -> Option<(&Face, [f32; 3])> {
        for f in &self.faces {
            let [a, b, c] = f.triangle();
            let u = sub(b, a);
            let v = sub(c, a);
            let d = sub(p, a);
            let n = cross(u, v);
            let area = dot(n, n);
            if area < 1e-16 || dot(n, d).abs() > self.epsilon * area.sqrt() * 8. {
                continue;
            }
            let x = dot(cross(d, v), n) / area;
            let y = dot(cross(u, d), n) / area;
            if x >= -1e-4 && y >= -1e-4 && x + y <= 1.0001 {
                return Some((f, [1. - x - y, x, y]));
            }
        }
        None
    }
    fn remap(&self, t: [V3; 3], inside: usize) -> Face {
        let center = scale(add(add(t[0], t[1]), t[2]), 1. / 3.);
        let slot = self.sample(center).map_or(inside, |v| v.0.slot);
        let normal = unit(cross(sub(t[1], t[0]), sub(t[2], t[0])));
        let vertices = t
            .into_iter()
            .map(|position| {
                let mut vertex = MeshVertex {
                    position,
                    normal,
                    uv: [position[0], position[1] + position[2]],
                    uv1: [0.; 2],
                    color: [1.; 4],
                };
                if slot != inside
                    && let Some((f, w)) = self.sample(position)
                {
                    let sample = |read: fn(&MeshVertex) -> [f32; 2]| {
                        std::array::from_fn(|k| {
                            (0..3).map(|i| read(&f.vertices[i])[k] * w[i]).sum()
                        })
                    };
                    vertex.uv = sample(|p| p.uv);
                    vertex.uv1 = sample(|p| p.uv1);
                    vertex.color = std::array::from_fn(|k| {
                        (0..3).map(|i| f.vertices[i].color[k] * w[i]).sum()
                    });
                }
                vertex
            })
            .collect();
        Face { vertices, slot }
    }
}
impl Assembly {
    pub fn capture(object: &SceneObject, options: Decompose) -> Result<Self, String> {
        check(
            (1..=128).contains(&options.max_parts)
                && (8..=128).contains(&options.resolution)
                && (0.00001..=0.25).contains(&options.concavity)
                && (0.0..=0.5).contains(&options.volume_error)
                && options.interior.iter().all(|v| finite(*v) && *v >= 0.),
            "Invalid destruction bake options",
        )?;
        let mut materials = vec![crate::terrain::surface_material(None, true)];
        let mut ids = BTreeMap::new();
        let mut source = vec![];
        for (t, mat) in object.surface_triangles() {
            check(source.len() < 16384, "Decompose large meshes by section")?;
            let slot = if let Some(m) = mat {
                *ids.entry(std::ptr::from_ref(m)).or_insert_with(|| {
                    materials.push(m.clone());
                    materials.len() - 1
                })
            } else {
                0
            };
            source.push(Face {
                vertices: t.to_vec(),
                slot,
            });
        }
        check(!source.is_empty(), "No source triangles")?;
        let mut out = Self {
            solids: vec![],
            original_volume: 0.,
            volume: 0.,
            approximate: false,
        };
        let mut inside = crate::terrain::surface_material(None, false);
        inside.base_color = options.interior;
        let inner = materials.len();
        materials.push(inside);
        for shell in shells(source)? {
            let original = shell.volume();
            check(original > 1e-12, "Zero-volume decomposition input")?;
            out.original_volume += original;
            let mut remaining = options.max_parts as usize - out.solids.len();
            check(remaining > 0, "Too many disconnected components")?;
            let mut faces = shell.faces.clone();
            let mut components = vec![];
            if validate(&mut faces).is_ok() {
                components.push(faces);
            } else {
                let hulls = if let Some(parts) = shell.aligned_boxes(remaining) {
                    parts
                } else {
                    out.approximate = true;
                    PhysicsShape3D::decompose_surface(
                        &shell.points,
                        &shell.indices,
                        options.resolution,
                        remaining as u32,
                        options.concavity,
                    )?
                };
                check(
                    hulls
                        .iter()
                        .map(Vec::len)
                        .sum::<usize>()
                        .saturating_mul(shell.faces.len())
                        <= 64_000_000,
                    "Material projection budget exceeded",
                )?;
                for hull in hulls {
                    components.push(hull.into_iter().map(|t| shell.remap(t, inner)).collect());
                }
            }
            let mut sum = 0.;
            for mut faces in components {
                check(
                    remaining > 0 && faces.len() <= 16384,
                    "Convex part outside fracture budget",
                )?;
                remaining -= 1;
                let epsilon = validate(&mut faces)?;
                if shell.faces.len() != faces.len() || out.approximate {
                    for face in &mut faces {
                        let [a, b, c] = face.triangle();
                        let n = unit(cross(sub(b, a), sub(c, a)));
                        for vertex in &mut face.vertices {
                            vertex.normal = n;
                        }
                    }
                }
                let (center, volume) = mass(&faces)?;
                sum += volume;
                out.solids.push(Solid {
                    faces,
                    epsilon,
                    center,
                    volume,
                    color: object.color,
                    materials: materials.clone(),
                });
            }
            check(
                (sum - original).abs() / original <= options.volume_error.max(1e-5),
                "Decomposition exceeded volume tolerance. Increase resolution or component count.",
            )?;
            out.volume += sum;
        }
        Ok(out)
    }
    pub fn fracture(&self, count: usize, seed: u32, tint: V4) -> Result<Vec<Shard>, String> {
        check(
            !self.solids.is_empty() && count >= self.solids.len() && count <= 256,
            "Choose one or more pieces per hull, up to 256",
        )?;
        let mut quotas = vec![1u32; self.solids.len()];
        for _ in self.solids.len()..count {
            let (i, _) = self
                .solids
                .iter()
                .enumerate()
                .filter(|(i, _)| quotas[*i] < 64)
                .max_by(|(i, a), (j, b)| {
                    (a.volume / f64::from(quotas[*i]))
                        .total_cmp(&(b.volume / f64::from(quotas[*j])))
                })
                .ok_or("A convex hull supports at most 64 fracture sites")?;
            quotas[i] += 1;
        }
        let mut out = vec![];
        for (i, (part, n)) in self.solids.iter().zip(quotas).enumerate() {
            out.extend(part.break_at(
                n,
                seed.wrapping_add((i as u32).wrapping_mul(7919)),
                part.center,
                0.,
                tint,
            )?);
        }
        Ok(out)
    }
}
