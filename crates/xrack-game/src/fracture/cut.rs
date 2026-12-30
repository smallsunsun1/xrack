use super::*;

#[derive(Clone, Debug)]
pub(super) struct Face {
    pub vertices: Vec<MeshVertex>,
    pub slot: usize,
}
impl Face {
    pub fn triangle(&self) -> [V3; 3] {
        std::array::from_fn(|i| self.vertices[i].position)
    }
    fn normal(&self) -> V3 {
        let [a, b, c] = self.triangle();
        unit(cross(sub(b, a), sub(c, a)))
    }
    pub fn signed_distance(&self, p: V3) -> f32 {
        dot(self.normal(), sub(p, self.vertices[0].position))
    }
}

fn average(faces: &[Face]) -> Result<V3, String> {
    let mut sum = [0f64; 3];
    let mut count = 0u32;
    for v in faces.iter().flat_map(|f| &f.vertices) {
        check(
            v.position
                .into_iter()
                .chain(v.uv)
                .chain(v.uv1)
                .chain(v.normal)
                .chain(v.color)
                .all(finite),
            "Non-finite surface sample",
        )?;
        for (i, p) in v.position.into_iter().enumerate() {
            sum[i] += f64::from(p);
        }
        count += 1;
    }
    check(
        count >= 4,
        "A fracture source must enclose a nonzero volume",
    )?;
    Ok(sum.map(|v| (v / f64::from(count)) as f32))
}
fn key(p: V3, origin: V3, eps: f32) -> [i32; 3] {
    sub(p, origin).map(|v| (v / eps).round() as i32)
}
pub(super) fn validate(faces: &mut [Face]) -> Result<f32, String> {
    let center = average(faces)?;
    let mut points = BTreeMap::new();
    let mut sides = BTreeMap::new();
    let radius = faces
        .iter()
        .flat_map(|f| &f.vertices)
        .flat_map(|v| sub(v.position, center))
        .map(f32::abs)
        .fold(0., f32::max);
    check(radius > 0.0001, "Fracture source too small")?;
    let eps = (radius * 1e-5).max(1e-7);
    for face in faces.iter_mut() {
        let side = face.signed_distance(center);
        check(side.abs() > eps, "Degenerate or planar fracture source")?;
        if side > 0. {
            face.vertices.swap(1, 2);
        }
        let ids = face.triangle().map(|p| {
            let id = key(p, center, eps);
            points.insert(id, p);
            id
        });
        for i in 0..3 {
            let (a, b) = (ids[i], ids[(i + 1) % 3]);
            check(a != b, "Collapsed source edge")?;
            let (count, balance) = sides.entry((a.min(b), a.max(b))).or_insert((0, 0));
            *count += 1;
            *balance += if a < b { 1 } else { -1 };
        }
    }
    check(
        sides.values().all(|&(n, b)| n == 2 && b == 0),
        "3D fracture requires a closed manifold",
    )?;
    for face in faces {
        let normal = face.normal();
        let a = face.vertices[0].position;
        check(
            points.values().all(|&p| dot(normal, sub(p, a)) <= eps * 2.),
            "3D fracture requires a convex source or a pre-decomposed part",
        )?;
    }
    Ok(eps)
}
pub(super) fn mass(faces: &[Face]) -> Result<(V3, f64), String> {
    let origin = average(faces)?;
    let mut total = 0f64;
    let mut moment = [0f64; 3];
    for face in faces {
        let a = sub(face.vertices[0].position, origin);
        for pair in face.vertices[1..].windows(2) {
            let b = sub(pair[0].position, origin);
            let c = sub(pair[1].position, origin);
            let volume = triangle_volume(a, b, c);
            total += volume;
            for k in 0..3 {
                moment[k] += (a[k] as f64 + b[k] as f64 + c[k] as f64) * 0.25 * volume;
            }
        }
    }
    check(
        total > 1e-15 && total.is_finite(),
        "Degenerate or inverted fracture volume",
    )?;
    Ok((add(origin, moment.map(|v| (v / total) as f32)), total))
}

fn interpolate<const N: usize>(a: [f32; N], b: [f32; N], t: f32) -> [f32; N] {
    std::array::from_fn(|k| a[k] + t * (b[k] - a[k]))
}
fn edge(a: MeshVertex, b: MeshVertex, t: f32) -> MeshVertex {
    MeshVertex {
        position: interpolate(a.position, b.position, t),
        normal: unit(interpolate(a.normal, b.normal, t)),
        uv: interpolate(a.uv, b.uv, t),
        uv1: interpolate(a.uv1, b.uv1, t),
        color: interpolate(a.color, b.color, t),
    }
}
fn near(a: V3, b: V3, eps: f32) -> bool {
    let d = sub(a, b);
    dot(d, d) <= eps * eps
}

pub(super) fn cut(
    faces: &mut Vec<Face>,
    normal: V3,
    origin: V3,
    eps: f32,
    slot: usize,
    texel_scale: f32,
) -> Result<(), String> {
    let distance = |p| dot(sub(p, origin), normal);
    if faces
        .iter()
        .flat_map(|f| &f.vertices)
        .all(|p| distance(p.position) <= eps)
    {
        return Ok(());
    }
    let mut rim = Vec::new();
    let mut keep = Vec::new();
    for face in faces.drain(..) {
        let mut a = *face.vertices.last().ok_or("Empty solid face")?;
        let mut da = distance(a.position);
        let mut corners: Vec<MeshVertex> = Vec::new();
        let mut push = |v: MeshVertex, on_plane: bool| {
            if on_plane && !rim.iter().any(|&p| near(p, v.position, eps)) {
                rim.push(v.position);
            }
            if corners
                .last()
                .is_none_or(|last| !near(last.position, v.position, eps))
            {
                corners.push(v);
            }
        };
        for b in face.vertices {
            let db = distance(b.position);
            if da < -eps && db > eps || da > eps && db < -eps {
                push(edge(a, b, da / (da - db)), true);
            }
            if db <= eps {
                push(b, db.abs() <= eps);
            }
            a = b;
            da = db;
        }
        if corners.len() > 2
            && near(
                corners[0].position,
                corners[corners.len() - 1].position,
                eps,
            )
        {
            corners.pop();
        }
        if corners.len() >= 3 {
            keep.push(Face {
                vertices: corners,
                slot: face.slot,
            });
        }
    }
    check(rim.len() >= 3, "Unsealed fracture rim")?;
    let center = add(
        origin,
        scale(
            rim.iter().fold([0.; 3], |sum, &p| add(sum, sub(p, origin))),
            1. / rim.len() as f32,
        ),
    );
    let tangent = unit(cross(
        normal,
        if normal[0].abs() < 0.8 {
            [1., 0., 0.]
        } else {
            [0., 1., 0.]
        },
    ));
    let bitangent = cross(normal, tangent);
    let angle = |p| {
        let v = sub(p, center);
        dot(v, bitangent).atan2(dot(v, tangent))
    };
    rim.sort_by(|&a, &b| angle(a).total_cmp(&angle(b)));
    let vertices = rim
        .into_iter()
        .map(|position| {
            let q = scale(sub(position, origin), texel_scale);
            MeshVertex {
                position,
                normal,
                uv: [dot(q, tangent), dot(q, bitangent)],
                uv1: [0.; 2],
                color: [1.; 4],
            }
        })
        .collect();
    keep.push(Face { vertices, slot });
    *faces = keep;
    Ok(())
}
pub(super) fn mesh(
    faces: Vec<Face>,
    center: V3,
    materials: std::sync::Arc<[MeshMaterial]>,
    eps: f32,
) -> Result<(Mesh3D, usize, Vec<V3>), String> {
    let mut sections: BTreeMap<usize, Vec<MeshVertex>> = BTreeMap::new();
    let mut hull = BTreeMap::new();
    for mut face in faces {
        for v in &mut face.vertices {
            hull.insert(key(v.position, center, eps), sub(v.position, center));
            v.position = sub(v.position, center);
        }
        let vertices = sections.entry(face.slot).or_default();
        if face.vertices.len() == 3 {
            vertices.extend(face.vertices);
            continue;
        }
        // A cap may contain collinear boundary vertices where it crossed an
        // exterior triangle seam. Fan from the face center to keep every
        // perimeter edge paired, including during subsequent fractures.
        let mut middle = face.vertices[0];
        for (i, &next) in face.vertices.iter().enumerate().skip(1) {
            middle = edge(middle, next, 1. / (i + 1) as f32);
        }
        for i in 0..face.vertices.len() {
            let b = face.vertices[i];
            let c = face.vertices[(i + 1) % face.vertices.len()];
            let n = cross(
                sub(b.position, middle.position),
                sub(c.position, middle.position),
            );
            check(dot(n, n) > eps.powi(4), "Degenerate cut triangle")?;
            vertices.extend([middle, b, c]);
        }
    }
    let interior = sections.get(&(materials.len() - 1)).map_or(0, Vec::len);
    let mut vertices = Vec::new();
    let mut parts = Vec::new();
    for (slot, data) in sections {
        if data.is_empty() {
            continue;
        }
        let start = vertices.len();
        vertices.extend(data);
        parts.push(MeshPart {
            vertices: start..vertices.len(),
            material: slot,
            lighting: Default::default(),
            topology: MeshTopology::Triangles,
            volume_inverse: None,
        });
    }
    let mesh =
        Mesh3D::imported_shared(vertices, Vec::new(), parts, materials).map_err(str::to_owned)?;
    Ok((mesh, interior, hull.into_values().collect()))
}
