use crate::{Point, Rect, Transform2D, WindowSpace, transform::TransformSpace};
use std::rc::Rc;
use xrack_runtime::ItemKind;
use xrack_runtime::PropertyId as Prop;
use xrack_runtime::{Node, is_button, is_pane, is_text_input};

/// A child clip in its owner's layout coordinates, with radii from the top left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoundedClip {
    pub bounds: Rect,
    pub radii: [f32; 4],
}

impl RoundedClip {
    #[doc(hidden)]
    pub fn contains_rect(self, rect: Rect) -> bool {
        let end = Point {
            x: rect.x + rect.width,
            y: rect.y + rect.height,
        };
        self.bounds.contains(Point {
            x: rect.x,
            y: rect.y,
        }) && self.bounds.contains(end)
            && [rect.y, end.y].into_iter().all(|y| {
                let [left, right] = self.horizontal_bounds_at(y);
                rect.x >= left && end.x <= right
            })
    }

    #[doc(hidden)]
    pub fn content_box(node: &Node, bounds: Rect) -> Self {
        let border = node
            .length(Prop::BORDER_WIDTH)
            .unwrap_or(if node.kind == ItemKind::ControlFrame {
                1.0
            } else {
                0.0
            })
            .max(0.0);
        let inner = bounds.inset(border);
        let radii = corner_radii(node, bounds).map(|radius| (radius - border).max(0.0));
        Self {
            bounds: inner,
            radii: normalize_radii(inner, radii),
        }
    }

    pub(crate) fn translates_to(self, other: Self, offset: Point) -> bool {
        self.radii == other.radii
            && Rect::new(
                self.bounds.x + offset.x,
                self.bounds.y + offset.y,
                self.bounds.width,
                self.bounds.height,
            ) == other.bounds
    }

    pub(crate) fn contains(self, point: Point) -> bool {
        if !self.bounds.contains(point) {
            return false;
        }
        let [left, right] = self.horizontal_bounds_at(point.y);
        point.x >= left && point.x <= right
    }

    fn horizontal_bounds_at(self, y: f32) -> [f32; 2] {
        let [tl, tr, br, bl] = self.radii;
        let y = y - self.bounds.y;
        let left = inset_over(y, y, self.bounds.height, tl, bl);
        let right = inset_over(y, y, self.bounds.height, tr, br);
        [
            self.bounds.x + left,
            self.bounds.x + self.bounds.width - right,
        ]
    }

    pub(crate) fn clip_rect(self, rect: Rect) -> Rect {
        let rect = self.bounds.intersect(rect);
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return rect;
        }
        let [tl, tr, br, bl] = self.radii;
        let x = rect.x - self.bounds.x;
        let y = rect.y - self.bounds.y;
        let left = inset_over(y, y + rect.height, self.bounds.height, tl, bl);
        let right = inset_over(y, y + rect.height, self.bounds.height, tr, br);
        let top = inset_over(x, x + rect.width, self.bounds.width, tl, tr);
        let bottom = inset_over(x, x + rect.width, self.bounds.width, bl, br);
        rect.intersect(Rect::new(
            self.bounds.x + left,
            self.bounds.y + top,
            self.bounds.width - left - right,
            self.bounds.height - top - bottom,
        ))
    }
}

// Minimum inset along a span. A span touching the flat part has no inset.
fn inset_over(start: f32, end: f32, extent: f32, before: f32, after: f32) -> f32 {
    let (radius, distance) = if end < before {
        (before, before - end)
    } else if start > extent - after {
        (after, start - (extent - after))
    } else {
        return 0.0;
    };
    radius - (radius * radius - distance * distance).max(0.0).sqrt()
}

#[derive(Debug, PartialEq)]
pub(crate) struct ClipChain {
    pub(crate) shape: RoundedClip,
    pub(crate) parent: Option<Rc<Self>>,
    pub(crate) space: Option<Rc<TransformSpace>>,
}

impl ClipChain {
    pub(crate) fn contains(&self, window: Point) -> bool {
        let inverse = match &self.space {
            Some(space) => space.inverse,
            None => Some(Transform2D::IDENTITY),
        };
        inverse.is_some_and(|inverse| self.shape.contains(inverse.map_point(window)))
            && self
                .parent
                .as_deref()
                .is_none_or(|parent| parent.contains(window))
    }

    pub(crate) fn clip_window_rect(&self, rect: Rect) -> Rect {
        let identity = Transform2D::<WindowSpace, WindowSpace>::IDENTITY;
        self.clip_rect(rect, identity, identity)
    }

    pub(crate) fn clip_rect<Space: Copy>(
        &self,
        rect: Rect,
        world: Transform2D<Space, WindowSpace>,
        inverse: Transform2D<WindowSpace, Space>,
    ) -> Rect {
        let rect = match &self.space {
            None if world.is_identity() => self.shape.clip_rect(rect),
            Some(space) if space.world.same_coefficients(&world) => self.shape.clip_rect(rect),
            space => {
                let (clip_world, clip_inverse) = space.as_ref().map_or(
                    (Transform2D::IDENTITY, Some(Transform2D::IDENTITY)),
                    |space| (space.world, space.inverse),
                );
                let Some(clip_inverse) = clip_inverse else {
                    return Rect::default();
                };
                let inside = self
                    .shape
                    .clip_rect(world.then(clip_inverse).map_rect(rect));
                rect.intersect(clip_world.then(inverse).map_rect(inside))
            }
        };
        self.parent
            .as_deref()
            .map_or(rect, |parent| parent.clip_rect(rect, world, inverse))
    }

    pub(crate) fn may_draw_transformed_rect<Space: Copy>(
        &self,
        rect: Rect,
        world: Transform2D<Space, WindowSpace>,
    ) -> bool {
        let clips = std::iter::successors(Some(self), |clip| clip.parent.as_deref());
        let rounded = clips.clone().filter(|clip| clip.shape.radii != [0.0; 4]);
        let nested_rounding = rounded.clone().nth(1).is_some();
        if !nested_rounding
            && world.axis_scales().is_some()
            && clips.clone().all(|clip| {
                clip.space
                    .as_ref()
                    .is_none_or(|space| space.world.axis_scales().is_some())
            })
        {
            return true;
        }
        let to_pair = |point: Point| [f64::from(point.x), f64::from(point.y)];
        let mut polygon = world.map_corners(rect).map(to_pair).to_vec();
        let mut scratch = Vec::new();
        for clip in clips.clone() {
            let transform = clip
                .space
                .as_ref()
                .map_or(Transform2D::IDENTITY, |space| space.world);
            let corners = transform.map_corners(clip.shape.bounds).map(to_pair);
            if !intersect_quad(&mut polygon, &mut scratch, corners) {
                return false;
            }
        }
        if !polygon_has_area(&polygon)
            || rounded
                .clone()
                .any(|clip| clip.rounded_corner_excludes(&polygon))
        {
            return false;
        }
        if !nested_rounding {
            return true;
        }

        // Successive supporting lines tighten the common area without
        // discarding any point inside the rounded clips. Keep the result
        // conservative if very close curves exhaust the refinement budget.
        for _ in 0..16 {
            let count = polygon.len() as f64;
            let center = std::array::from_fn(|axis| {
                polygon.iter().map(|point| point[axis]).sum::<f64>() / count
            });
            let Some(distance) = rounded
                .clone()
                .find_map(|clip| clip.rounded_tangent(center))
            else {
                break;
            };
            if !intersect_half_plane(&mut polygon, &mut scratch, distance) {
                return false;
            }
        }
        polygon_has_area(&polygon)
    }

    fn map_from_world(&self) -> Option<impl Fn([f64; 2]) -> [f64; 2] + Copy + use<>> {
        let inverse = self
            .space
            .as_ref()
            .map_or(Some(Transform2D::IDENTITY), |space| space.inverse)?;
        let [a, b, c, d, x, y] = inverse.coefficients().map(f64::from);
        Some(move |[px, py]: [f64; 2]| [a * px + c * py + x, b * px + d * py + y])
    }

    fn rounded_corners(&self) -> impl Iterator<Item = ([f64; 2], [f64; 2], f64)> {
        let bounds = self.shape.bounds;
        let left = f64::from(bounds.x);
        let top = f64::from(bounds.y);
        let right = left + f64::from(bounds.width);
        let bottom = top + f64::from(bounds.height);
        [
            ([left, top], [-1.0, -1.0]),
            ([right, top], [1.0, -1.0]),
            ([right, bottom], [1.0, 1.0]),
            ([left, bottom], [-1.0, 1.0]),
        ]
        .into_iter()
        .zip(self.shape.radii.map(f64::from))
        .filter(|(_, radius)| *radius > 0.0)
        .map(|(([x, y], [dx, dy]), radius)| ([x - dx * radius, y - dy * radius], [dx, dy], radius))
    }

    fn rounded_corner_excludes(&self, polygon: &[[f64; 2]]) -> bool {
        let Some(map) = self.map_from_world() else {
            return true;
        };
        let local = polygon.iter().copied().map(map);
        // A connected polygon inside the rectangular bounds can miss the
        // rounded shape only by lying entirely in one removed corner.
        self.rounded_corners().any(|(center, [dx, dy], radius)| {
            let relative = local
                .clone()
                .map(|point| [point[0] - center[0], point[1] - center[1]]);
            relative
                .clone()
                .all(|point| point[0] * dx >= 0.0 && point[1] * dy >= 0.0)
                && relative
                    .clone()
                    .zip(relative.cycle().skip(1))
                    .all(|(a, b)| distance_squared_to_segment(a, b) > radius * radius)
        })
    }

    fn rounded_tangent(&self, point: [f64; 2]) -> Option<impl Fn([f64; 2]) -> f64 + use<>> {
        let map = self.map_from_world()?;
        let [x, y] = map(point);
        self.rounded_corners()
            .find_map(|([cx, cy], [dx, dy], radius)| {
                let ax = x - cx;
                let ay = y - cy;
                let length = ax.hypot(ay);
                (ax * dx >= 0.0 && ay * dy >= 0.0 && length > radius).then(|| {
                    let [nx, ny] = [ax / length, ay / length];
                    move |point| {
                        let [x, y] = map(point);
                        radius - (x - cx) * nx - (y - cy) * ny
                    }
                })
            })
    }
}

fn turn(start: [f64; 2], end: [f64; 2], point: [f64; 2]) -> f64 {
    (end[0] - start[0]) * (point[1] - start[1]) - (end[1] - start[1]) * (point[0] - start[0])
}

fn polygon_has_area(polygon: &[[f64; 2]]) -> bool {
    polygon.split_first().is_some_and(|(&first, rest)| {
        rest.windows(2)
            .any(|edge| turn(first, edge[0], edge[1]).abs() > 0.0)
    })
}

fn intersect_quad(
    polygon: &mut Vec<[f64; 2]>,
    scratch: &mut Vec<[f64; 2]>,
    corners: [[f64; 2]; 4],
) -> bool {
    let orientation = turn(corners[0], corners[1], corners[2]);
    if orientation == 0.0 || !orientation.is_finite() {
        return false;
    }
    let sign = orientation.signum();
    for (start, end) in corners.into_iter().zip(corners.into_iter().cycle().skip(1)) {
        if !intersect_half_plane(polygon, scratch, |point| sign * turn(start, end, point)) {
            return false;
        }
    }
    true
}

fn intersect_half_plane(
    polygon: &mut Vec<[f64; 2]>,
    scratch: &mut Vec<[f64; 2]>,
    distance: impl Fn([f64; 2]) -> f64,
) -> bool {
    let Some(&last) = polygon.last() else {
        return false;
    };
    let mut previous = last;
    let mut before = distance(previous);
    for &point in polygon.iter() {
        let after = distance(point);
        if (before >= 0.0) != (after >= 0.0) {
            let t = before / (before - after);
            scratch.push(std::array::from_fn(|axis| {
                previous[axis] + (point[axis] - previous[axis]) * t
            }));
        }
        if after >= 0.0 {
            scratch.push(point);
        }
        previous = point;
        before = after;
    }
    std::mem::swap(polygon, scratch);
    scratch.clear();
    !polygon.is_empty()
}

fn distance_squared_to_segment([x, y]: [f64; 2], end: [f64; 2]) -> f64 {
    let dx = end[0] - x;
    let dy = end[1] - y;
    let length = dx * dx + dy * dy;
    let t = (-(x * dx + y * dy) / length.max(f64::MIN_POSITIVE)).clamp(0.0, 1.0);
    (x + t * dx).powi(2) + (y + t * dy).powi(2)
}

pub fn corner_radii(node: &Node, bounds: Rect) -> [f32; 4] {
    let radius = (node.kind == ItemKind::RoundButton)
        .then(|| node.length("radius"))
        .flatten()
        .or_else(|| node.length(Prop::BORDER_RADIUS))
        .unwrap_or(if node.kind == ItemKind::Dialog {
            12.0
        } else if is_pane(node.kind) {
            8.0
        } else if node.kind == ItemKind::RoundButton {
            bounds.width.min(bounds.height) * 0.5
        } else if is_button(node.kind) || is_text_input(node.kind) {
            7.0
        } else {
            0.0
        });
    let radii = [
        Prop::BORDER_TOP_LEFT_RADIUS,
        Prop::BORDER_TOP_RIGHT_RADIUS,
        Prop::BORDER_BOTTOM_RIGHT_RADIUS,
        Prop::BORDER_BOTTOM_LEFT_RADIUS,
    ]
    .map(|name| node.length(name).unwrap_or(radius).max(0.0));
    normalize_radii(bounds, radii)
}

pub fn normalize_radii(bounds: Rect, radii: [f32; 4]) -> [f32; 4] {
    let [tl, tr, br, bl] = radii;
    let scale = [
        (bounds.width, tl + tr),
        (bounds.width, bl + br),
        (bounds.height, tl + bl),
        (bounds.height, tr + br),
    ]
    .into_iter()
    .filter(|(_, sum)| *sum > 0.0)
    .fold(1.0_f32, |scale, (side, sum)| scale.min(side / sum));
    radii.map(|radius| radius * scale)
}
