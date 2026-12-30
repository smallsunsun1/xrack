//! Build effect-space collision inputs from the same object poses used by
//! the renderer. Keep the layer mask and selected IDs explicit per viewport.
use super::*;
use std::collections::BTreeSet;
use xrack_runtime::scene3d::{Mesh3D, SceneModel, SceneObject};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub enum Detail {
    /// Exact rotated boxes and uniform spheres. Other meshes use their
    /// transformed local bounds. A sheared basis uses a world-aligned bound.
    #[default]
    Bounds,
    /// Sample the closed posed triangles in a fixed effect-space domain.
    Surface(Grid),
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SceneSelection {
    pub layers: u64,
    /// Empty selects all enabled solids on the chosen layers.
    pub objects: BTreeSet<String>,
    pub excluded: BTreeSet<String>,
    pub detail: Detail,
    pub padding: f32,
}
impl Default for SceneSelection {
    fn default() -> Self {
        Self {
            layers: u64::MAX,
            objects: BTreeSet::new(),
            excluded: BTreeSet::new(),
            detail: Detail::Bounds,
            padding: 0.,
        }
    }
}
impl SceneSelection {
    pub fn accepts(&self, object: &SceneObject) -> bool {
        object.collision_enabled()
            && self.layers & object.layers != 0
            && (self.objects.is_empty() || self.objects.contains(&object.id))
            && !self.excluded.contains(&object.id)
    }
    pub fn sample(&self, model: &SceneModel, origin: V3, units: f32) -> Result<Scene, String> {
        self.capture(model.collision_geometry().objects(), origin, units)
    }
    pub fn capture(
        &self,
        objects: &[SceneObject],
        origin: V3,
        units: f32,
    ) -> Result<Scene, String> {
        check(
            origin.into_iter().all(finite)
                && finite(units)
                && units > 1e-7
                && finite(self.padding)
                && self.padding >= 0.,
            "Invalid scene-to-effect transform or contact padding",
        )?;
        let local = |p| scale(sub(p, origin), 1. / units);
        let selection = objects.iter().filter(|obj| self.accepts(obj));
        let mut shapes = vec![];
        match &self.detail {
            Detail::Bounds => {
                for item in selection {
                    check(
                        shapes.len() < 256,
                        "Choose fewer scene colliders or bake a shared distance grid",
                    )?;
                    let (low, high) = item.render_bounds();
                    let matrix = item.transform_rows();
                    let center = scale(add(low, high), 0.5);
                    let p = local(matrix.map(|r| dot(xyz(r), center) + r[3]));
                    let columns: [V3; 3] = std::array::from_fn(|i| matrix.map(|r| r[i]));
                    let axes = columns.map(unit);
                    let extent: V3 = std::array::from_fn(|i| {
                        let h = (high[i] - low[i]) * 0.5;
                        (h * dot(columns[i], columns[i]).sqrt() / units + self.padding).max(1e-5)
                    });
                    let orthogonal = (0..3).all(|i| {
                        dot(axes[i], axes[(i + 1) % 3]).abs() < 1e-4
                            && dot(axes[i], axes[i]) > 0.9999
                    });
                    let collider = if !orthogonal {
                        let mut lo = [f32::INFINITY; 3];
                        let mut hi = [f32::NEG_INFINITY; 3];
                        for corner in item.bounds_corners().map(local) {
                            for j in 0..3 {
                                lo[j] = lo[j].min(corner[j]);
                                hi[j] = hi[j].max(corner[j]);
                            }
                        }
                        Collider::Box {
                            center: scale(add(lo, hi), 0.5),
                            extent: sub(hi, lo).map(|v| (0.5 * v + self.padding).max(1e-5)),
                        }
                    } else if matches!(item.mesh, Mesh3D::Sphere)
                        && extent.iter().all(|v| (*v - extent[0]).abs() < 1e-5)
                    {
                        Collider::Sphere {
                            center: p,
                            radius: extent[0],
                        }
                    } else {
                        Collider::OrientedBox {
                            center: p,
                            axes,
                            extent,
                        }
                    };
                    shapes.push(collider);
                }
            }
            Detail::Surface(grid) => {
                let budget = 100_000_000 / grid.count()?;
                let mut triangles = vec![];
                for item in selection {
                    for triangle in item.collision_triangles() {
                        let local_tri = triangle.map(local);
                        let [a, b, c] = local_tri;
                        let n = cross(sub(b, a), sub(c, a));
                        if dot(n, n) <= 1e-16 {
                            continue;
                        }
                        check(
                            triangles.len() < budget.min(1_048_576),
                            "Scene surface exceeds distance grid bake budget",
                        )?;
                        triangles.push(local_tri);
                    }
                }
                if !triangles.is_empty() {
                    let mut sdf = Field::bake_mesh(grid.clone(), &triangles)?;
                    for d in &mut sdf.distance {
                        *d -= self.padding;
                    }
                    shapes.push(Collider::Distance(sdf));
                }
            }
        }
        Scene::new(shapes)
    }
}
