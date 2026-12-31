//! Deterministic Voronoi fracture of textured triangle meshes. A fragment
//! keeps its source UVs and all convex parts of the clipped triangles.
use super::*;
use crate::vfx;
use xrack_runtime::{PhysicsCollider3D, PhysicsWorld3D, Point3D, Transform3D, Vector3D};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Burst {
    pub pieces: u32,
    pub seed: u32,
    pub origin: Point,
    pub inherited: Point,
    pub speed: f32,
    pub spin: f32,
    /// Bias random sites toward the impact.
    pub focus: f32,
}
impl Default for Burst {
    fn default() -> Self {
        Self {
            pieces: 12,
            seed: 1,
            origin: [0.; 2],
            inherited: [0.; 2],
            speed: 120.,
            spin: 6.,
            focus: 0.,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Shard {
    pub mesh: Mesh,
    pub area: f32,
    pub center: Point,
    pub velocity: Point,
    pub spin: f32,
    parts: Vec<std::ops::Range<usize>>,
}
#[derive(Clone, Copy)]
struct V {
    p: Point,
    uv: Point,
}
fn clip(source: &[V], plane: Point, normal: Point, out: &mut Vec<V>) {
    out.clear();
    let Some(&mut_start) = source.last() else {
        return;
    };
    let mut a = mut_start;
    let mut before = dot(sub(a.p, plane), normal);
    for &b in source {
        let after = dot(sub(b.p, plane), normal);
        if (before < 0. && after > 0.) || (before > 0. && after < 0.) {
            let t = before / (before - after);
            out.push(V {
                p: lerp(a.p, b.p, t),
                uv: lerp(a.uv, b.uv, t),
            });
        }
        if after <= 0. {
            out.push(b);
        }
        a = b;
        before = after;
    }
}
#[derive(Default)]
struct Group {
    mesh: Mesh,
    parts: Vec<std::ops::Range<usize>>,
    area: f64,
    moment: [f64; 2],
}
impl Group {
    fn insert(&mut self, polygon: &[V]) {
        if polygon.len() < 3 {
            return;
        }
        let a = polygon[0].p;
        let base = self.mesh.points.len();
        let old = self.area;
        for i in 1..polygon.len() - 1 {
            let (b, c) = (polygon[i].p, polygon[i + 1].p);
            let area = 0.5 * f64::from(cross(sub(b, a), sub(c, a))).abs();
            if area <= 1e-10 {
                continue;
            }
            self.area += area;
            for k in 0..2 {
                self.moment[k] += area * (f64::from(a[k]) + f64::from(b[k]) + f64::from(c[k])) / 3.;
            }
            self.mesh
                .indices
                .extend([base as u32, (base + i) as u32, (base + i + 1) as u32]);
        }
        if old == self.area {
            return;
        }
        for v in polygon {
            self.mesh.points.push(v.p);
            self.mesh.uv.push(v.uv);
        }
        self.parts.push(base..self.mesh.points.len());
    }
    fn finish(mut self, b: &Burst, id: u32) -> Result<Shard> {
        let center = self.moment.map(|n| (n / self.area) as f32);
        for p in &mut self.mesh.points {
            *p = sub(*p, center);
        }
        self.mesh.validate()?;
        let [x, y, z, t] = vfx::random(b.seed.wrapping_add(id).wrapping_add(0x1465368b));
        let radial = sub(center, b.origin);
        let direction = if len(radial) > 1e-6 {
            norm(radial)
        } else {
            norm([x - 0.5, y - 0.5])
        };
        let velocity = add(b.inherited, mul(direction, Burst::radial_speed(b.speed, z)));
        Ok(Shard {
            mesh: self.mesh,
            area: self.area as f32,
            center,
            velocity,
            spin: (2. * t - 1.) * b.spin,
            parts: self.parts,
        })
    }
}

impl Burst {
    pub(crate) fn radial_speed(speed: f32, sample: f32) -> f32 {
        speed * (0.65 + 0.7 * sample)
    }
    /// Sample triangles by area. Empty space between disconnected islands
    /// never receives a random site.
    pub fn split(&self, mesh: &Mesh, world: Transform) -> Result<Vec<Shard>> {
        mesh.validate()?;
        require(
            (1..=128).contains(&self.pieces)
                && valid(self.origin)
                && valid(self.inherited)
                && world.valid()
                && (0.0..=1.).contains(&self.focus)
                && (0.0..=1e6).contains(&self.speed)
                && self.spin.abs() <= 1000.
                && (mesh.indices.len() / 3).saturating_mul((self.pieces * self.pieces) as usize)
                    <= 24_000_000,
            "Invalid fracture or excessive work",
        )?;
        let mut triangles = Vec::new();
        let mut cumulative = Vec::new();
        let mut total = 0f64;
        for &ids in mesh.indices.as_chunks::<3>().0 {
            let tri = ids.map(|i| V {
                p: world.map(mesh.points[i as usize]),
                uv: mesh.uv[i as usize],
            });
            let [a, b, c] = tri.map(|v| v.p);
            require(
                [a, b, c].into_iter().all(valid),
                "Invalid fracture coordinates",
            )?;
            let area = cross(sub(b, a), sub(c, a)).abs();
            if area <= 1e-9 {
                continue;
            }
            total += f64::from(area) * 0.5;
            cumulative.push(total);
            triangles.push(tri);
        }
        require(!triangles.is_empty(), "Cannot fracture a mesh without area")?;
        let mut sites = Vec::new();
        for n in 0..self.pieces {
            let [t, u, v, f] = vfx::random(vfx::scramble(self.seed.wrapping_add(n)));
            let index = cumulative.partition_point(|&x| x <= f64::from(t) * total);
            let [a, b, c] = triangles[index.min(triangles.len() - 1)].map(|v| v.p);
            let p = lerp(a, lerp(b, c, v), u.sqrt());
            let p = lerp(p, self.origin, self.focus * f);
            if sites.iter().all(|&v| len(sub(p, v)) > 1e-6) {
                sites.push(p);
            }
        }
        let mut out = Vec::new();
        let (mut polygon, mut temp) = (Vec::new(), Vec::new());
        let mut vertices = 0;
        for (n, &site) in sites.iter().enumerate() {
            let mut group = Group::default();
            for tri in &triangles {
                polygon.clear();
                polygon.extend(tri);
                for (i, &other) in sites.iter().enumerate() {
                    if i == n {
                        continue;
                    }
                    clip(
                        &polygon,
                        lerp(site, other, 0.5),
                        sub(other, site),
                        &mut temp,
                    );
                    std::mem::swap(&mut polygon, &mut temp);
                    if polygon.len() < 3 {
                        break;
                    }
                }
                vertices += polygon.len();
                require(vertices <= 1_048_576, "Fragment mesh budget exceeded")?;
                group.insert(&polygon);
            }
            if group.area > 0. {
                out.push(group.finish(self, n as u32)?);
            }
        }
        require(!out.is_empty(), "Fracture produced no pieces")?;
        Ok(out)
    }
}
impl Shard {
    /// Integrate the second moments about the shard centroid. Only rotation
    /// about Z is free. Decomposing a thin 3D hull into principal axes can
    /// round that polar moment differently on native and WebAssembly.
    fn planar_inertia(&self, scale: f32, depth: f32, mass: f32) -> Result<Vector3D> {
        let mut total = 0.0;
        let mut moment = [0.0; 2];
        for indices in self.mesh.indices.as_chunks::<3>().0 {
            let vertex = |i: usize| self.mesh.points[indices[i] as usize].map(f64::from);
            let (a, b, c) = (vertex(0), vertex(1), vertex(2));
            let twice_area = ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs();
            total += twice_area;
            for i in 0..2 {
                let (u, v, w) = (a[i], b[i], c[i]);
                // Mean squared coordinate on a triangle, weighted by area.
                moment[i] += twice_area * (u * u + v * v + w * w + u * v + v * w + w * u);
            }
        }
        require(total > 0.0 && total.is_finite(), "Invalid fragment area")?;
        let factor = f64::from(mass) * f64::from(scale).powi(2);
        let [x, y] = moment.map(|n| n * factor / (6.0 * total));
        let z = factor * f64::from(depth).powi(2) / 12.;
        Ok(Vector3D::new(y + z, x + z, x + y))
    }
    /// Convex triangle slices remain independent parts of a single compound
    /// collider. Thin decorative slivers have no collision mass.
    pub fn collider(&self, scale: f32, depth: f32) -> Result<PhysicsCollider3D> {
        let mut parts = Vec::new();
        for face in &self.parts {
            let points = self
                .mesh
                .points
                .get(face.clone())
                .ok_or("Invalid fragment polygon")?;
            if points.len() < 3 {
                continue;
            }
            let a = points[0];
            let area = points[1..]
                .windows(2)
                .map(|v| cross(sub(v[0], a), sub(v[1], a)).abs())
                .sum::<f32>();
            if area < 1e-7 * self.area {
                continue;
            }
            parts.push(contacts::prism(points, scale, 0.5 * depth * scale)?);
        }
        require(!parts.is_empty(), "Fragment has no solid faces")?;
        Ok(PhysicsCollider3D::from_shapes(parts))
    }
}
impl Shatter {
    pub fn split(&self, burst: &Burst) -> Result<Vec<Shard>> {
        let mut mesh = Mesh::default();
        for path in &self.shapes {
            let tri = triangulate(path)?;
            let base = mesh.points.len() as u32;
            mesh.points.extend(tri.points);
            mesh.uv.extend(tri.uv);
            mesh.indices.extend(tri.indices.iter().map(|i| base + i));
        }
        burst.split(&mesh, Transform::default())
    }
    pub fn effect(
        &self,
        program: &vfx::Compiled,
        signal: &vfx::Signal,
        velocity: Point,
    ) -> Result<vfx::Event> {
        let [x, y] = self.position;
        let n = norm(velocity);
        let event = vfx::Event::external(program, signal, [x, y, 0.])?.with_motion(
            [velocity[0], velocity[1], 0.],
            [n[0], n[1], 0.],
            len(velocity),
        );
        require(event.valid(program), "Invalid tile effect")?;
        Ok(event)
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DebrisSettings {
    pub meters_per_unit: f32,
    pub depth: f32,
    pub mass_per_square_meter: f32,
    pub friction: f32,
    pub bounce: f32,
    pub damping: f32,
    pub layer: u32,
    pub mask: u32,
    pub ttl: f32,
}
impl Default for DebrisSettings {
    fn default() -> Self {
        Self {
            meters_per_unit: 0.01,
            depth: 4.,
            mass_per_square_meter: 12.,
            friction: 0.55,
            bounce: 0.25,
            damping: 0.2,
            layer: 1,
            mask: u32::MAX,
            ttl: 5.,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Impact {
    pub piece: u64,
    pub other: i64,
    pub position: Point,
    pub velocity: Point,
    pub normal: Point,
    pub impulse: f32,
}
impl Impact {
    pub fn effect(&self, program: &vfx::Compiled, signal: &vfx::Signal) -> Result<vfx::Event> {
        let [x, y] = self.position;
        let [vx, vy] = self.velocity;
        let [a, b] = self.normal;
        let event = vfx::Event::external(program, signal, [x, y, 0.])?.with_motion(
            [vx, vy, 0.],
            [a, b, 0.],
            self.impulse,
        );
        require(event.valid(program), "Invalid rigid body feedback")?;
        Ok(event)
    }
}

/// Owns only the new bodies. The host advances the shared solver exactly once;
/// detach at expiry or on drop without releasing other game objects.
pub struct Debris {
    world: PhysicsWorld3D,
    settings: DebrisSettings,
    handles: Vec<i64>,
    draws: Vec<Draw>,
    age: f32,
}
impl Debris {
    pub fn attach(
        world: &PhysicsWorld3D,
        parts: Vec<Shard>,
        settings: DebrisSettings,
        first: u64,
        material: Material,
    ) -> Result<Self> {
        let s = settings;
        require(
            !parts.is_empty()
                && parts.len() <= 128
                && (1e-5..=1e3).contains(&s.meters_per_unit)
                && (0.0001..=1e5).contains(&s.depth)
                && (0.001..=1e6).contains(&s.mass_per_square_meter)
                && (0.0..=1.).contains(&s.bounce)
                && (0.0..=10.).contains(&s.friction)
                && (0.0..=1e3).contains(&s.damping)
                && (0.001..=3600.).contains(&s.ttl)
                && first.checked_add(parts.len() as u64 - 1).is_some(),
            "Invalid debris settings",
        )?;
        let mut batch = Self {
            world: world.clone(),
            settings,
            handles: vec![],
            draws: vec![],
            age: 0.,
        };
        let scale = s.meters_per_unit;
        for (i, part) in parts.into_iter().enumerate() {
            require(
                valid(part.center)
                    && valid(part.velocity)
                    && part.spin.is_finite()
                    && part.area > 0.,
                "Invalid shard",
            )?;
            part.mesh.validate()?;
            let p = mul(part.center, scale).map(f64::from);
            let v = mul(part.velocity, scale).map(f64::from);
            let mass = (part.area * scale.powi(2) * s.mass_per_square_meter).clamp(0.001, 1e5);
            let inertia = part.planar_inertia(scale, s.depth, mass)?;
            let id = world.add_body(
                Point3D::new(p[0], p[1], 0.),
                Vector3D::default(),
                part.collider(scale, s.depth)?,
                f64::from(mass),
                f64::from(s.friction),
                f64::from(s.bounce),
            );
            require(id != 0, "Cannot create fragment body")?;
            batch.handles.push(id);
            let drag = f64::from(s.damping);
            require(
                world.set_mass_properties(
                    id,
                    f64::from(mass),
                    Point3D::default(),
                    inertia,
                    Vector3D::default(),
                ) && world.set_axis_locks(id, 4, 3)
                    && world.set_collision_layers(id, s.layer, s.mask)
                    && world.set_body_ccd(id, true)
                    && world.set_damping(id, drag, drag)
                    && world.set_contact_reports(id, true, true)
                    && world.set_linear_velocity(id, Vector3D::new(v[0], v[1], 0.))
                    && world.set_angular_velocity(id, Vector3D::new(0., 0., f64::from(part.spin))),
                "Cannot configure fragment body",
            )?;
            let mut draw = Draw::new(first + i as u64, part.mesh);
            draw.transform.offset = part.center;
            draw.key.at = part.center;
            draw.material = material;
            draw.validate()?;
            batch.draws.push(draw);
        }
        Ok(batch)
    }
    pub fn draws(&self) -> &[Draw] {
        &self.draws
    }
    pub fn handles(&self) -> &[i64] {
        &self.handles
    }
    pub fn clear(&mut self) {
        for id in self.handles.drain(..) {
            self.world.remove(id);
        }
        self.draws.clear();
    }
    pub fn collect(&mut self, seconds: f32, min_impulse: f32) -> Result<Vec<Impact>> {
        require(
            seconds.is_finite() && seconds >= 0. && min_impulse.is_finite() && min_impulse >= 0.,
            "Invalid debris step",
        )?;
        self.age += seconds;
        if self.age >= self.settings.ttl {
            self.clear();
            return Ok(vec![]);
        }
        let scale = self.settings.meters_per_unit;
        let mut events = vec![];
        for (&id, draw) in self.handles.iter().zip(&mut self.draws) {
            let pos = self.world.position(id);
            let q = self.world.orientation(id);
            let axis = Transform3D::from_trs(pos, q, Vector3D::new(1., 1., 1.)).basis_x();
            let xy = mul([pos.x as f32, pos.y as f32], 1. / scale);
            draw.transform = Transform::trs(xy, axis.y.atan2(axis.x) as f32, [1.; 2]);
            draw.key.at = xy;
            let linear = self.world.velocity(id);
            for report in self.world.contacts(id) {
                if report.normal_impulse <= f64::from(min_impulse) {
                    continue;
                }
                events.push(Impact {
                    piece: draw.id,
                    other: report.body,
                    position: mul(
                        [report.position.x as f32, report.position.y as f32],
                        1. / scale,
                    ),
                    normal: [report.normal.x as f32, report.normal.y as f32],
                    velocity: mul([linear.x as f32, linear.y as f32], 1. / scale),
                    impulse: report.normal_impulse as f32,
                });
            }
        }
        Ok(events)
    }
}
impl Drop for Debris {
    fn drop(&mut self) {
        self.clear();
    }
}
