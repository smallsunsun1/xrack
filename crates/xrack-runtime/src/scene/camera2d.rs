use crate::{Length, Node, Point2D, Transform2D};

/// The projection of a Camera2D's world into its local viewport.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera2DMapping {
    center: Point2D,
    world_to_view: Transform2D,
    view_to_world: Transform2D,
}

impl Camera2DMapping {
    pub fn for_view(node: &Node, [width, height]: [f64; 2]) -> Option<Self> {
        if ![width, height]
            .into_iter()
            .all(|value| value.is_finite() && value > 0.0)
        {
            return None;
        }
        let viewport = Point2D::new(Length(width * 0.5), Length(height * 0.5));
        let point = |property| match node.properties.get(property) {
            Some(crate::PropertyRef::Point2D(point))
                if point.x.0.is_finite() && point.y.0.is_finite() =>
            {
                Some(*point)
            }
            _ => None,
        };
        let mut center = point("center").unwrap_or(viewport);
        let zoom = node
            .number("zoom")
            .filter(|value| value.is_finite())
            .unwrap_or(1.0)
            .clamp(0.01, 256.0);
        let rotation = node
            .number("rotation")
            .filter(|value| value.is_finite())
            .unwrap_or(0.0);
        let rotation = Transform2D::rotation(-rotation);
        if let (Some(min), Some(max)) = (point("limit-min"), point("limit-max")) {
            let [cos, sin, ..] = rotation.coefficients();
            let half_x = (cos.abs() * viewport.x.0 + sin.abs() * viewport.y.0) / zoom;
            let half_y = (sin.abs() * viewport.x.0 + cos.abs() * viewport.y.0) / zoom;
            center.x = limited_axis(center.x, min.x, max.x, half_x);
            center.y = limited_axis(center.y, min.y, max.y, half_y);
        }
        let world_to_view = Transform2D::translation(Length(-center.x.0), Length(-center.y.0))
            .then(rotation)
            .then(Transform2D::scale(zoom, zoom))
            .then(Transform2D::translation(viewport.x, viewport.y));
        let view_to_world = world_to_view.inverse()?;
        world_to_view
            .coefficients()
            .iter()
            .all(|value| (*value as f32).is_finite())
            .then_some(Self {
                center,
                world_to_view,
                view_to_world,
            })
    }

    pub fn world_to_view(self) -> Transform2D {
        self.world_to_view
    }

    pub(crate) fn center(self) -> Point2D {
        self.center
    }

    pub(crate) fn map(self, point: Point2D, to_world: bool) -> Option<Point2D> {
        let transform = if to_world {
            self.view_to_world
        } else {
            self.world_to_view
        };
        let mapped = transform.map_point(point);
        (mapped.x.0.is_finite() && mapped.y.0.is_finite()).then_some(mapped)
    }
}

fn limited_axis(position: Length, min: Length, max: Length, half: f64) -> Length {
    if min.0 > max.0 {
        return position;
    }
    let low = min.0 + half;
    let high = max.0 - half;
    Length(if low <= high {
        position.0.clamp(low, high)
    } else {
        min.0 * 0.5 + max.0 * 0.5
    })
}
