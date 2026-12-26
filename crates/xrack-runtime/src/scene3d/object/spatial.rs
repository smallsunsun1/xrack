//! Scene placement and posed bounds.

use crate::scene3d::{SceneTransform, bounds::Bounds3D};

use super::SceneObject;

impl SceneObject {
    fn deferred_parent(&self) -> Option<&SceneTransform> {
        let parent = self.surface_instances.as_deref()?.parent.as_ref()?;
        parent.deferred_basis.then_some(&parent.world)
    }

    pub(super) fn world_linear(&self) -> nalgebra::Matrix3<f32> {
        let local = self.transform.linear;
        self.deferred_parent()
            .map_or(local, |parent| parent.linear * local)
    }

    pub(super) fn world_inverse(&self) -> nalgebra::Matrix3<f32> {
        let local = self.transform.inverse;
        self.deferred_parent()
            .map_or(local, |parent| local * parent.inverse)
    }

    pub(super) fn world_transform(&self) -> SceneTransform {
        SceneTransform {
            linear: self.world_linear(),
            inverse: self.world_inverse(),
            ..self.transform
        }
    }

    // A later capture/attachment can add a different transform. Retain
    // any picking keys, but do not advertise the original table pose.
    fn clear_table_parent(&mut self) {
        if self.deferred_parent().is_some() {
            self.transform = self.world_transform();
        }
        if let Some(source) = self.surface_instances.as_mut()
            && source.parent.is_some()
        {
            std::sync::Arc::make_mut(source).parent = None;
        }
    }

    pub(crate) fn with_capture_scale(mut self, scale: f32) -> Option<Self> {
        if scale != 1.0 {
            self.clear_table_parent();
            self.transform.linear *= scale;
            self.transform.inverse /= scale;
            self.transform = self.transform.checked()?;
            self.instance_shadow_bounds = None;
        }
        Some(self)
    }

    pub(crate) fn relative_to(mut self, root: SceneTransform) -> Option<Self> {
        self.clear_table_parent();
        // Do not introduce a non-identity mesh offset by multiplying a
        // rotated/scaled transform by its own rounded f32 inverse.
        self.transform = if self.transform == root {
            SceneTransform::identity()
        } else {
            self.transform.relative_to(root)?
        };
        Some(self)
    }

    pub(crate) fn identity_placement(&self) -> bool {
        self.world_transform() == SceneTransform::identity()
    }

    // Parent placements were checked as they entered the table. For an
    // identity mesh offset composing two more 3x3 matrices cannot add work.
    pub(crate) fn at_placement(mut self, transform: SceneTransform) -> Self {
        self.clear_table_parent();
        self.transform = transform;
        self
    }

    pub(crate) fn with_parent_transform(mut self, parent: SceneTransform) -> Option<Self> {
        self.clear_table_parent();
        self.transform = parent.child(self.transform)?;
        Some(self)
    }

    /// Local bounds including the conservative vertex shader displacement.
    #[doc(hidden)]
    pub fn render_bounds(&self) -> ([f32; 3], [f32; 3]) {
        let (min, max) = self.bounds();
        let expansion = self.mesh.shader_displacement();
        (
            min.map(|point| point - expansion),
            max.map(|point| point + expansion),
        )
    }

    pub(crate) fn world_bounds(&self) -> Bounds3D {
        let (min, max) = self.render_bounds();
        Bounds3D { min, max }.transform(self.transform_rows())
    }

    /// Corners of the transformed mesh bounds.
    pub fn bounds_corners(&self) -> [[f32; 3]; 8] {
        self.bounds_at(self.transform_rows())
    }

    /// Exact bounds of one live row of a translated table, without cloning
    /// a SceneObject or materializing a SceneGeometry.
    #[doc(hidden)]
    pub fn table_bounds(&self, offset: usize) -> [[f32; 3]; 8] {
        if let Some((_, first, world)) = self.table_parent()
            && let Some(mut pose) = self.local_rows_at(first as usize + offset)
        {
            for (row, parent) in pose.iter_mut().zip(world) {
                row[3] += parent[3];
            }
            return self.bounds_at(pose);
        }
        self.bounds_corners()
    }

    fn bounds_at(&self, transform: [[f32; 4]; 3]) -> [[f32; 3]; 8] {
        let (min, max) = self.render_bounds();
        std::array::from_fn(|corner| {
            let [x, y, z] = std::array::from_fn(|axis| {
                if corner & (1 << axis) == 0 {
                    min[axis]
                } else {
                    max[axis]
                }
            });
            transform.map(|[a, b, c, d]| a * x + b * y + c * z + d)
        })
    }

    /// Rows of the model-to-world affine transform, including translation.
    pub fn transform_rows(&self) -> [[f32; 4]; 3] {
        SceneTransform {
            linear: self.world_linear(),
            ..self.transform
        }
        .rows()
    }

    /// Whether this object's model-to-world transform reverses orientation.
    pub fn is_reflected(&self) -> bool {
        self.transform.reflected
    }

    pub(super) fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        if let Some(skin) = &self.skin {
            skin.bounds
        } else if let Some(morph) = &self.morph {
            morph.bounds
        } else {
            self.mesh.bounds()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Color, InstanceTable3D,
        scene3d::{Mesh3D, instance_table::InstancePlacements},
    };

    #[test]
    fn deferred_affine_preserves_inverse_winding_and_later_attachments() {
        let root = SceneTransform::local([2., 3., 1.], [-1.5, 2., 1.], [35., 12., 0.], [0.; 3])
            .unwrap()
            .0;
        let local = SceneTransform::local([1., 2., 0.], [1., 2., 2.], [0., -14., 16.], [0.; 3])
            .unwrap()
            .0;
        let [x, y, z] = local.rows();
        let table =
            InstanceTable3D::from_rows(std::iter::once([x, y, z, [1.; 4], [0.; 4]])).unwrap();
        let rows = InstancePlacements::new(table, None, Default::default(), 1).unwrap();
        let eager = root.child(local).unwrap();
        let pose = root.place_rigid(local, 100.).unwrap();
        assert_eq!(pose.inverse, local.inverse);
        let mut object =
            SceneObject::from_transform("box".into(), Mesh3D::Box, pose, Color(0xffffffff));
        object.surface_instances = rows
            .surface_instance_source(false, false, Some(root))
            .map(std::sync::Arc::new);
        assert_eq!(object.world_transform(), eager);
        assert_eq!(object.transform_rows(), eager.rows());
        assert!(object.is_reflected());
        let attached = object.with_parent_transform(root).unwrap();
        assert_eq!(attached.world_transform(), root.child(eager).unwrap());
        let mut extreme = local;
        extreme.inverse[(0, 0)] = 1.0e8;
        assert_eq!(root.place_rigid(extreme, 100.), None);
    }
}
