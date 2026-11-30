//! Deformation metadata shared by scene queries and rendering.

mod model_blend;
mod morph;
mod skin;

use super::Mesh3D;

impl Mesh3D {
    pub(crate) fn compatible_lod(&self, level: &Self) -> bool {
        let same_skin = match (self.skin_geometry(), level.skin_geometry()) {
            (None, None) => true,
            (Some(a), Some(b)) => b.joint_count <= a.joint_count,
            _ => false,
        };
        let same_morph = match (self.morph_geometry(), level.morph_geometry()) {
            (None, None) => true,
            (Some(a), Some(b)) => {
                a.target_count() == b.target_count() && a.target_names() == b.target_names()
            }
            _ => false,
        };
        same_skin && same_morph
    }
}
