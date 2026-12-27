//! Preserve painter order for every pair of potentially overlapping objects.
//! Repack only the visible color stream. The authoritative order used for
//! picking, shadows and animation remains unchanged.
use super::*;
const BLOCK: usize = 32;

#[derive(Clone, Copy, PartialEq)]
pub(in crate::scene3d) struct BatchView {
    projection: [[f64; 4]; 2],
    guard: [f64; 2],
}

pub(super) struct Cached {
    pub plan: Arc<ColorPlan>,
    projection: Option<(BatchView, Weak<[SceneObject]>)>,
}
impl std::ops::Deref for Cached {
    type Target = ColorPlan;
    fn deref(&self) -> &ColorPlan {
        &self.plan
    }
}
impl Cached {
    pub fn new(
        plan: Arc<ColorPlan>,
        view: Option<BatchView>,
        objects: &Arc<[SceneObject]>,
    ) -> Self {
        Self {
            plan,
            projection: view.map(|v| (v, Arc::downgrade(objects))),
        }
    }
    pub fn matches(&self, view: Option<BatchView>, objects: &Arc<[SceneObject]>) -> bool {
        match (&self.projection, view) {
            (None, None) => true,
            (Some((old, source)), Some(new)) => {
                *old == new && std::ptr::eq(source.as_ptr(), Arc::as_ptr(objects))
            }
            _ => false,
        }
    }
}

// All instances in a draw bind the head's deformation group. Compare
// matrices as well as allocation identity, since distinct players can
// sample the same clip and phase independently.
fn same_pose(a: &SceneObject, b: &SceneObject) -> bool {
    match (a.skin_palette(), b.skin_palette()) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a == b,
        (None, None) => true,
        _ => false,
    }
}

struct Run {
    members: u32,
    bounds: Option<ProjectedBounds>,
}

impl BatchView {
    pub(in crate::scene3d) fn new(camera: &SceneCamera, size: [u32; 2]) -> Option<Self> {
        let rows = camera.clip_rows();
        if !camera.is_orthographic()
            || camera.has_custom_projection()
            || rows.iter().flatten().any(|v| !v.is_finite())
            || rows[3][..3] != [0.; 3]
            || rows[3][3] <= 0.
            || size.contains(&0)
        {
            return None;
        }
        Some(Self {
            projection: [rows[0], rows[1]].map(|row| row.map(f64::from)),
            guard: size.map(|pixels| 4. * f64::from(rows[3][3]) / f64::from(pixels)),
        })
    }

    fn project(self, draw: &ColorDraw, o: &SceneObject) -> Option<ProjectedBounds> {
        let mesh = &o.mesh;
        if draw.compacted
            || draw.instances.len() != 1
            || draw.source != draw.instances.start
            || o.table_parent().is_some()
            || o.instance_order().is_some()
            || o.lod_coverage() != 0
            || !o.instance_lods().is_empty()
            || o.tint_alpha() != 1.
            || mesh.shader_displacement() != 0.
            || mesh.model_blend().is_some()
            || mesh
                .parts()
                .iter()
                .any(|p| p.topology != MeshTopology::Triangles)
            || mesh
                .materials()
                .iter()
                .any(|m| m.shader.is_some() || m.is_blended() || m.transmission_blur().is_some())
        {
            return None;
        }
        let mut bounds = [[f64::INFINITY, f64::NEG_INFINITY]; 2];
        for [x, y, z] in o.bounds_corners() {
            for (extent, [a, b, c, d]) in bounds.iter_mut().zip(self.projection) {
                let terms = [a * f64::from(x), b * f64::from(y), c * f64::from(z), d];
                let p = terms.iter().sum::<f64>();
                if !p.is_finite() {
                    return None;
                }
                let error =
                    terms.iter().map(|v| v.abs()).sum::<f64>() * 32. * f64::from(f32::EPSILON);
                extent[0] = extent[0].min(p - error);
                extent[1] = extent[1].max(p + error);
            }
        }
        Some(bounds)
    }

    fn overlaps(self, a: ProjectedBounds, b: ProjectedBounds) -> bool {
        (0..2).all(|axis| {
            a[axis][0] <= b[axis][1] + self.guard[axis]
                && b[axis][0] <= a[axis][1] + self.guard[axis]
        })
    }

    // A later draw may move backwards only past disjoint groups. Bounds
    // are unions, making the rejection conservative even after earlier joins.
    pub(super) fn coalesce(
        self,
        draws: &mut Vec<ColorDraw>,
        indices: &mut Vec<u32>,
        objects: &[SceneObject],
    ) {
        if draws.len() < BLOCK {
            return;
        }
        let mut runs = Vec::<Run>::with_capacity(BLOCK);
        let mut written = 0;
        for begin in (0..draws.len()).step_by(BLOCK) {
            let end = (begin + BLOCK).min(draws.len());
            runs.clear();
            'candidate: for (slot, draw) in draws[begin..end].iter().enumerate() {
                let object = &objects[draw.source as usize];
                let bounds = self.project(draw, object);
                if let Some(rect) = bounds
                    && object.mesh.morph_geometry().is_none()
                    && (object.mesh.influences().is_none() || object.skin_palette().is_some())
                {
                    for run in runs.iter_mut().rev() {
                        let Some(prior) = &mut run.bounds else {
                            break;
                        };
                        let first = &draws[begin + run.members.trailing_zeros() as usize];
                        let source = &objects[first.source as usize];
                        let overlap = self.overlaps(*prior, rect);
                        // A one-part draw preserves the instance order of its
                        // members even at equal depth. A multipart draw would
                        // interleave parts, so require separation there too.
                        if (!overlap || object.mesh.parts().len() == 1)
                            && source.mesh == object.mesh
                            && source.is_reflected() == object.is_reflected()
                            && same_pose(source, object)
                        {
                            run.members |= 1 << slot;
                            for axis in 0..2 {
                                prior[axis][0] = prior[axis][0].min(rect[axis][0]);
                                prior[axis][1] = prior[axis][1].max(rect[axis][1]);
                            }
                            continue 'candidate;
                        }
                        if overlap {
                            break;
                        }
                    }
                }
                runs.push(Run {
                    members: 1 << slot,
                    bounds,
                });
            }
            if runs.len() == end - begin && written == begin {
                written = end;
                continue;
            }
            // Run heads are in ascending source order. The write cursor
            // cannot pass the next head, so future members remain intact.
            for run in &runs {
                let mut bits = run.members;
                let head = begin + bits.trailing_zeros() as usize;
                let mut draw = draws[head].clone();
                if !bits.is_power_of_two() {
                    let start = indices.len() as u32;
                    while bits != 0 {
                        indices.push(draws[begin + bits.trailing_zeros() as usize].source);
                        bits &= bits - 1;
                    }
                    draw.shared_skin = objects[draw.source as usize].skin_palette().is_some();
                    draw.compacted = true;
                    draw.instances = start..indices.len() as u32;
                }
                draws[written] = draw;
                written += 1;
            }
        }
        draws.truncate(written);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(i: u32, x: f64) -> SceneObject {
        SceneObject::from_mesh(
            i.to_string(),
            if i.is_multiple_of(2) {
                Mesh3D::Box
            } else {
                Mesh3D::Sphere
            },
            [x, 0., 0.],
            [1.; 3],
            [0.; 3],
            Color(0xffffffff),
        )
        .unwrap()
    }
    fn draws(n: u32) -> Vec<ColorDraw> {
        (0..n)
            .map(|i| ColorDraw {
                shared_skin: false,
                source: i,
                instances: i..i + 1,
                compacted: false,
            })
            .collect()
    }
    const VIEW: BatchView = BatchView {
        projection: [[1., 0., 0., 0.], [0., 1., 0., 0.]],
        guard: [0.01, 0.01],
    };
    #[test]
    fn stable_compaction_retains_every_row_and_existing_index_prefix() {
        let objects: Vec<_> = (0..67).map(|i| row(i, 3. * f64::from(i))).collect();
        let mut input = draws(67);
        let mut indices = vec![99, 100];
        VIEW.coalesce(&mut input, &mut indices, &objects);
        assert_eq!(&indices[..2], &[99, 100]);
        assert_eq!(input.len(), 6);
        let mut seen = vec![];
        for draw in input {
            let rows = if draw.compacted {
                indices[draw.instances.start as usize..draw.instances.end as usize].to_vec()
            } else {
                draw.instances.collect()
            };
            assert!(rows.windows(2).all(|p| p[0] < p[1]));
            assert!(rows.iter().all(|&i| i % 2 == draw.source % 2));
            seen.extend(rows);
        }
        seen.sort_unstable();
        assert_eq!(seen, (0..67).collect::<Vec<_>>());
    }
    #[test]
    fn blockers_and_camera_rotation_preserve_submission_order() {
        let mut objects: Vec<_> = (0..32).map(|i| row(i, f64::from(i) * 3.)).collect();
        objects[2] = row(2, 3.);
        let mut input = draws(32);
        let mut indices = vec![];
        VIEW.coalesce(&mut input, &mut indices, &objects);
        assert_eq!(
            (input[0].source, input[1].source, input[2].source),
            (0, 1, 2)
        );
        let mut side = VIEW;
        side.projection[0] = [0., 0., 1., 0.];
        let mut input = draws(32);
        indices.clear();
        side.coalesce(&mut input, &mut indices, &objects);
        assert_eq!(input.len(), 32);
        assert!(indices.is_empty());
        let mut input = draws(32);
        input[1].compacted = true;
        objects[2] = row(2, 6.);
        VIEW.coalesce(&mut input, &mut indices, &objects);
        assert_eq!(
            (input[0].source, input[1].source, input[2].source),
            (0, 1, 2)
        );
    }
}
