//! Parent-first affine propagation. Local transforms are authoritative, while
//! GlobalTransform contains the two committed poses for render interpolation.
use xrack_ecs::{Component, Entity, HierarchyError, Revision, World};
use xrack_runtime::{
    Quaternion3D,
    scene3d::{Point3D, Transform3D, Vector3D},
};

#[derive(Component, Default, Clone, Copy, Debug, PartialEq)]
pub struct LocalTransform(pub Transform3D);
impl LocalTransform {
    /// Change the translation only. Motion must not discard the authored basis.
    pub fn set_position(&mut self, x: f64, y: f64, z: f64) {
        self.0 = Transform3D::from_basis(
            Point3D::new(x, y, z),
            self.0.basis_x(),
            self.0.basis_y(),
            self.0.basis_z(),
        );
    }
    pub fn at(x: f64, y: f64, z: f64) -> Self {
        Self(Transform3D::from_trs(
            Point3D::new(x, y, z),
            Quaternion3D::IDENTITY,
            Vector3D::new(1., 1., 1.),
        ))
    }
}
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct GlobalTransform {
    pub current: Transform3D,
    previous: Transform3D,
    changed_at: u64,
}
impl GlobalTransform {
    /// Set both interpolation endpoints to a known world pose. When
    /// teleporting a root, also write the same pose to LocalTransform.
    pub fn stationary(pose: Transform3D) -> Self {
        Self {
            current: pose,
            previous: pose,
            changed_at: 0,
        }
    }
    /// Preserve the velocity and the interpolation interval across a rebase.
    pub fn translate(&mut self, delta: [f64; 3]) {
        let [x, y, z] = delta;
        let offset = LocalTransform::at(x, y, z).0;
        self.current = self.current.then(offset);
        self.previous = self.previous.then(offset);
    }
    pub fn interpolates(&self, tick: u64) -> bool {
        self.changed_at == tick && self.previous != self.current
    }
    /// Return a pure-translation interval without decomposing the two bases.
    /// A rotated, scaled or sheared parent is fine if its basis stays fixed.
    pub fn translation_interval(&self, tick: u64) -> Option<[[f64; 3]; 2]> {
        if self.changed_at != tick
            || self.previous.basis_x() != self.current.basis_x()
            || self.previous.basis_y() != self.current.basis_y()
            || self.previous.basis_z() != self.current.basis_z()
        {
            return None;
        }
        Some([self.previous.origin(), self.current.origin()].map(|p| [p.x, p.y, p.z]))
    }
    pub fn sample(&self, tick: u64, alpha: f64) -> Transform3D {
        if self.changed_at != tick || !alpha.is_finite() || alpha >= 1. {
            return self.current;
        }
        if alpha <= 0. {
            return self.previous;
        }
        let a = self.previous;
        let b = self.current;
        let mix = |x: f64, y: f64| x + (y - x) * alpha;
        if let Some([from, to]) = self.translation_interval(tick) {
            let mut matrix = b.coefficients();
            for k in 0..3 {
                matrix[9 + k] = mix(from[k], to[k]);
            }
            return Transform3D::from_coefficients(matrix);
        }
        if let (Some((ra, sa)), Some((rb, sb))) = (decompose(a), decompose(b)) {
            let p = a.origin();
            let q = b.origin();
            Transform3D::from_trs(
                Point3D::new(mix(p.x, q.x), mix(p.y, q.y), mix(p.z, q.z)),
                ra.slerp(rb, alpha),
                Vector3D::new(mix(sa.x, sb.x), mix(sa.y, sb.y), mix(sa.z, sb.z)),
            )
        } else {
            // Sheared or singular matrices cannot be represented as TRS.
            let a = a.coefficients();
            let b = b.coefficients();
            Transform3D::from_coefficients(std::array::from_fn(|i| mix(a[i], b[i])))
        }
    }
}
/// Extract a proper rotation and signed scale. Reject singular or sheared bases.
pub fn decompose(m: Transform3D) -> Option<(Quaternion3D, Vector3D)> {
    let (x, y, z) = (m.basis_x(), m.basis_y(), m.basis_z());
    let len = |v: Vector3D| v.x.hypot(v.y).hypot(v.z);
    let dot = |a: Vector3D, b: Vector3D| a.x * b.x + a.y * b.y + a.z * b.z;
    let (a, b, c) = (len(x), len(y), len(z));
    if !m.coefficients().into_iter().all(f64::is_finite)
        || a.min(b).min(c) < 1e-9
        || dot(x, y).abs() > 1e-7 * a * b
        || dot(y, z).abs() > 1e-7 * b * c
        || dot(z, x).abs() > 1e-7 * c * a
    {
        return None;
    }
    Some((
        Quaternion3D::look_rotation(Vector3D::new(-z.x, -z.y, -z.z), y),
        Vector3D::new(a * m.determinant().signum(), b, c),
    ))
}
#[derive(Default)]
pub struct TransformGraph {
    cursor: Revision,
    initialized: bool,
    stack: Vec<(Entity, Transform3D)>,
}
fn transform_roots(w: &World) -> Vec<Entity> {
    if w.has_parent_links() {
        w.entities().filter(|&id| w.parent(id).is_none()).collect()
    } else {
        w.query::<LocalTransform>().map(|(id, _)| id).collect()
    }
}
impl TransformGraph {
    pub(crate) fn initialized(&self) -> bool {
        self.initialized
    }
    pub fn sync(&mut self, w: &mut World, tick: u64) {
        let full = w.structure_changed(self.cursor);
        if !full && !w.component_changed::<LocalTransform>(self.cursor) {
            return;
        }
        let roots: Vec<_> = if full {
            let removed: Vec<_> = w
                .without::<GlobalTransform, LocalTransform>()
                .map(|(id, _)| id)
                .collect();
            for id in removed {
                w.remove::<GlobalTransform>(id);
            }
            transform_roots(w)
        } else {
            let changed: Vec<_> = w
                .changed::<LocalTransform>(self.cursor)
                .map(|(id, _)| id)
                .collect();
            if changed.len() > w.len() / 4 {
                // Dense animation is cheaper as one forest traversal.
                transform_roots(w)
            } else {
                let dirty: std::collections::HashSet<_> = changed.iter().copied().collect();
                changed
                    .into_iter()
                    .filter(|&id| {
                        !std::iter::successors(w.parent(id), |p| w.parent(*p))
                            .any(|p| dirty.contains(&p))
                    })
                    .collect()
            }
        };
        let stack = &mut self.stack;
        for root in roots {
            let inherited = ancestor(w, w.parent(root));
            stack.push((root, inherited));
            while let Some((id, parent)) = stack.pop() {
                let mut pose = parent;
                if let Some(local) = w.get::<LocalTransform>(id) {
                    pose = local.0.then(parent);
                    match w.get::<GlobalTransform>(id).copied() {
                        Some(last) if last.current == pose => {}
                        last => {
                            let previous = last.map_or(pose, |g| {
                                if g.changed_at == tick {
                                    g.previous
                                } else {
                                    g.current
                                }
                            });
                            let _ = w.insert(
                                id,
                                GlobalTransform {
                                    current: pose,
                                    previous,
                                    changed_at: tick,
                                },
                            );
                        }
                    }
                }
                stack.extend(w.children(id).iter().rev().map(|id| (*id, pose)));
            }
        }
        self.cursor = w.revision();
        self.initialized = true;
    }
}
fn ancestor(w: &World, parent: Option<Entity>) -> Transform3D {
    std::iter::successors(parent, |id| w.parent(*id))
        .find_map(|id| w.get::<GlobalTransform>(id).map(|t| t.current))
        .unwrap_or_default()
}

#[derive(Debug, PartialEq)]
pub enum ReparentError {
    Hierarchy(HierarchyError),
    MissingTransform,
    SingularParent,
}
pub(crate) fn pose(w: &World, id: Entity) -> Transform3D {
    std::iter::successors(Some(id), |p| w.parent(*p)).fold(Transform3D::IDENTITY, |m, p| {
        w.get::<LocalTransform>(p).map_or(m, |t| m.then(t.0))
    })
}
/// Compute from local values even before the next propagation pass.
pub fn reparent_preserving_world(
    w: &mut World,
    id: Entity,
    parent: Option<Entity>,
) -> Result<(), ReparentError> {
    if !w.has::<LocalTransform>(id) {
        return Err(ReparentError::MissingTransform);
    }
    let inverse = parent
        .map_or(Some(Transform3D::IDENTITY), |p| pose(w, p).inverse())
        .ok_or(ReparentError::SingularParent)?;
    let local = pose(w, id).then(inverse);
    w.set_parent(id, parent).map_err(ReparentError::Hierarchy)?;
    let _ = w.insert(id, LocalTransform(local));
    Ok(())
}

impl<K: Copy + Send + Sync + 'static> crate::SceneFrame<K> {
    pub fn interpolated(w: &World, tick: u64, alpha: f64) -> Self {
        let instances = w.lookup::<crate::Instance3D<K>>();
        let global = w.lookup::<GlobalTransform>();
        Self::project(w, |id| {
            let mut item = *instances(id)?;
            if let Some(transform) = global(id) {
                item.transform = transform.sample(tick, alpha);
            }
            Some(item)
        })
    }
}
