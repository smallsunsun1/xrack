use nalgebra::Vector3;

use crate::{
    Node, Value,
    scene3d::{SceneCamera, SceneModel},
};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Billboard {
    None,
    ScreenAligned,
    ScreenPixels,
    Upright,
}

/// An Item2D anchor and its authored axes, before choosing the drawing camera.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpatialPanelPlane {
    axes: [[f32; 3]; 3],
    anchor: [f32; 2],
    billboard: Billboard,
    section_rank: u16,
}

impl SpatialPanelPlane {
    pub fn for_node(model: &SceneModel, node: &Node, name: &str) -> Option<Self> {
        let billboard = match node.text("billboard-mode") {
            Some("screen-aligned") => Billboard::ScreenAligned,
            Some("screen-pixels") => Billboard::ScreenPixels,
            Some("upright") => Billboard::Upright,
            _ => Billboard::None,
        };
        let units_per_pixel = node.number("units-per-pixel").unwrap_or(0.01) as f32;
        let fallback_scale = if billboard == Billboard::ScreenPixels
            && (!units_per_pixel.is_finite() || units_per_pixel <= 0.0)
        {
            0.01
        } else {
            units_per_pixel
        };
        let axes = model.spatial_plane(name, fallback_scale)?;
        let anchor = match node.properties.get("panel-origin") {
            Some(Value::Point2D(point)) => [point.x.0 as f32, point.y.0 as f32],
            _ => [0.0; 2],
        };
        let anchor = if anchor.iter().all(|value| value.is_finite()) {
            anchor
        } else {
            [0.0; 2]
        };
        Some(Self {
            axes,
            anchor,
            billboard,
            section_rank: model.section_rank_for_node(name),
        })
    }

    pub fn section_rank(self) -> u16 {
        self.section_rank
    }

    /// Resolve top-left, right and down in world space, per logical pixel.
    pub fn for_camera(self, camera: &SceneCamera) -> [[f32; 3]; 3] {
        if self.billboard == Billboard::None && self.anchor == [0.0; 2] {
            return self.axes;
        }
        let [anchor, right, down] = self.axes.map(Vector3::from);
        let [right, down] = match self.billboard {
            Billboard::None => [right, down],
            mode => {
                if mode == Billboard::ScreenPixels
                    && let Some(axes) = camera.panel_pixel_axes(anchor)
                {
                    axes
                } else {
                    let [x, y] = camera.panel_billboard_axes(anchor, mode == Billboard::Upright);
                    [x * right.norm(), -y * down.norm()]
                }
            }
        };
        let corner = anchor - right * self.anchor[0] - down * self.anchor[1];
        let plane = [corner.into(), right.into(), down.into()];
        if plane.iter().flatten().all(|v: &f32| v.is_finite()) {
            plane
        } else {
            self.axes
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn billboard_preserves_its_anchor_and_axis_lengths() -> Result<(), &'static str> {
        let plane = SpatialPanelPlane {
            axes: [[1.0, 2.0, 3.0], [0.0, 0.0, -0.04], [0.0, -0.02, 0.0]],
            anchor: [40.0, 19.0],
            billboard: Billboard::ScreenAligned,
            section_rank: 0,
        };
        let camera = SceneCamera::new(65.0, 35.0, 8.0, [300.0, 160.0]).ok_or("camera")?;
        let [corner, x, y] = plane.for_camera(&camera).map(Vector3::from);
        assert!((corner + x * 40.0 + y * 19.0 - Vector3::new(1.0, 2.0, 3.0)).norm() < 1e-5);
        assert!((x.norm() - 0.04).abs() < 1e-6);
        assert!((y.norm() - 0.02).abs() < 1e-6);
        assert!(x.dot(&y).abs() < 1e-6);
        let upright = SpatialPanelPlane {
            billboard: Billboard::Upright,
            ..plane
        };
        let [_, right, down] = upright.for_camera(&camera);
        assert_eq!(right[1], 0.0);
        assert_eq!(down, [0.0, -0.02, 0.0]);
        Ok(())
    }

    #[test]
    fn reflection_faces_share_a_single_plane_even_above_the_anchor() -> Result<(), &'static str> {
        for billboard in [
            Billboard::ScreenAligned,
            Billboard::ScreenPixels,
            Billboard::Upright,
        ] {
            let panel = SpatialPanelPlane {
                axes: [[0.0; 3], [0.03, 0.0, 0.0], [0.0, -0.03, 0.0]],
                anchor: [20.0, 10.0],
                billboard,
                section_rank: 0,
            };
            for eye in [[1.0, 3.0, 4.0], [0.0, 3.0, 0.0], [0.0; 3]] {
                let first =
                    panel.for_camera(&SceneCamera::reflection_face(eye, 0, 1).ok_or("face")?);
                for face in 1..6 {
                    let camera = SceneCamera::reflection_face(eye, face, 1).ok_or("face")?;
                    assert_eq!(panel.for_camera(&camera), first);
                }
            }
        }
        Ok(())
    }
}
