use super::interpolate_canvas_gradient;
use crate::{
    color,
    image::{DevicePaintAnchor, DevicePaintCoordinates, DevicePaintRaster},
};
use rgb::RGBA8;
use std::f64::consts::TAU;
use xrack_layout::Rect;
use xrack_painter::{Canvas, Color, ImageId, Paint, renderer::WGPURenderer};
use xrack_runtime::{CanvasPaintData, GradientStop, Transform2D};

pub(super) struct ProjectedGradient<'a> {
    coordinates: DevicePaintCoordinates,
    kind: GradientKind,
    stops: &'a [GradientStop],
    premultiplied: bool,
}

enum GradientKind {
    Linear {
        normal: Transform2D,
        anchors: Vec<DevicePaintAnchor>,
    },
    Conic {
        direction: [f64; 2],
    },
    Radial {
        delta: [f64; 2],
        start: f64,
        end: f64,
        scale: f64,
    },
}

impl<'a> ProjectedGradient<'a> {
    pub(super) fn new(
        coordinates: DevicePaintCoordinates,
        paint: &CanvasPaintData,
        stops: &'a [GradientStop],
    ) -> Self {
        let kind = if paint.mode == 1 {
            let angle = if paint.angle.is_finite() {
                -paint.angle
            } else {
                0.0
            };
            let [cos, sin, _, _, _, _] = Transform2D::rotation(angle).coefficients();
            GradientKind::Conic {
                direction: [cos, sin],
            }
        } else {
            let delta = [paint.end_x.0 - paint.x.0, paint.end_y.0 - paint.y.0];
            let (delta, scale) = if delta.into_iter().all(f64::is_finite) {
                (delta, 1.0)
            } else {
                // Normalize before subtracting two distant circle centers.
                // Distances and radii must share the same scale.
                (
                    [
                        paint.end_x.0 * 0.5 - paint.x.0 * 0.5,
                        paint.end_y.0 * 0.5 - paint.y.0 * 0.5,
                    ],
                    0.5,
                )
            };
            GradientKind::Radial {
                delta,
                start: paint.inner_radius.0.max(0.0) * scale,
                end: paint.outer_radius.0.max(0.0) * scale,
                scale,
            }
        };
        Self {
            coordinates,
            kind,
            stops,
            premultiplied: true,
        }
    }

    pub(super) fn linear(
        coordinates: DevicePaintCoordinates,
        transform: Transform2D,
        [start, end]: [[f64; 2]; 2],
        stops: &'a [GradientStop],
        premultiplied: bool,
    ) -> Option<Self> {
        if !start.into_iter().chain(end).all(f64::is_finite) {
            return None;
        }
        let difference = [end[0] - start[0], end[1] - start[1]];
        let [dx, dy] = if difference.into_iter().all(f64::is_finite) {
            difference
        } else {
            [end[0] * 0.5 - start[0] * 0.5, end[1] * 0.5 - start[1] * 0.5]
        };
        let scale = dx.abs().max(dy.abs());
        if scale == 0.0 {
            return None;
        }
        // Only signed distances and their ratios are used. Scaling both
        // components by the same value leaves those ratios unchanged.
        let normal = Transform2D::from_coefficients([dx / scale, 0.0, dy / scale, 0.0, 0.0, 0.0]);
        let anchors = stops
            .iter()
            .map(|stop| {
                let point = [
                    gradient_stop_coordinate(start[0], end[0], stop.offset),
                    gradient_stop_coordinate(start[1], end[1], stop.offset),
                ];
                DevicePaintAnchor::new(transform, point)
            })
            .collect();
        Some(Self {
            coordinates,
            kind: GradientKind::Linear { normal, anchors },
            stops,
            premultiplied,
        })
    }

    pub(super) fn centered_radial(
        coordinates: DevicePaintCoordinates,
        radius: f64,
        stops: &'a [GradientStop],
        premultiplied: bool,
    ) -> Self {
        Self {
            coordinates,
            kind: GradientKind::Radial {
                delta: [0.0; 2],
                start: 0.0,
                end: radius,
                scale: 1.0,
            },
            stops,
            premultiplied,
        }
    }

    pub(super) fn device_paint(
        &self,
        canvas: &mut Canvas<WGPURenderer>,
        bounds: Rect,
        limit: u32,
    ) -> Result<Option<(Paint, ImageId)>, String> {
        let Some(raster) = DevicePaintRaster::new(bounds, limit)? else {
            return Ok(None);
        };
        let [width, height] = raster.size;
        let mut rgba = Vec::new();
        rgba.try_reserve_exact(width as usize * height as usize)
            .map_err(|_| "cannot allocate Canvas device gradient".to_owned())?;
        for y in 0..height {
            for x in 0..width {
                rgba.push(self.sample(raster.pixel_center([x, y])));
            }
        }
        raster.upload(canvas, &rgba, true).map(Some)
    }

    fn sample(&self, position: [f64; 2]) -> RGBA8 {
        let sample = match &self.kind {
            GradientKind::Linear { normal, anchors } => {
                self.sample_linear(position, *normal, anchors)
            }
            GradientKind::Conic {
                direction: [cos, sin],
            } => {
                let [x, y] = self.coordinates.relative_point(position);
                // Rotate before atan2 to keep the side of the seam, even
                // when the angular difference is smaller than f64 precision
                // at the authored angle. Canvas uses a reversed ramp.
                let sine = cos.mul_add(y, -sin * x);
                let cosine = cos.mul_add(x, sin * y);
                let turn = sine.atan2(cosine) / TAU;
                self.sample_stops(if turn < 0.0 { -turn } else { 1.0 - turn }, true)
            }
            GradientKind::Radial {
                delta,
                start,
                end,
                scale,
            } => {
                let point = self.coordinates.scaled_relative_point(position, *scale);
                radial_fraction(point, *delta, *start, *end)
                    .and_then(|position| self.sample_stops(position, false))
            }
        };
        let Some(sample) = sample else {
            return RGBA8::new(0, 0, 0, 0);
        };
        let quantize = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
        RGBA8::new(
            quantize(sample.r * sample.a),
            quantize(sample.g * sample.a),
            quantize(sample.b * sample.a),
            quantize(sample.a),
        )
    }

    fn sample_stops(&self, position: f64, reversed: bool) -> Option<Color> {
        if !position.is_finite() {
            return None;
        }
        let index = self
            .stops
            .partition_point(|stop| stop.offset < position || !reversed && stop.offset == position);
        match (
            index.checked_sub(1).and_then(|i| self.stops.get(i)),
            self.stops.get(index),
        ) {
            (Some(left), Some(right)) => Some(interpolate_canvas_gradient(
                color(left.color),
                color(right.color),
                (position - left.offset) / (right.offset - left.offset),
                self.premultiplied,
            )),
            (Some(stop), None) | (None, Some(stop)) => Some(color(stop.color)),
            (None, None) => None,
        }
    }

    fn sample_linear(
        &self,
        target: [f64; 2],
        normal: Transform2D,
        anchors: &[DevicePaintAnchor],
    ) -> Option<Color> {
        use xrack_runtime::{Length, Vector2D};

        let point = self.coordinates.canvas_point(target);
        let [nx, _, ny, _, _, _] = normal.coefficients();
        let distance = |anchor, scale| {
            let [x, y] = self.coordinates.relative_to(point, anchor, scale);
            // Ignore an unused coordinate even if the inverse map on that
            // axis was outside the range of f64.
            let x = if nx == 0.0 { 0.0 } else { x };
            let y = if ny == 0.0 { 0.0 } else { y };
            normal.map_vector(Vector2D::new(Length(x), Length(y))).x.0
        };
        // Compare to each stop's own anchor, so a visible step survives
        // even when the total ramp cannot be represented in device pixels.
        let index = anchors.partition_point(|anchor| {
            let mut displacement = distance(*anchor, 1.0);
            if !displacement.is_finite() {
                displacement = distance(*anchor, 0.25);
            }
            displacement >= 0.0
        });
        let Some(left) = index.checked_sub(1) else {
            return self.stops.first().map(|stop| color(stop.color));
        };
        let Some(right_anchor) = anchors.get(index) else {
            return self.stops.last().map(|stop| color(stop.color));
        };
        let mut from_left = distance(anchors[left], 1.0);
        let mut from_right = -distance(*right_anchor, 1.0);
        if !from_left.is_finite() || !from_right.is_finite() {
            from_left = distance(anchors[left], 0.25);
            from_right = -distance(*right_anchor, 0.25);
        }
        if !from_left.is_finite() || !from_right.is_finite() {
            return None;
        }
        let scale = from_left.max(from_right);
        if scale <= 0.0 {
            return Some(color(self.stops[left].color));
        }
        let from_left = (from_left / scale).max(0.0);
        let from_right = (from_right / scale).max(0.0);
        Some(interpolate_canvas_gradient(
            color(self.stops[left].color),
            color(self.stops[index].color),
            from_left / (from_left + from_right),
            self.premultiplied,
        ))
    }
}

fn gradient_stop_coordinate(start: f64, end: f64, offset: f64) -> f64 {
    let span = end - start;
    if !span.is_finite() {
        start.mul_add(1.0 - offset, end * offset)
    } else if offset <= 0.5 {
        span.mul_add(offset, start)
    } else {
        (-span).mul_add(1.0 - offset, end)
    }
}

/// Two independently centered circles use |point - t * delta| = start + t * dr.
fn radial_fraction([x, y]: [f64; 2], [dx, dy]: [f64; 2], start: f64, end: f64) -> Option<f64> {
    if [dx, dy] == [0.0, 0.0] {
        if start == end {
            return Some(1.0);
        }
        return Some(((x.hypot(y) - start) / (end - start)).clamp(0.0, 1.0));
    }
    let scale = [x.abs(), y.abs(), dx.abs(), dy.abs(), start, end]
        .into_iter()
        .fold(0.0, f64::max);
    if !scale.is_finite() {
        return None;
    }
    let [x, y, dx, dy, start, end] = [x, y, dx, dy, start, end].map(|value| value / scale);
    let dr = end - start;
    let delta_squared = dx * dx + dy * dy;
    let a = delta_squared - dr * dr;
    let b = x * dx + y * dy + start * dr;
    let c = x * x + y * y - start * start;
    let covers = |t: f64| t.is_finite() && start + t * dr >= 0.0;
    let t = if a.abs() <= 1e-4 * delta_squared.max(dr * dr) {
        if b == 0.0 {
            return None;
        }
        let t = c / (2.0 * b);
        covers(t).then_some(t)?
    } else {
        let discriminant = b.mul_add(b, -a * c);
        if a > 0.0 && discriminant < 0.0 {
            return None;
        }
        let q = b + discriminant.max(0.0).sqrt().copysign(b);
        let first = q / a;
        let second = if q == 0.0 { first } else { c / q };
        [first, second]
            .into_iter()
            .filter(|&t| covers(t))
            .reduce(f64::max)?
    };
    Some(t.clamp(0.0, 1.0))
}
