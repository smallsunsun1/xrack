//! Infer the load-bearing area from overlapping cut faces, then retain the
//! original rigid pieces and release only the joints that actually fail.
use super::*;

fn triangle_area(poly: &[V3], n: V3) -> f32 {
    if poly.len() < 3 {
        return 0.;
    }
    poly[1..]
        .windows(2)
        .map(|p| dot(cross(sub(p[0], poly[0]), sub(p[1], poly[0])), n).abs() * 0.5)
        .sum()
}
fn contact_patch(a: [V3; 3], b: [V3; 3], eps: f32) -> Option<(f32, V3)> {
    let normal = |p: [V3; 3]| unit(cross(sub(p[1], p[0]), sub(p[2], p[0])));
    let n = normal(b);
    if dot(n, normal(a)) > -0.9999 || a.iter().any(|p| dot(n, sub(*p, b[0])).abs() > eps) {
        return None;
    }
    let mut poly = a.to_vec();
    for k in 0..3 {
        let p = b[k];
        let inward = cross(n, sub(b[(k + 1) % 3], p));
        let side = |v| dot(inward, sub(v, p));
        let mut out = vec![];
        for i in 0..poly.len() {
            let u = poly[i];
            let v = poly[(i + 1) % poly.len()];
            let su = side(u);
            let sv = side(v);
            if su >= 0. {
                out.push(u);
            }
            if (su >= 0.) != (sv >= 0.) {
                out.push(add(u, scale(sub(v, u), su / (su - sv))));
            }
        }
        poly = out;
        if poly.len() < 3 {
            return None;
        }
    }
    let area = triangle_area(&poly, n);
    if area <= eps * eps {
        return None;
    }
    let center = scale(
        poly.iter().copied().fold([0.; 3], add),
        1. / poly.len() as f32,
    );
    Some((area, center))
}

#[derive(Clone, Debug)]
pub struct Collection {
    pub fragments: Vec<Shard>,
    pub structure: Structure,
    pub density: f32,
}
impl Collection {
    /// A partition label groups lower-level cuts. Contact between two
    /// distinct partitions breaks before internal bonds on a broad impact.
    pub fn weld(
        fragments: Vec<Shard>,
        partitions: &[u32],
        density: f32,
        material: JointMaterial,
        anchor: impl Fn(&Shard) -> bool,
    ) -> Result<Self, String> {
        check(
            (1..=256).contains(&fragments.len())
                && partitions.len() == fragments.len()
                && (0.01..=1e6).contains(&density),
            "Invalid fracture cluster",
        )?;
        let nodes = fragments
            .iter()
            .map(|f| Member {
                center: f.center,
                mass: f.volume as f32 * density,
                anchored: anchor(f),
            })
            .collect();
        let mut bounds = vec![];
        let mut geometry = vec![];
        let mut extent = 0f32;
        for f in &fragments {
            let mut lo = [f32::INFINITY; 3];
            let mut hi = [f32::NEG_INFINITY; 3];
            let v = f
                .mesh
                .vertices()
                .iter()
                .map(|p| {
                    let point = add(f.center, p.position);
                    for k in 0..3 {
                        lo[k] = lo[k].min(point[k]);
                        hi[k] = hi[k].max(point[k]);
                    }
                    point
                })
                .collect::<Vec<_>>();
            check(
                !v.is_empty() && v.len() % 3 == 0,
                "Expected triangle fragments",
            )?;
            extent = extent.max(sub(hi, lo).into_iter().fold(0., f32::max));
            bounds.push((lo, hi));
            geometry.push(v);
        }
        let eps = (extent * 2e-5).max(1e-6);
        let mut pairs = 0usize;
        let mut bonds = vec![];
        for i in 0..fragments.len() {
            for j in i + 1..fragments.len() {
                let (a, b) = bounds[i];
                let (c, d) = bounds[j];
                if (0..3).any(|k| b[k] + eps < c[k] || d[k] + eps < a[k]) {
                    continue;
                }
                let left = geometry[i].as_chunks::<3>().0;
                let right = geometry[j].as_chunks::<3>().0;
                pairs = pairs.saturating_add(left.len().saturating_mul(right.len()));
                check(
                    pairs <= 48_000_000,
                    "Partition the fracture graph into smaller weld groups",
                )?;
                let mut area = 0.;
                let mut sum = [0.; 3];
                for &first in left {
                    for &second in right {
                        if let Some((patch, p)) = contact_patch(first, second, eps) {
                            sum = add(sum, scale(p, patch));
                            area += patch;
                        }
                    }
                }
                if area > eps * eps * 4. && area >= 1e-8 {
                    let mut bond = Bond::between([i, j], area, scale(sum, 1. / area), material);
                    bond.tier = u8::from(partitions[i] == partitions[j]);
                    bonds.push(bond);
                }
            }
        }
        Ok(Self {
            fragments,
            structure: Structure::new(nodes, bonds)?,
            density,
        })
    }
    pub fn attach(&self, world: &PhysicsWorld3D, settings: Settings) -> Result<Breakable, String> {
        let fixed = Settings {
            spin: 0.,
            velocity: [0.; 3],
            radial_speed: 0.,
            density: self.density,
            ..settings
        };
        let pieces = BodySet::attach(world, self.fragments.clone(), fixed)?;
        let ids = pieces.handles();
        for (i, n) in self.structure.members().iter().enumerate() {
            if n.anchored {
                check(
                    world.set_axis_locks(ids[i], 7, 7),
                    "Cannot constrain support",
                )?;
            }
        }
        let mut joints = vec![];
        for (i, link) in self.structure.bonds().iter().enumerate() {
            if self.structure.fatigue()[i] >= 1. {
                joints.push(0);
                continue;
            }
            let [a, b] = link.ends;
            let handle = world.add_fixed_joint(ids[a], ids[b], point(link.center));
            check(handle > 0, "Failed to weld fragments")?;
            let energy = f64::from(link.area * link.material.toughness);
            let mass = f64::from(
                self.structure.members()[a]
                    .mass
                    .min(self.structure.members()[b].mass),
            );
            let threshold = (2. * energy * mass).sqrt();
            check(
                world.set_joint_break_impulse(
                    handle,
                    threshold,
                    threshold * link.area.sqrt() as f64,
                ),
                "Invalid breaking impulse",
            )?;
            joints.push(handle);
        }
        Ok(Breakable {
            world: world.clone(),
            pieces,
            structure: self.structure.clone(),
            joints,
        })
    }
}
pub struct Breakable {
    world: PhysicsWorld3D,
    pieces: BodySet,
    structure: Structure,
    joints: Vec<i64>,
}
impl Breakable {
    pub fn parts(&self) -> &BodySet {
        &self.pieces
    }
    pub fn state(&self) -> &Structure {
        &self.structure
    }
    fn release(&mut self, changes: &Collapse) {
        for &i in &changes.broken {
            let joint = std::mem::take(&mut self.joints[i]);
            if joint != 0 {
                self.world.remove_joint(joint);
            }
        }
    }
    pub fn remove_support(&mut self, i: usize, g: f32) -> Result<Collapse, String> {
        check(finite(g) && g >= 0., "Invalid gravity")?;
        let id = *self.pieces.handles().get(i).ok_or("Unknown support")?;
        check(
            self.structure.members()[i].anchored && self.world.set_axis_locks(id, 0, 0),
            "Member is not a live support",
        )?;
        self.structure.anchor(i, false)?;
        let report = self.structure.load(g)?;
        self.release(&report);
        Ok(report)
    }
    pub fn strike(
        &mut self,
        center: V3,
        radius: f32,
        energy: f32,
        g: f32,
    ) -> Result<Collapse, String> {
        check(!self.pieces.handles().is_empty(), "Structure has expired")?;
        let report = self.structure.strike(center, radius, energy, g)?;
        self.release(&report);
        // Sharing a single residual budget prevents an impact from delivering
        // its full energy once per cluster. Welded neighbors get one velocity.
        let members = self.structure.members();
        let detached: f64 = report
            .fallen
            .iter()
            .flatten()
            .map(|&i| f64::from(members[i].mass))
            .sum();
        if detached > 0. && report.remaining_energy > 0. {
            let speed = (2. * f64::from(report.remaining_energy) / detached).sqrt();
            for group in &report.fallen {
                let mut direction = [0.; 3];
                for &i in group {
                    direction = add(
                        direction,
                        scale(sub(members[i].center, center), members[i].mass),
                    );
                }
                let axis = unit(direction);
                for &i in group {
                    let impulse = speed * f64::from(members[i].mass);
                    let [x, y, z] = axis.map(|v| f64::from(v) * impulse);
                    self.world
                        .apply_impulse(self.pieces.handles()[i], Vector3D::new(x, y, z));
                }
            }
        }
        Ok(report)
    }
    /// Poll on the fixed physics clock. Solver fractures then redistribute
    /// gravity before the next world step. Do not step the host world here.
    pub fn collect(
        &mut self,
        dt: f32,
        threshold: f32,
        g: f32,
    ) -> Result<(Collapse, Vec<Contact>), String> {
        let failed = self
            .joints
            .iter()
            .enumerate()
            .filter_map(|(i, &j)| (j != 0 && self.world.joint_broken(j)).then_some(i))
            .collect::<Vec<_>>();
        let changes = self.structure.break_bonds(&failed, g)?;
        self.release(&changes);
        let hits = self.pieces.collect(dt, threshold)?;
        Ok((changes, hits))
    }
}
impl Drop for Breakable {
    fn drop(&mut self) {
        for &id in &self.joints {
            if id != 0 {
                self.world.remove_joint(id);
            }
        }
    }
}
