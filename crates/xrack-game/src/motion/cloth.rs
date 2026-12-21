//! Pinned fabric with structural and shear constraints. The host supplies
//! animated attachment points and collision capsules in the same space.
use super::{Fabric, Position, norm, sub, valid};
use std::io;
use xrack_runtime::{MeshAsset3D, scene3d::MeshVertex};

#[derive(Clone, Copy, Debug)]
pub struct CapsuleContact {
    pub start: Position,
    pub end: Position,
    pub radius: f64,
}
impl CapsuleContact {
    fn valid(self) -> bool {
        valid(self.start) && valid(self.end) && (0.00001..=10000.).contains(&self.radius)
    }
}
pub struct ClothPanel {
    size: [usize; 2],
    fabric: Fabric,
}
impl ClothPanel {
    /// Vertex counts, not quad counts. Pin the top row between two joints.
    pub fn new(size: [usize; 2], anchors: [Position; 2], length: f64) -> io::Result<Self> {
        let [w, h] = size;
        if !size.into_iter().all(|n| (2..=64).contains(&n))
            || !anchors.into_iter().all(valid)
            || !(0.001..=10000.).contains(&length)
        {
            return Err(io::Error::other("Invalid cloth dimensions or anchors"));
        }
        let mut points = Vec::with_capacity(w * h);
        let mut weights = Vec::with_capacity(w * h);
        let mut links = Vec::new();
        for j in 0..h {
            for i in 0..w {
                let id = j * w + i;
                let mut p = between(anchors, i as f64 / (w - 1) as f64);
                p[1] -= length * j as f64 / (h - 1) as f64;
                points.push(p);
                weights.push(if j == 0 { 0. } else { 1. });
                if i > 0 {
                    links.push([id - 1, id]);
                }
                if j > 0 {
                    links.push([id - w, id]);
                }
                if i > 0 && j > 0 {
                    links.push([id - w - 1, id]);
                    links.push([id - w, id - 1]);
                }
            }
        }
        let fabric = Fabric::new(points, weights, &links)?;
        Ok(Self { size, fabric })
    }
    pub fn points(&self) -> &[Position] {
        self.fabric.points()
    }
    /// Use fixed-size substeps for moving attachments. A failed solve leaves
    /// the previous frame and its velocity history available for rendering.
    pub fn advance(
        &mut self,
        dt: f64,
        anchors: [Position; 2],
        acceleration: Position,
        floor: f64,
        contacts: &[CapsuleContact],
    ) -> io::Result<usize> {
        if !(dt > 0. && dt <= 0.1 && floor.is_finite() && valid(acceleration))
            || !anchors.into_iter().all(valid)
            || contacts.len() > 64
            || !contacts.iter().copied().all(CapsuleContact::valid)
        {
            return Err(io::Error::other("Invalid cloth step or collider"));
        }
        let mut next = self.fabric.clone();
        let w = self.size[0];
        let substeps = (dt * 120.).ceil() as usize;
        let mut hits = 0;
        for k in 1..=substeps {
            for i in 0..w {
                let goal = between(anchors, i as f64 / (w - 1) as f64);
                let point = between([self.fabric.points[i], goal], k as f64 / substeps as f64);
                if !next.anchor(i, point) {
                    return Err(io::Error::other("Invalid cloth pin"));
                }
            }
            if !next.step(dt / substeps as f64, acceleration, 5, floor) {
                return Err(io::Error::other("Invalid cloth integration"));
            }
            for c in contacts {
                hits += next
                    .collide_capsule(c.start, c.end, c.radius)
                    .ok_or_else(|| io::Error::other("Invalid capsule"))?;
            }
            for p in next.points.iter_mut().skip(w) {
                p[1] = p[1].max(floor);
            }
        }
        if !next
            .points
            .iter()
            .chain(&next.previous)
            .flatten()
            .all(|p| p.is_finite() && p.abs() < 1e10)
        {
            return Err(io::Error::other("Nonfinite cloth result"));
        }
        self.fabric = next;
        Ok(hits)
    }
    /// Expand the small grid to the standard Scene3D triangle stream.
    pub fn mesh(&self, tint: [f32; 3]) -> io::Result<MeshAsset3D> {
        let [w, h] = self.size;
        let mut vertices = Vec::with_capacity(6 * (w - 1) * (h - 1));
        for y in 1..h {
            for x in 1..w {
                let i = y * w + x;
                for face in [[i - w - 1, i - 1, i - w], [i - w, i - 1, i]] {
                    let [a, b, c] = face.map(|n| self.fabric.points[n]);
                    let [x, y, z] = sub(b, a);
                    let [u, v, wz] = sub(c, a);
                    let n = [y * wz - z * v, z * u - x * wz, x * v - y * u];
                    let len = norm(n);
                    if len < 1e-12 {
                        continue;
                    }
                    for id in face {
                        vertices.push(MeshVertex {
                            position: self.fabric.points[id].map(|v| v as f32),
                            normal: n.map(|v| (v / len) as f32),
                            uv: [
                                (id % w) as f32 / (w - 1) as f32,
                                (id / w) as f32 / (h - 1) as f32,
                            ],
                            uv1: [0.; 2],
                            color: [tint[0], tint[1], tint[2], 1.],
                        });
                    }
                }
            }
        }
        if vertices.is_empty() {
            return Err(io::Error::other("Collapsed cloth panel"));
        }
        crate::terrain::surface_mesh(vertices, None)
    }
}
fn between([a, b]: [Position; 2], t: f64) -> Position {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

#[test]
fn animated_cloth_pins_capsule_contacts_and_invalid_rollback() -> io::Result<()> {
    let ends = [[-0.5, 1., 0.], [0.5, 1., 0.]];
    let mut panel = ClothPanel::new([7, 9], ends, 0.9)?;
    let body = CapsuleContact {
        start: [0., 0.2, -0.09],
        end: [0., 0.7, -0.09],
        radius: 0.17,
    };
    let mut hits = 0;
    for _ in 0..30 {
        hits += panel.advance(0.02, ends, [0., -9.81, 1.], -1., &[body])?;
    }
    assert!(hits > 0);
    assert_eq!(panel.points()[0], ends[0]);
    assert_eq!(panel.points()[6], ends[1]);
    for &[x, y, z] in panel.points().iter().skip(7) {
        assert!(x.hypot(y - y.clamp(0.2, 0.7)).hypot(z + 0.09) >= 0.16999);
    }
    let before = panel.points().to_vec();
    assert!(
        panel
            .advance(
                0.02,
                ends,
                [0.; 3],
                0.,
                &[CapsuleContact {
                    radius: -1.,
                    ..body
                }]
            )
            .is_err()
    );
    assert_eq!(panel.points(), before);
    let moved = [[-0.5, 1.1, 0.], [0.5, 1.1, 0.]];
    panel.advance(0.02, moved, [0., -9.81, 0.], -1., &[])?;
    assert_eq!(panel.points()[0], moved[0]);
    assert!(panel.mesh([0.6, 0.3, 0.1])?.is_loaded());
    Ok(())
}
