use super::interpolate_canvas_gradient;
use crate::{
    color,
    image::{DevicePaintCoordinates, DevicePaintRaster},
};
use rgb::RGBA8;
use std::f64::consts::TAU;
use xrack_layout::Rect;
use xrack_painter::{Canvas, ImageId, Paint, renderer::WGPURenderer};
use xrack_runtime::{CanvasPaintData, GradientStop, Transform2D};

pub(super) struct ProjectedGradient<'a> {
    coordinates: DevicePaintCoordinates,
    kind: GradientKind,
    stops: &'a [GradientStop],
}

enum GradientKind {
    Conic {
        direction: [f64; 2],
    },
    Radial {
        delta: [f64; 2],
        start: f64,
        end: f64,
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
            GradientKind::Radial {
                delta: [paint.end_x.0 - paint.x.0, paint.end_y.0 - paint.y.0],
                start: paint.inner_radius.0.max(0.0),
                end: paint.outer_radius.0.max(0.0),
            }
        };
        Self {
            coordinates,
            kind,
            stops,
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
        let [x, y] = self.coordinates.relative_point(position);
        let position = match self.kind {
            GradientKind::Conic {
                direction: [cos, sin],
            } => {
                // Rotate before atan2 to keep the side of the seam, even
                // when the angular difference is smaller than f64 precision
                // at the authored angle. Canvas uses a reversed ramp.
                let sine = cos.mul_add(y, -sin * x);
                let cosine = cos.mul_add(x, sin * y);
                let turn = sine.atan2(cosine) / TAU;
                Some(if turn < 0.0 { -turn } else { 1.0 - turn })
            }
            GradientKind::Radial { delta, start, end } => {
                radial_fraction([x, y], delta, start, end)
            }
        };
        let Some(position) = position.filter(|position| position.is_finite()) else {
            return RGBA8::new(0, 0, 0, 0);
        };
        let reversed = matches!(self.kind, GradientKind::Conic { .. });
        let index = self
            .stops
            .partition_point(|stop| stop.offset < position || !reversed && stop.offset == position);
        let sample = match (
            index.checked_sub(1).and_then(|i| self.stops.get(i)),
            self.stops.get(index),
        ) {
            (Some(left), Some(right)) => interpolate_canvas_gradient(
                color(left.color),
                color(right.color),
                (position - left.offset) / (right.offset - left.offset),
            ),
            (Some(stop), None) | (None, Some(stop)) => color(stop.color),
            (None, None) => return RGBA8::new(0, 0, 0, 0),
        };
        let quantize = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
        RGBA8::new(
            quantize(sample.r * sample.a),
            quantize(sample.g * sample.a),
            quantize(sample.b * sample.a),
            quantize(sample.a),
        )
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
