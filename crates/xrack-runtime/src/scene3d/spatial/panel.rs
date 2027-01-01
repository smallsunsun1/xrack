use nalgebra::Vector3;

use crate::{
    Node, Point3D,
    scene3d::{SceneCamera, SceneModel},
};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Billboard {
    None,
    ScreenAligned,
    ScreenPixels,
    ScreenPixelsClamped,
    Upright,
}

impl Billboard {
    fn uses_screen_pixels(self) -> bool {
        matches!(self, Self::ScreenPixels | Self::ScreenPixelsClamped)
    }
}

/// An Item2D anchor and its authored axes, before choosing the drawing camera.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpatialPanelPlane {
    axes: [[f32; 3]; 3],
    anchor: [f32; 2],
    billboard: Billboard,
    section_rank: u16,
    opacity: f32,
}

impl SpatialPanelPlane {
    pub fn for_node(model: &SceneModel, node: &Node, name: &str) -> Option<Self> {
        let billboard = match node.text("billboard-mode") {
            Some("screen-aligned") => Billboard::ScreenAligned,
            Some("screen-pixels") => Billboard::ScreenPixels,
            Some("screen-pixels-clamped") => Billboard::ScreenPixelsClamped,
            Some("upright") => Billboard::Upright,
            _ => Billboard::None,
        };
        let units_per_pixel = node.number("units-per-pixel").unwrap_or(0.01) as f32;
        let fallback_scale = if billboard.uses_screen_pixels()
            && (!units_per_pixel.is_finite() || units_per_pixel <= 0.0)
        {
            0.01
        } else {
            units_per_pixel
        };
        let (axes, opacity) = model.spatial_plane_with_opacity(name, fallback_scale)?;
        if opacity == 0.0 {
            return None;
        }
        let anchor = match node.properties.get("panel-origin") {
            Some(crate::PropertyRef::Point2D(point)) => [point.x.0 as f32, point.y.0 as f32],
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
            opacity,
        })
    }

    pub fn section_rank(self) -> u16 {
        self.section_rank
    }

    pub fn opacity(self) -> f32 {
        self.opacity
    }

    /// Resolve top-left, right and down in world space, per logical pixel.
    pub fn for_camera(self, camera: &SceneCamera, extent: [f32; 2]) -> [[f32; 3]; 3] {
        if self.billboard == Billboard::None && self.anchor == [0.0; 2] {
            return self.axes;
        }
        let [anchor, right, down] = self.axes.map(Vector3::from);
        let mut offset = self.anchor;
        let [right, down] = match self.billboard {
            Billboard::None => [right, down],
            mode => {
                if mode.uses_screen_pixels()
                    && let Some(axes) = camera.panel_pixel_axes(anchor)
                {
                    if mode == Billboard::ScreenPixelsClamped {
                        let [x, y, z] = <[f32; 3]>::from(anchor).map(f64::from);
                        let projected = camera.project(Point3D::new(x, y, z));
                        let [left, top, width, height] = camera.panel_viewport_rect();
                        if projected.inside
                            && (left..=left + width).contains(&projected.point.x.0)
                            && (top..=top + height).contains(&projected.point.y.0)
                        {
                            offset = [
                                fit_axis(projected.point.x.0, left, width, extent[0], offset[0]),
                                fit_axis(projected.point.y.0, top, height, extent[1], offset[1]),
                            ];
                        }
                    }
                    axes
                } else {
                    let [x, y] = camera.panel_billboard_axes(anchor, mode == Billboard::Upright);
                    [x * right.norm(), -y * down.norm()]
                }
            }
        };
        let corner = anchor - right * offset[0] - down * offset[1];
        let plane = [corner.into(), right.into(), down.into()];
        if plane.iter().flatten().all(|v: &f32| v.is_finite()) {
            plane
        } else {
            self.axes
        }
    }
}

fn fit_axis(position: f64, minimum: f64, span: f64, size: f32, offset: f32) -> f32 {
    let size = f64::from(size);
    if size > 0.0 && size <= span {
        let start = (position - f64::from(offset)).clamp(minimum, minimum + (span - size));
        return (position - start) as f32;
    }
    offset
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Length, Point2D};

    #[test]
    fn billboard_preserves_its_anchor_and_axis_lengths() -> Result<(), &'static str> {
        let plane = SpatialPanelPlane {
            axes: [[1.0, 2.0, 3.0], [0.0, 0.0, -0.04], [0.0, -0.02, 0.0]],
            anchor: [40.0, 19.0],
            billboard: Billboard::ScreenAligned,
            section_rank: 0,
            opacity: 1.0,
        };
        let camera = SceneCamera::new(65.0, 35.0, 8.0, [300.0, 160.0]).ok_or("camera")?;
        let [corner, x, y] = plane.for_camera(&camera, [80.0, 38.0]).map(Vector3::from);
        assert!((corner + x * 40.0 + y * 19.0 - Vector3::new(1.0, 2.0, 3.0)).norm() < 1e-5);
        assert!((x.norm() - 0.04).abs() < 1e-6);
        assert!((y.norm() - 0.02).abs() < 1e-6);
        assert!(x.dot(&y).abs() < 1e-6);
        let upright = SpatialPanelPlane {
            billboard: Billboard::Upright,
            ..plane
        };
        let [_, right, down] = upright.for_camera(&camera, [80.0, 38.0]);
        assert_eq!(right[1], 0.0);
        assert_eq!(down, [0.0, -0.02, 0.0]);
        Ok(())
    }

    #[test]
    fn clamped_billboard_fits_the_picture_and_preserves_scale() -> Result<(), &'static str> {
        let camera = SceneCamera::new(0.0, 0.0, 8.0, [360.0, 220.0])
            .ok_or("camera")?
            .with_clip_viewport([0.25, 0.25, 0.75, 0.75]);
        let plane_at = |x, y| -> Result<SpatialPanelPlane, &'static str> {
            let anchor = camera
                .unproject(Point2D::new(Length(x), Length(y)), 8.0)
                .ok_or("anchor")?;
            Ok(SpatialPanelPlane {
                axes: [
                    anchor.narrow().ok_or("finite anchor")?,
                    [0.01, 0.0, 0.0],
                    [0.0, -0.01, 0.0],
                ],
                anchor: [40.0, 18.0],
                billboard: Billboard::ScreenPixelsClamped,
                section_rank: 0,
                opacity: 1.0,
            })
        };
        let pixel = |world: Vector3<f32>| {
            let [x, y, z] = <[f32; 3]>::from(world).map(f64::from);
            let view = camera.project(Point3D::new(x, y, z));
            assert!(view.valid);
            view.point
        };
        let expected_pixel = |actual: Point2D, x: f64, y: f64| {
            assert!(
                (actual.x.0 - x).abs() < 0.001 && (actual.y.0 - y).abs() < 0.001,
                "{actual:?}"
            );
        };
        let extent = [80.0, 36.0];
        let [left, top, width, height] = camera.panel_viewport_rect();
        let edge = plane_at(left + width - 3.0, top + height - 5.0)?;
        let [origin, right, down] = edge.for_camera(&camera, extent).map(Vector3::from);
        expected_pixel(pixel(origin), left + width - 80.0, top + height - 36.0);
        expected_pixel(
            pixel(origin + right * 80.0 + down * 36.0),
            left + width,
            top + height,
        );
        for sample in [plane_at(180.0, 110.0)?, plane_at(310.0, 110.0)?] {
            let free = SpatialPanelPlane {
                billboard: Billboard::ScreenPixels,
                ..sample
            };
            assert_eq!(
                sample.for_camera(&camera, extent),
                free.for_camera(&camera, extent)
            );
        }
        Ok(())
    }

    #[test]
    fn reflection_faces_share_a_single_plane_even_above_the_anchor() -> Result<(), &'static str> {
        for billboard in [
            Billboard::ScreenAligned,
            Billboard::ScreenPixels,
            Billboard::ScreenPixelsClamped,
            Billboard::Upright,
        ] {
            let panel = SpatialPanelPlane {
                axes: [[0.0; 3], [0.03, 0.0, 0.0], [0.0, -0.03, 0.0]],
                anchor: [20.0, 10.0],
                billboard,
                section_rank: 0,
                opacity: 1.0,
            };
            for eye in [[1.0, 3.0, 4.0], [0.0, 3.0, 0.0], [0.0; 3]] {
                let first = panel.for_camera(
                    &SceneCamera::reflection_face(eye, 0, 1).ok_or("face")?,
                    [40.0, 20.0],
                );
                for face in 1..6 {
                    let camera = SceneCamera::reflection_face(eye, face, 1).ok_or("face")?;
                    assert_eq!(panel.for_camera(&camera, [40.0, 20.0]), first);
                }
            }
        }
        Ok(())
    }
}
