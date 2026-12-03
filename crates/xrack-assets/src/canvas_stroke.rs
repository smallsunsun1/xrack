use super::{
    canvas_clip_intersection, canvas_point_near_chord, map_canvas_point, split_canvas_curve,
};
use resvg::tiny_skia::{Path, PathBuilder};
use svgtypes::SimplePathSegment;
use xrack_runtime::Transform2D;

type Point = [f64; 2];

/// A visible run and its distance from the original contour start, reduced
/// modulo the dash period. Joins are retained for solid strokes.
#[doc(hidden)]
pub struct CanvasStrokeRun {
    pub path: Path,
    pub phase: f64,
}

/// Find visible runs before converting path geometry to f32. The device
/// bounds must already include the maximum reach of the stroke and its shadow.
#[doc(hidden)]
pub fn clip_canvas_stroke(
    commands: &str,
    local_to_device: Transform2D,
    bounds: [f64; 4],
    local_to_stroke: Transform2D,
    period: f64,
) -> Result<Vec<CanvasStrokeRun>, String> {
    let inverse = local_to_device
        .inverse()
        .ok_or("cannot invert the Canvas stroke transform")?;
    let mut builder = StrokeClipper {
        local_to_device,
        local_to_stroke,
        inverse,
        bounds,
        period,
        phase: 0.0,
        pending: Vec::new(),
        pending_phase: 0.0,
        runs: Vec::new(),
        output: Vec::new(),
    };
    let mut start = [0.0; 2];
    let mut last = start;
    for segment in xrack_runtime::canvas_path_segments(commands, Transform2D::IDENTITY) {
        match segment.map_err(|error| error.to_string())? {
            SimplePathSegment::MoveTo { x, y } => {
                builder.finish_contour(false)?;
                start = [x, y];
                last = start;
            }
            SimplePathSegment::LineTo { x, y } => {
                builder.line(last, [x, y])?;
                last = [x, y];
            }
            SimplePathSegment::Quadratic { x1, y1, x, y } => {
                builder.curve([last, [x1, y1], [x, y]])?;
                last = [x, y];
            }
            SimplePathSegment::CurveTo {
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            } => {
                builder.curve([last, [x1, y1], [x2, y2], [x, y]])?;
                last = [x, y];
            }
            SimplePathSegment::ClosePath => {
                builder.line(last, start)?;
                builder.finish_contour(true)?;
                last = start;
            }
        }
    }
    builder.finish_contour(false)?;
    Ok(builder.output)
}

struct StrokeClipper {
    local_to_device: Transform2D,
    local_to_stroke: Transform2D,
    inverse: Transform2D,
    bounds: [f64; 4],
    period: f64,
    phase: f64,
    pending: Vec<Point>,
    pending_phase: f64,
    runs: Vec<(Vec<Point>, f64)>,
    output: Vec<CanvasStrokeRun>,
}

impl StrokeClipper {
    fn line(&mut self, a: Point, b: Point) -> Result<(), String> {
        let metric = [a, b].map(|p| map_canvas_point(self.local_to_stroke, p));
        let device = [a, b].map(|p| map_canvas_point(self.local_to_device, p));
        let length = distance(metric[0], metric[1]);
        self.span(device, metric, length)
    }

    fn curve<const N: usize>(&mut self, points: [Point; N]) -> Result<(), String> {
        let mut stack = vec![points];
        while let Some(points) = stack.pop() {
            let device = points.map(|p| map_canvas_point(self.local_to_device, p));
            let metric = points.map(|p| map_canvas_point(self.local_to_stroke, p));
            if !device
                .iter()
                .chain(&metric)
                .flatten()
                .all(|v| v.is_finite())
            {
                return Err("Canvas stroke coordinates must be finite in drawing space".to_owned());
            }
            if outside_bounds(&device, self.bounds) {
                self.flush();
                if self.period > 0.0 {
                    self.advance(curve_length(metric, self.period)?);
                }
                continue;
            }
            let first = device[0];
            let last = device[N - 1];
            let flat = device[1..N - 1]
                .iter()
                .all(|&p| canvas_point_near_chord(p, first, last));
            let chord = distance(metric[0], metric[N - 1]);
            let metric_error = control_length(&metric) - chord;
            if flat && (self.period == 0.0 || metric_error <= self.period * 0.0001) {
                let length = if self.period > 0.0 {
                    (control_length(&metric) + chord) * 0.5
                } else {
                    chord
                };
                self.span([first, last], [metric[0], metric[N - 1]], length)?;
            } else {
                let (left, right) = split_canvas_curve(points);
                if left == points || right == points {
                    return Err(
                        "Canvas stroke curve cannot be subdivided in drawing space".to_owned()
                    );
                }
                stack.push(right);
                stack.push(left);
            }
        }
        Ok(())
    }

    fn span(&mut self, device: [Point; 2], metric: [Point; 2], length: f64) -> Result<(), String> {
        if !device
            .iter()
            .chain(&metric)
            .flatten()
            .all(|v| v.is_finite())
            || !length.is_finite()
        {
            return Err("Canvas stroke coordinates must be finite in drawing space".to_owned());
        }
        if let Some([a, b]) = clip_segment(device, self.bounds)? {
            let a = map_canvas_point(self.inverse, a);
            let b = map_canvas_point(self.inverse, b);
            if self.pending.last() != Some(&a) || self.period > 0.0 {
                self.flush();
                self.pending_phase = if self.period > 0.0 {
                    let from = map_canvas_point(self.local_to_stroke, a);
                    let [x, y] = [metric[1][0] - metric[0][0], metric[1][1] - metric[0][1]];
                    let chord = x.hypot(y);
                    // Reduce the endpoints separately to preserve short offsets
                    // when a straight segment started far away from the viewport.
                    let projected = |p: Point| {
                        (p[0] * (x / chord)).rem_euclid(self.period)
                            + (p[1] * (y / chord)).rem_euclid(self.period)
                    };
                    (self.phase + projected(from) - projected(metric[0])).rem_euclid(self.period)
                } else {
                    0.0
                };
                self.pending.push(a);
            }
            self.pending.push(b);
        } else if device[0] != device[1] {
            self.flush();
        }
        self.advance(length);
        Ok(())
    }

    fn advance(&mut self, length: f64) {
        if self.period > 0.0 {
            self.phase = (self.phase + length.rem_euclid(self.period)).rem_euclid(self.period);
        }
    }

    fn flush(&mut self) {
        if self.pending.len() >= 2 {
            self.runs
                .push((std::mem::take(&mut self.pending), self.pending_phase));
        } else {
            self.pending.clear();
        }
    }

    fn finish_contour(&mut self, closed: bool) -> Result<(), String> {
        self.flush();
        if closed
            && self.period == 0.0
            && self.runs.len() > 1
            && self.runs.last().and_then(|(p, _)| p.last()) == self.runs[0].0.first()
            && let Some((mut last, _)) = self.runs.pop()
        {
            last.pop();
            last.append(&mut self.runs[0].0);
            self.runs[0].0 = last;
        }
        for (mut points, phase) in self.runs.drain(..) {
            let close = closed && self.period == 0.0 && points.first() == points.last();
            if close {
                points.pop();
            }
            let mut path = PathBuilder::new();
            for (index, [x, y]) in points.into_iter().enumerate() {
                let [x, y] = [x as f32, y as f32];
                if !x.is_finite() || !y.is_finite() {
                    return Err(
                        "Canvas clipped stroke is outside the floating-point range".to_owned()
                    );
                }
                if index == 0 {
                    path.move_to(x, y);
                } else {
                    path.line_to(x, y);
                }
            }
            if close {
                path.close();
            }
            if let Some(path) = path.finish() {
                self.output.push(CanvasStrokeRun { path, phase });
            }
        }
        self.phase = 0.0;
        Ok(())
    }
}

fn outside_bounds(points: &[Point], bounds: [f64; 4]) -> bool {
    (0..2).any(|axis| {
        points.iter().all(|p| p[axis] < bounds[axis])
            || points.iter().all(|p| p[axis] > bounds[axis + 2])
    })
}

fn clip_segment(
    [mut a, mut b]: [Point; 2],
    bounds: [f64; 4],
) -> Result<Option<[Point; 2]>, String> {
    for (axis, boundary, minimum) in [
        (0, bounds[0], true),
        (0, bounds[2], false),
        (1, bounds[1], true),
        (1, bounds[3], false),
    ] {
        let inside = |p: Point| {
            if minimum {
                p[axis] >= boundary
            } else {
                p[axis] <= boundary
            }
        };
        match (inside(a), inside(b)) {
            (false, false) => return Ok(None),
            (true, false) => b = canvas_clip_intersection(a, b, axis, boundary)?,
            (false, true) => a = canvas_clip_intersection(a, b, axis, boundary)?,
            (true, true) => {}
        }
    }
    Ok((a != b).then_some([a, b]))
}

fn distance(a: Point, b: Point) -> f64 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

fn control_length(points: &[Point]) -> f64 {
    points.windows(2).map(|p| distance(p[0], p[1])).sum()
}

// Integrate the speed of an offscreen curve without emitting every dash or
// flattening millions of pixels. Compare two subdivisions at each step.
fn curve_length<const N: usize>(points: [Point; N], period: f64) -> Result<f64, String> {
    let estimate = gauss_length(&points);
    let mut stack = vec![(points, estimate, period * 0.000001)];
    let mut total = 0.0;
    while let Some((points, whole, tolerance)) = stack.pop() {
        let (left, right) = split_canvas_curve(points);
        let a = gauss_length(&left);
        let b = gauss_length(&right);
        let sum = a + b;
        if !sum.is_finite() {
            return Err("Canvas stroke arc length is outside the floating-point range".to_owned());
        }
        if (sum - whole).abs() <= tolerance.max(sum * 16.0 * f64::EPSILON)
            || left == points
            || right == points
        {
            // Only the phase is needed for offscreen geometry.
            total = (total + sum.rem_euclid(period)).rem_euclid(period);
        } else {
            stack.push((right, b, tolerance * 0.5));
            stack.push((left, a, tolerance * 0.5));
        }
    }
    Ok(total)
}

fn gauss_length<const N: usize>(points: &[Point; N]) -> f64 {
    const SAMPLES: [(f64, f64); 5] = [
        (0.046910077030668, 0.118463442528095),
        (0.230765344947158, 0.239314335249683),
        (0.5, 0.284444444444444),
        (0.769234655052842, 0.239314335249683),
        (0.953089922969332, 0.118463442528095),
    ];
    let mut derivative = [[0.0; 2]; N];
    for i in 0..N - 1 {
        derivative[i] = [
            points[i + 1][0] - points[i][0],
            points[i + 1][1] - points[i][1],
        ];
    }
    SAMPLES
        .into_iter()
        .map(|(t, weight)| {
            let mut d = derivative;
            for level in 1..N - 1 {
                for i in 0..N - 1 - level {
                    d[i] = [
                        d[i + 1][0].mul_add(t, d[i][0] * (1.0 - t)),
                        d[i + 1][1].mul_add(t, d[i][1] * (1.0 - t)),
                    ];
                }
            }
            d[0][0].hypot(d[0][1]) * (weight * (N - 1) as f64)
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipped_stroke_phase_includes_offscreen_length() {
        let cases = [
            (
                "M -20000000 12 Q -20000024 12 -20000000 12 L 20000000 12",
                4.0,
            ),
            ("M -1e100 12 L 1e100 12", 12.0),
        ];
        for (commands, phase) in cases {
            let runs = clip_canvas_stroke(
                commands,
                Transform2D::IDENTITY,
                [-4.0, -4.0, 100.0, 52.0],
                Transform2D::IDENTITY,
                16.0,
            )
            .unwrap();
            let [run] = runs.as_slice() else {
                panic!("expected one clipped stroke run");
            };
            assert!((run.phase - phase).abs() < 1e-6);
            assert_eq!(run.path.bounds().left(), -4.0);
            assert_eq!(run.path.bounds().right(), 100.0);
        }
    }
}
