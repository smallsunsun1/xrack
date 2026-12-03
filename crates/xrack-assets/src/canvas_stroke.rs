use super::{canvas_point_near_chord, map_canvas_point, split_canvas_curve};
use resvg::tiny_skia::{Path, PathBuilder};
use svgtypes::SimplePathSegment;
use xrack_runtime::{Transform2D, canvas_clip_line};

type Point = [f64; 2];

/// The visible pieces of an authored contour, retaining its dash seam.
#[doc(hidden)]
pub struct CanvasStrokeContour {
    pub runs: Vec<CanvasStrokeRun>,
    pub joins_seam: bool,
}

/// A visible stroke run. Dashed curves retain the metric of each flattened
/// span separately from its clipped position in drawing space.
#[doc(hidden)]
pub struct CanvasStrokeRun {
    pub path: Path,
    pub phase: f64,
    pub metric_length: f64,
    pub joins_previous: bool,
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
) -> Result<Vec<CanvasStrokeContour>, String> {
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
        at_origin: true,
        pending: PendingStroke::default(),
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
    at_origin: bool,
    pending: PendingStroke,
    runs: Vec<PendingStroke>,
    output: Vec<CanvasStrokeContour>,
}

#[derive(Default)]
struct PendingStroke {
    points: Vec<Point>,
    phase: f64,
    metric_length: f64,
    joins_previous: bool,
    starts_at_origin: bool,
    reaches_end: bool,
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
                self.at_origin = false;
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
        if let Some([first, last]) = canvas_clip_line(device, self.bounds)? {
            let a = map_canvas_point(self.inverse, first);
            let b = map_canvas_point(self.inverse, last);
            let joins_previous = self.pending.reaches_end
                && first == device[0]
                && self.pending.points.last() == Some(&a);
            if !joins_previous || self.period > 0.0 {
                self.flush();
                self.pending.joins_previous = joins_previous;
                self.pending.starts_at_origin = self.at_origin && first == device[0];
                self.pending.points.push(a);
                if self.period > 0.0 {
                    let chord = distance(metric[0], metric[1]);
                    let from = map_canvas_point(self.local_to_stroke, a);
                    let to = map_canvas_point(self.local_to_stroke, b);
                    self.pending.phase = self.phase;
                    self.pending.metric_length = if first == device[0] && last == device[1] {
                        length
                    } else if chord > 0.0 {
                        length * (distance(from, to) / chord).min(1.0)
                    } else {
                        0.0
                    };
                    if first != device[0] && chord > 0.0 {
                        let [x, y] = [metric[1][0] - metric[0][0], metric[1][1] - metric[0][1]];
                        // Reduce the endpoints separately to retain the
                        // visible offset after a distant offscreen prefix.
                        let projected = |p: Point| {
                            (p[0] * (x / chord)).rem_euclid(self.period)
                                + (p[1] * (y / chord)).rem_euclid(self.period)
                        };
                        self.pending.phase = (self.phase + projected(from) - projected(metric[0]))
                            .rem_euclid(self.period);
                    }
                }
            }
            self.pending.points.push(b);
            self.pending.reaches_end = last == device[1];
        } else if device[0] != device[1] {
            self.flush();
        }
        self.at_origin &= length == 0.0 && device[0] == device[1];
        self.advance(length);
        Ok(())
    }

    fn advance(&mut self, length: f64) {
        if self.period > 0.0 {
            self.phase = (self.phase + length.rem_euclid(self.period)).rem_euclid(self.period);
        }
    }

    fn flush(&mut self) {
        let pending = std::mem::take(&mut self.pending);
        if pending.points.len() >= 2 {
            self.runs.push(pending);
        }
    }

    fn finish_contour(&mut self, closed: bool) -> Result<(), String> {
        let reaches_end = self.pending.reaches_end;
        self.flush();
        let joins_seam =
            closed && reaches_end && self.runs.first().is_some_and(|run| run.starts_at_origin);
        if joins_seam
            && self.period == 0.0
            && self.runs.len() > 1
            && let Some(mut last) = self.runs.pop()
        {
            last.points.pop();
            last.points.append(&mut self.runs[0].points);
            self.runs[0].points = last.points;
        }
        let mut runs = Vec::with_capacity(self.runs.len());
        let mut previous = false;
        for PendingStroke {
            mut points,
            phase,
            metric_length,
            joins_previous,
            ..
        } in self.runs.drain(..)
        {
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
                runs.push(CanvasStrokeRun {
                    path,
                    phase,
                    metric_length,
                    joins_previous: previous && joins_previous,
                });
                previous = true;
            } else {
                previous = false;
            }
        }
        if !runs.is_empty() {
            self.output.push(CanvasStrokeContour {
                runs,
                joins_seam: joins_seam && previous,
            });
        }
        self.phase = 0.0;
        self.at_origin = true;
        Ok(())
    }
}

fn outside_bounds(points: &[Point], bounds: [f64; 4]) -> bool {
    (0..2).any(|axis| {
        points.iter().all(|p| p[axis] < bounds[axis])
            || points.iter().all(|p| p[axis] > bounds[axis + 2])
    })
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
            let [contour] = runs.as_slice() else {
                panic!("expected one clipped stroke contour");
            };
            let [run] = contour.runs.as_slice() else {
                panic!("expected one clipped stroke run");
            };
            assert!((run.phase - phase).abs() < 1e-6);
            assert_eq!(run.path.bounds().left(), -4.0);
            assert_eq!(run.path.bounds().right(), 100.0);
        }
    }
}
