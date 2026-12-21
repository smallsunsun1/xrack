use std::{
    cell::{RefCell, RefMut},
    f32::consts::PI,
    slice,
};

use crate::geometry::{Position, Transform2D, Vector};
use rustybuzz::ttf_parser;

mod cache;
pub(crate) use cache::OutlineWidth;
pub use cache::PathCache;

// Length proportional to radius of a cubic bezier handle for 90deg arcs.
const KAPPA90: f32 = 0.552_284_8; // 0.552_284_749_3;

/// Specifies whether a shape is solid or a hole when adding it to a path.
///
/// The default value is `Solid`.
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Default)]
pub enum Solidity {
    /// The shape is solid (filled).
    #[default]
    Solid = 1,
    /// The shape is a hole (not filled).
    Hole = 2,
}

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum PackedVerb {
    MoveTo,
    LineTo,
    BezierTo,
    Solid,
    Hole,
    Close,
}

/// A verb describes how to interpret one or more points to continue the countour
/// of a [`Path`].
#[derive(Copy, Clone, Debug)]
pub enum Verb {
    /// Terminates the current sub-path and defines the new current point by the
    /// given x/y f32 coordinates.
    MoveTo(f32, f32),
    /// Describes that the contour of the path should continue as a line from the
    /// current point to the given x/y f32 coordinates.
    LineTo(f32, f32),
    /// Describes that the contour of the path should continue as a cubie bezier segment from the
    /// current point via two control points (as f32 pairs) to the point in the last f32 pair.
    BezierTo(f32, f32, f32, f32, f32, f32),
    /// Sets the current sub-path winding to be solid.
    Solid,
    /// Sets the current sub-path winding to be hole.
    Hole,
    /// Closes the current sub-path.
    Close,
}

impl Verb {
    fn num_coordinates(&self) -> usize {
        match *self {
            Self::MoveTo(..) => 1,
            Self::LineTo(..) => 1,
            Self::BezierTo(..) => 3,
            Self::Solid => 0,
            Self::Hole => 0,
            Self::Close => 0,
        }
    }

    fn from_packed(packed: &PackedVerb, coords: &[Position]) -> Self {
        match *packed {
            PackedVerb::MoveTo => Self::MoveTo(coords[0].x, coords[0].y),
            PackedVerb::LineTo => Self::LineTo(coords[0].x, coords[0].y),
            PackedVerb::BezierTo => Self::BezierTo(
                coords[0].x,
                coords[0].y,
                coords[1].x,
                coords[1].y,
                coords[2].x,
                coords[2].y,
            ),
            PackedVerb::Solid => Self::Solid,
            PackedVerb::Hole => Self::Hole,
            PackedVerb::Close => Self::Close,
        }
    }
}

/// The transform's cache key and the bits of the tolerances a [`PathCache`] was flattened with.
type CacheKey = (u64, u32, u32);

/// A collection of verbs (`move_to()`, `line_to()`, `bezier_to()`, etc.)
/// describing one or more contours.
///
/// A `Path` is `Send` but intentionally not `Sync`: the interior tessellation
/// cache uses a [`RefCell`], so sharing a `&Path` between threads is rejected
/// at compile time. Move (or clone) a `Path` into each thread instead.
///
/// ```compile_fail
/// let path = xrack_painter::Path::new();
/// std::thread::scope(|scope| {
///     // ERROR: `&Path` is not `Send` because `Path` is not `Sync`.
///     scope.spawn(|| path.is_empty());
/// });
/// ```
#[derive(Default, Clone, Debug)]
pub struct Path {
    verbs: Vec<PackedVerb>,
    coords: Vec<Position>,
    stroke_dots: Vec<StrokeDot>,
    last_pos: Position,
    dist_tol: f32,
    pub(crate) cache: RefCell<Option<(CacheKey, PathCache)>>,
}

/// The position and direction of a zero-length dash, before applying its caps.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct StrokeDot {
    pub position: [f32; 2],
    pub tangent: [f32; 2],
}

impl Path {
    /// Creates a new empty path with a distance tolerance of 0.01.
    pub fn new() -> Self {
        Self {
            dist_tol: 0.01,
            ..Default::default()
        }
    }

    /// Returns the memory size in bytes used by the path.
    pub fn size(&self) -> usize {
        std::mem::size_of::<PackedVerb>() * self.verbs.len()
            + std::mem::size_of::<f32>() * self.coords.len()
            + std::mem::size_of_val(self.stroke_dots.as_slice())
    }

    /// Checks if the path has neither outline verbs nor stroke points.
    pub fn is_empty(&self) -> bool {
        self.verbs.is_empty() && self.stroke_dots.is_empty()
    }

    #[doc(hidden)]
    pub fn stroke_dots(&self) -> &[StrokeDot] {
        &self.stroke_dots
    }

    #[doc(hidden)]
    pub fn add_stroke_dot(&mut self, dot: StrokeDot) {
        self.stroke_dots.push(dot);
        *self.cache.get_mut() = None;
    }

    /// How many verbs the path has.
    pub(crate) fn verb_count(&self) -> usize {
        self.verbs.len()
    }

    /// The path's verbs and coordinates, bit for bit, onto `words`: what
    /// tells it from another path without flattening either.
    pub(crate) fn words(&self, words: &mut Vec<u32>) {
        words.extend([self.verbs.len() as u32, self.coords.len() as u32]);
        words.extend(self.verbs.iter().map(|verb| *verb as u32));
        words.extend(
            self.coords
                .iter()
                .flat_map(|at| [at.x.to_bits(), at.y.to_bits()]),
        );
    }

    /// Sets the distance tolerance used for path operations.
    pub fn set_distance_tolerance(&mut self, value: f32) {
        self.dist_tol = value;
    }

    /// Returns an iterator over the path's verbs.
    pub fn verbs(&self) -> PathIter<'_> {
        PathIter {
            verbs: self.verbs.iter(),
            coords: &self.coords,
        }
    }

    #[expect(
        clippy::expect_used,
        reason = "The path cache is populated above before it is borrowed."
    )]
    pub(crate) fn cache<'a>(
        &'a self,
        transform: &Transform2D,
        tess_tol: f32,
        dist_tol: f32,
    ) -> RefMut<'a, PathCache> {
        // The path cache saves a flattened and transformed version of the path. If client code calls
        // (fill|stroke)_path repeatedly with the same Path under the same transform circumstances then it will be
        // retrieved from cache. I'm not sure if transform.cache_key() is actually good enough for this
        // and if it will produce the correct cache keys under different float edge cases.

        // Canvas::set_size() sets the tolerances from the device pixel ratio, so a path drawn again after the ratio
        // changes is flattened again, even under the same transform.
        let key = (
            transform.cache_key(),
            tess_tol.to_bits(),
            dist_tol.to_bits(),
        );

        // this shouldn't need a bool once non lexic lifetimes are stable
        let needs_rebuild = if let Some((cache_key, _cache)) = &*self.cache.borrow() {
            key != *cache_key
        } else {
            true
        };

        if needs_rebuild {
            let mut path_cache = PathCache::new(self.verbs(), transform, tess_tol, dist_tol);
            path_cache.add_stroke_dots(&self.stroke_dots, transform);
            *self.cache.borrow_mut() = Some((key, path_cache));
        }

        RefMut::map(self.cache.borrow_mut(), |cache| {
            &mut cache
                .as_mut()
                .expect("The path cache is populated above before it is borrowed.")
                .1
        })
    }

    pub(crate) fn stroke_cache(
        &self,
        transform: &Transform2D,
        tess_tol: f32,
        dist_tol: f32,
    ) -> RefMut<'_, PathCache> {
        RefMut::map(self.cache(transform, tess_tol, dist_tol), |cache| {
            cache.stroke_outline(
                self.verbs(),
                &self.stroke_dots,
                transform,
                tess_tol,
                dist_tol,
            )
        })
    }

    /// Returns a path containing only the visible segments of this path when
    /// stroked with the given dash pattern and offset.
    ///
    /// Empty patterns, patterns whose entries sum to zero, and patterns with
    /// non-finite or negative entries return this path unchanged. Odd-length
    /// patterns are repeated once, matching SVG and Canvas 2D behavior.
    pub fn dashed(&self, dash: &[f32], offset: f32) -> Self {
        self.dashed_with_tolerance(dash, offset, self.dist_tol)
    }

    pub(crate) fn dashed_with_tolerance(&self, dash: &[f32], offset: f32, tess_tol: f32) -> Self {
        let dash = normalize_dash_pattern(dash);
        if dash.is_empty() {
            return self.clone();
        }

        let initial = DashCursor::new(&dash, f64::from(offset));
        // Keep the original curves when no dash can cut them. Replacing a
        // complete curve with a polyline changes its antialiased coverage.
        if initial.drawing() && self.fits_inside_dash(initial.remaining, initial.starts_at_cut) {
            return self.clone();
        }

        let mut dashed = Self::new();
        dashed.dist_tol = self.dist_tol;
        let mut ink = DashedContour::default();
        for contour in self.flattened_contours(tess_tol, self.dist_tol) {
            let mut cursor = initial.clone();
            let closing = if contour.closed {
                contour
                    .points
                    .last()
                    .zip(contour.points.first())
                    .filter(|(last, first)| last.x != first.x || last.y != first.y)
                    .map(|(&last, &first)| [last, first])
            } else {
                None
            };
            let edge_count =
                contour.points.len().saturating_sub(1) + usize::from(closing.is_some());
            let edges = contour
                .points
                .windows(2)
                .map(|edge| [edge[0], edge[1]])
                .chain(closing);
            for (index, [start, end]) in edges.enumerate() {
                let length = dash_segment_length(start, end);
                dash_line_segment(
                    &mut ink,
                    [start, end],
                    length,
                    &mut cursor,
                    index == 0 && !initial.starts_at_cut,
                    index + 1 == edge_count,
                );
            }
            ink.emit(&mut dashed, contour.closed);
        }
        dashed
    }

    /// Make a dashed outline from visible spans with precomputed metric phases.
    #[doc(hidden)]
    pub fn dashed_clipped_segments(
        segments: impl IntoIterator<Item = ClippedDashSegment>,
        dash: &[f32],
        offset: f32,
        joins_seam: bool,
    ) -> Self {
        let dash = normalize_dash_pattern(dash);
        let mut ink = DashedContour::default();
        let mut path = Self::new();
        let mut segments = segments.into_iter().enumerate().peekable();
        while let Some((index, segment)) = segments.next() {
            let [[x0, y0], [x1, y1]] = segment.endpoints;
            let (start, end) = (Position { x: x0, y: y0 }, Position { x: x1, y: y1 });
            if !segment.joins_previous {
                ink.open = false;
            }
            if dash.is_empty() {
                ink.add(start, end, index == 0);
            } else {
                let mut cursor = DashCursor::new(&dash, f64::from(offset) + segment.phase);
                let at_origin = index == 0 && !cursor.starts_at_cut;
                let at_end = segments.peek().is_none_or(|(_, next)| !next.joins_previous);
                dash_line_segment(
                    &mut ink,
                    [start, end],
                    segment.length,
                    &mut cursor,
                    at_origin,
                    at_end,
                );
            }
        }
        ink.emit(&mut path, joins_seam);
        path
    }

    fn fits_inside_dash(&self, dash_length: f64, starts_at_cut: bool) -> bool {
        let mut start = Position::default();
        let mut previous = start;
        let mut remaining = dash_length;
        for verb in self.verbs() {
            let (next, length) = match verb {
                Verb::MoveTo(x, y) => {
                    start = Position { x, y };
                    previous = start;
                    remaining = dash_length;
                    continue;
                }
                Verb::LineTo(x, y) => {
                    let end = Position { x, y };
                    (end, dash_segment_length(previous, end))
                }
                Verb::BezierTo(x1, y1, x2, y2, x, y) => {
                    let [a, b, end] = [
                        Position { x: x1, y: y1 },
                        Position { x: x2, y: y2 },
                        Position { x, y },
                    ];
                    // The control polygon bounds the length from above.
                    (
                        end,
                        dash_segment_length(previous, a)
                            + dash_segment_length(a, b)
                            + dash_segment_length(b, end),
                    )
                }
                Verb::Close => {
                    if starts_at_cut {
                        return false;
                    }
                    (start, dash_segment_length(previous, start))
                }
                Verb::Solid | Verb::Hole => continue,
            };
            remaining -= length;
            if !remaining.is_finite() || remaining <= 0.0 {
                return false;
            }
            previous = next;
        }
        true
    }

    fn flattened_contours(&self, tess_tol: f32, dist_tol: f32) -> Vec<FlattenedContour> {
        let mut contours = Vec::new();
        let mut current = FlattenedContour::default();
        let mut current_pos = Position::default();
        let mut first_pos = None;

        let finish_current = |contours: &mut Vec<FlattenedContour>,
                              current: &mut FlattenedContour| {
            if current.points.len() >= 2 {
                contours.push(std::mem::take(current));
            } else {
                current.points.clear();
                current.closed = false;
            }
        };

        for verb in self.verbs() {
            match verb {
                Verb::MoveTo(x, y) => {
                    finish_current(&mut contours, &mut current);
                    current_pos = Position { x, y };
                    first_pos = Some(current_pos);
                    current.points.push(current_pos);
                }
                Verb::LineTo(x, y) => {
                    current_pos = Position { x, y };
                    push_flattened_point(&mut current.points, current_pos, dist_tol);
                }
                Verb::BezierTo(c1x, c1y, c2x, c2y, x, y) => {
                    // A cubic whose four points coincide is the point it starts from, as
                    // `PathCache::new` takes it: its chord is zero, so it would fail the
                    // flatness test to the depth limit.
                    let start = (current_pos.x, current_pos.y);
                    if [(x, y), (c1x, c1y), (c2x, c2y)] == [start; 3] {
                        continue;
                    }
                    let c1 = Position { x: c1x, y: c1y };
                    let c2 = Position { x: c2x, y: c2y };
                    let end = Position { x, y };
                    flatten_bezier(
                        &mut current.points,
                        current_pos,
                        c1,
                        c2,
                        end,
                        0,
                        tess_tol,
                        dist_tol,
                    );
                    current_pos = end;
                }
                Verb::Close => {
                    if let Some(first) = first_pos {
                        current.closed = true;
                        current_pos = first;
                    }
                }
                Verb::Solid | Verb::Hole => {}
            }
        }

        finish_current(&mut contours, &mut current);
        contours
    }

    // Path funcs

    /// Starts a new sub-path with the specified point as the first point.
    pub fn move_to(&mut self, x: f32, y: f32) {
        self.append(&[PackedVerb::MoveTo], &[Position { x, y }]);
    }

    /// Adds a line segment from the last point in the path to the specified point.
    pub fn line_to(&mut self, x: f32, y: f32) {
        self.append(&[PackedVerb::LineTo], &[Position { x, y }]);
    }

    /// Adds a cubic bezier segment from the last point in the path via two control points to the specified point.
    pub fn bezier_to(&mut self, c1x: f32, c1y: f32, c2x: f32, c2y: f32, x: f32, y: f32) {
        self.append(
            &[PackedVerb::BezierTo],
            &[
                Position { x: c1x, y: c1y },
                Position { x: c2x, y: c2y },
                Position { x, y },
            ],
        );
    }

    /// Adds a quadratic bezier segment from the last point in the path via a control point to the specified point.
    pub fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let pos0 = self.last_pos;
        let cpos = Position { x: cx, y: cy };
        let pos = Position { x, y };
        let pos1 = pos0 + (cpos - pos0) * (2.0 / 3.0);
        let pos2 = pos + (cpos - pos) * (2.0 / 3.0);

        self.append(&[PackedVerb::BezierTo], &[pos1, pos2, pos]);
    }

    /// Closes the current sub-path with a line segment.
    pub fn close(&mut self) {
        self.append(&[PackedVerb::Close], &[]);
    }

    /// Sets the current sub-path winding, see [`Solidity`].
    pub fn solidity(&mut self, solidity: Solidity) {
        match solidity {
            Solidity::Solid => self.append(&[PackedVerb::Solid], &[]),
            Solidity::Hole => self.append(&[PackedVerb::Hole], &[]),
        }
    }

    /// Creates new circle arc shaped sub-path. The arc center is at `cx`,`cy`, the arc radius is `r`,
    /// and the arc is drawn from angle `a0` to `a1`, and swept in direction `dir` (Winding)
    /// Angles are specified in radians.
    pub fn arc(&mut self, cx: f32, cy: f32, r: f32, a0: f32, a1: f32, dir: Solidity) {
        let cpos = Position { x: cx, y: cy };

        let mut da = a1 - a0;

        if dir == Solidity::Hole {
            if da.abs() >= PI * 2.0 {
                da = PI * 2.0;
            } else {
                while da < 0.0 {
                    da += PI * 2.0
                }
            }
        } else if da.abs() >= PI * 2.0 {
            da = -PI * 2.0;
        } else {
            while da > 0.0 {
                da -= PI * 2.0
            }
        }

        // Split arc into max 90 degree segments.
        let ndivs = ((da.abs() / (PI * 0.5) + 0.5) as i32).clamp(1, 5);
        let hda = (da / ndivs as f32) / 2.0;
        // 4/3 * tan(hda/2), the same value as 4/3 * (1 - cos hda) / sin hda by
        // the half-angle identity, but defined where that form is not: a sweep
        // of zero leaves both parts of the quotient at zero and yields NaN,
        // which then spreads through every control point of the shape. The
        // tangent form also keeps its accuracy for very short segments, where
        // 1 - cos hda loses all of its significant bits.
        let mut kappa = (4.0 / 3.0 * (hda / 2.0).tan()).abs();

        let mut commands = Vec::with_capacity(ndivs as usize);
        let mut coords = Vec::with_capacity(ndivs as usize);

        if dir == Solidity::Solid {
            kappa = -kappa;
        }

        let (mut ppos, mut ptanpos) = (Position { x: 0.0, y: 0.0 }, Vector::zero());

        for i in 0..=ndivs {
            let a = a0 + da * (i as f32 / ndivs as f32);
            let dpos = Vector::from_angle(a);
            let pos = cpos + dpos * r;
            let tanpos = -dpos.orthogonal() * r * kappa;

            if i == 0 {
                let first_move = if self.verbs.is_empty() {
                    PackedVerb::MoveTo
                } else {
                    PackedVerb::LineTo
                };

                commands.push(first_move);
                coords.extend_from_slice(&[pos]);
            } else {
                commands.push(PackedVerb::BezierTo);
                let pos1 = ppos + ptanpos;
                let pos2 = pos - tanpos;
                coords.extend_from_slice(&[pos1, pos2, pos]);
            }

            ppos = pos;
            ptanpos = tanpos;
        }

        self.append(&commands, &coords);
    }

    /// Adds an arc segment at the corner defined by the last path point and two specified points.
    pub fn arc_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, radius: f32) {
        if self.verbs.is_empty() {
            return;
        }

        let pos0 = self.last_pos;
        let pos1 = Position { x: x1, y: y1 };
        let pos2 = Position { x: x2, y: y2 };

        // Handle degenerate cases.
        if Position::equals(pos0, pos1, self.dist_tol)
            || Position::equals(pos1, pos2, self.dist_tol)
            || Position::segment_distance(pos1, pos0, pos2) < self.dist_tol * self.dist_tol
            || radius < self.dist_tol
        {
            // The corner cannot be rounded, so the line to it is the whole
            // segment. Falling through would append a second, meaningless arc
            // built from vectors that are about to be normalized to nothing.
            return self.line_to(pos1.x, pos1.y);
        }

        let mut dpos0 = pos0 - pos1;
        let mut dpos1 = pos2 - pos1;

        dpos0.normalize();
        dpos1.normalize();

        let a = dpos0.dot(dpos1).acos();
        let d = radius / (a / 2.0).tan();

        if d > 10000.0 {
            return self.line_to(pos1.x, pos1.y);
        }

        let (cpos, a0, a1, dir);

        if dpos0.cross(dpos1) > 0.0 {
            cpos = pos1 + dpos0 * d + dpos0.orthogonal() * radius;
            a0 = dpos0.angle();
            a1 = (-dpos1).angle();
            dir = Solidity::Hole;
        } else {
            cpos = pos1 + dpos0 * d - dpos0.orthogonal() * radius;
            a0 = (-dpos0).angle();
            a1 = dpos1.angle();
            dir = Solidity::Solid;
        }

        self.arc(cpos.x, cpos.y, radius, a0 + PI / 2.0, a1 + PI / 2.0, dir);
    }

    /// Adds an SVG elliptical arc (the path data `A`/`a` command) from the
    /// current point to (`x`, `y`), emitting cubic bezier segments.
    ///
    /// `rx`/`ry` are the ellipse radii, `x_axis_rotation` is the rotation of the
    /// ellipse's x-axis relative to the current coordinate system **in radians**
    /// (the SVG attribute is in degrees), `large_arc` selects the larger of the
    /// two possible arc sweeps, and `sweep` selects the positive-angle
    /// (clockwise in SVG's y-down system) direction.
    ///
    /// If the path is empty the arc starts from the origin, matching how the
    /// other arc builders treat an empty current point. Following the W3C SVG
    /// implementation notes (section F.6): identical start/end points omit the
    /// arc, a zero radius degrades to a straight line, negative radii use their
    /// absolute value, and radii too small to span the endpoints are scaled up.
    // The seven parameters mirror the SVG path arc command `A rx ry
    // x-axis-rotation large-arc-flag sweep-flag x y` one-to-one, so the count is
    // fixed by the spec rather than a design choice.
    #[allow(clippy::too_many_arguments)]
    pub fn svg_arc_to(
        &mut self,
        rx: f32,
        ry: f32,
        x_axis_rotation: f32,
        large_arc: bool,
        sweep: bool,
        x: f32,
        y: f32,
    ) {
        // The HTML Canvas path primitives (`ellipse()`, `arc()`, `arcTo()`)
        // return early without changing the path "if any of the arguments are
        // infinite or NaN"; apply the same rule here so a single bad value
        // cannot poison every later coordinate derived from the current point.
        if !rx.is_finite()
            || !ry.is_finite()
            || !x_axis_rotation.is_finite()
            || !x.is_finite()
            || !y.is_finite()
        {
            return;
        }

        let start = if self.verbs.is_empty() {
            let origin = Position { x: 0.0, y: 0.0 };
            self.move_to(origin.x, origin.y);
            origin
        } else {
            self.last_pos
        };
        let end = Position { x, y };

        // F.6.2: identical endpoints omit the arc entirely.
        if start.x == end.x && start.y == end.y {
            return;
        }

        // F.6.6 step 1 / F.6.2: a zero radius degrades to a straight line.
        // F.6.2: negative radii drop their sign.
        //
        // The endpoint-to-center conversion below runs in f64: the squared
        // terms of F.6.6's lambda and the F.6.5.2 quotient overflow f32's
        // exponent range long before the resulting arc geometry itself leaves
        // f32 range (e.g. lambda for rx = 1e-30 radii that merely need to be
        // scaled up, or (1e30)^2 midpoint terms for large translations).
        // Reference SVG arc implementations (resvg via kurbo, Batik) perform
        // this conversion in f64 for the same reason.
        let mut rx = f64::from(rx).abs();
        let mut ry = f64::from(ry).abs();
        if rx == 0.0 || ry == 0.0 {
            self.line_to(end.x, end.y);
            return;
        }

        let (sin_phi, cos_phi) = f64::from(x_axis_rotation).sin_cos();

        // F.6.5.1: midpoint translation followed by rotation by -phi.
        let dx2 = (f64::from(start.x) - f64::from(end.x)) * 0.5;
        let dy2 = (f64::from(start.y) - f64::from(end.y)) * 0.5;
        let x1p = cos_phi * dx2 + sin_phi * dy2;
        let y1p = -sin_phi * dx2 + cos_phi * dy2;

        // F.6.6 step 3: scale the radii up if they cannot span the endpoints.
        let lambda = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
        if lambda > 1.0 {
            let s = lambda.sqrt();
            rx *= s;
            ry *= s;
        }

        // F.6.5.2: center in the rotated/translated frame.
        let rx2 = rx * rx;
        let ry2 = ry * ry;
        let x1p2 = x1p * x1p;
        let y1p2 = y1p * y1p;
        let numerator = (rx2 * ry2 - rx2 * y1p2 - ry2 * x1p2).max(0.0);
        let denominator = rx2 * y1p2 + ry2 * x1p2;
        let mut coef = (numerator / denominator).sqrt();
        // The sign is positive when the flags differ, negative when they match.
        if large_arc == sweep {
            coef = -coef;
        }
        let cxp = coef * (rx * y1p / ry);
        let cyp = coef * -(ry * x1p / rx);

        // F.6.5.3: transform the center back to the original frame.
        let cx = cos_phi * cxp - sin_phi * cyp + (f64::from(start.x) + f64::from(end.x)) * 0.5;
        let cy = sin_phi * cxp + cos_phi * cyp + (f64::from(start.y) + f64::from(end.y)) * 0.5;

        // F.6.5.5 / F.6.5.6: starting angle and swept angle via the angle helper.
        let ux = (x1p - cxp) / rx;
        let uy = (y1p - cyp) / ry;
        let vx = (-x1p - cxp) / rx;
        let vy = (-y1p - cyp) / ry;

        let theta1 = svg_arc_angle(1.0, 0.0, ux, uy);
        let mut delta = svg_arc_angle(ux, uy, vx, vy);

        // Enforce the sweep flag direction (F.6.5.6 modulo rule).
        if !sweep && delta > 0.0 {
            delta -= std::f64::consts::PI * 2.0;
        } else if sweep && delta < 0.0 {
            delta += std::f64::consts::PI * 2.0;
        }

        // Split into segments of at most 90 degrees and emit cubic beziers.
        // The sweep never exceeds a full turn (|delta| <= 2*pi), so at most four
        // 90-degree segments are ever emitted; the extra headroom only guards
        // against floating-point spill past the exact quarter-turn boundaries.
        const MAX_SEGMENTS: usize = 8;
        let ndivs =
            ((delta.abs() / (std::f64::consts::PI * 0.5)).ceil() as usize).clamp(1, MAX_SEGMENTS);
        let seg = delta / ndivs as f64;
        // Per-segment handle length: the same kappa `arc()` and `ellipse()` use,
        // 4/3 * tan(seg/4), which puts the curve through the midpoint of its own
        // segment. `arc()` spells it 4/3 * (1 - cos(seg/2)) / sin(seg/2), the
        // same value by the half-angle identity; the tangent form is used here
        // because it carries the sign of `seg`, so a negative sweep gets a handle
        // pointing back along the derivative without a separate branch. At a
        // quarter turn it is the KAPPA90 the other primitives are built from.
        let alpha = 4.0 / 3.0 * (seg * 0.25).tan();

        // The segment chain is staged on the stack: emission must stay
        // transactional (the finite-output guard below inspects the whole chain
        // before anything is appended to the path), and the bounded segment
        // count makes that possible without a per-call heap allocation.
        let mut coords = [Position { x: 0.0, y: 0.0 }; MAX_SEGMENTS * 3];

        // Point and derivative of the rotated ellipse at parametric angle t.
        let point = |t: f64| -> (f64, f64) {
            let (sin_t, cos_t) = t.sin_cos();
            (
                cx + rx * cos_phi * cos_t - ry * sin_phi * sin_t,
                cy + rx * sin_phi * cos_t + ry * cos_phi * sin_t,
            )
        };
        let derivative = |t: f64| -> (f64, f64) {
            let (sin_t, cos_t) = t.sin_cos();
            (
                -rx * cos_phi * sin_t - ry * sin_phi * cos_t,
                -rx * sin_phi * sin_t + ry * cos_phi * cos_t,
            )
        };
        let to_position = |p: (f64, f64)| Position {
            x: p.0 as f32,
            y: p.1 as f32,
        };

        for i in 0..ndivs {
            let t1 = theta1 + seg * i as f64;
            let t2 = t1 + seg;
            let p1 = point(t1);
            let p2 = point(t2);
            let d1 = derivative(t1);
            let d2 = derivative(t2);
            let c1 = (p1.0 + d1.0 * alpha, p1.1 + d1.1 * alpha);
            let c2 = (p2.0 - d2.0 * alpha, p2.1 - d2.1 * alpha);

            coords[i * 3] = to_position(c1);
            coords[i * 3 + 1] = to_position(c2);
            coords[i * 3 + 2] = to_position(p2);
        }
        let coords = &mut coords[..ndivs * 3];

        // Guarantee the path endpoint lands exactly on the requested point.
        coords[ndivs * 3 - 1] = end;

        // Extreme (but finite) inputs can describe arc geometry that exceeds
        // f32 range even though both endpoints are representable (e.g. F.6.6
        // scaling of wildly mismatched radii yields a control point beyond
        // f32::MAX). Degrade to the chord rather than emit non-finite vertices
        // that would poison downstream tessellation; this preserves the
        // invariant that the path always continues to the requested endpoint
        // with finite geometry.
        if coords
            .iter()
            .any(|position| !position.x.is_finite() || !position.y.is_finite())
        {
            self.line_to(end.x, end.y);
            return;
        }

        self.append(&[PackedVerb::BezierTo; MAX_SEGMENTS][..ndivs], coords);
    }

    /// Creates a new rectangle shaped sub-path.
    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.append(
            &[
                PackedVerb::MoveTo,
                PackedVerb::LineTo,
                PackedVerb::LineTo,
                PackedVerb::LineTo,
                PackedVerb::Close,
            ],
            &{
                let hoffset = Vector::x(w);
                let voffset = Vector::y(h);

                let tl = Position { x, y };
                let tr = tl + hoffset;
                let br = tr + voffset;
                let bl = tl + voffset;

                [tl, bl, br, tr]
            },
        );
    }

    /// Creates a new rounded rectangle shaped sub-path.
    pub fn rounded_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32) {
        self.rounded_rect_varying(x, y, w, h, r, r, r, r);
    }

    /// Creates a new rounded rectangle shaped sub-path with varying radii for each corner.
    ///
    /// Radii that are too large for the rectangle are reduced: when the two radii
    /// along a side add up to more than that side's length, every radius is
    /// multiplied by the same factor until they all fit. Scaling them together
    /// keeps each corner the shape it was asked for, so a radius larger than half
    /// the height still yields a fully rounded end rather than a flattened one.
    /// This is the "overlapping curves" rule shared by CSS backgrounds and
    /// borders and by the Canvas `roundRect()` algorithm.
    ///
    /// A negative radius, or one that is NaN, does not describe a corner and is
    /// treated as zero, leaving that corner square. An infinite radius asks for
    /// as much rounding as there is room for and is reduced to fit, like any
    /// other radius that is too large. Only a radius of zero squares a corner
    /// off: however small the rest are, they are kept, since path units say
    /// nothing about how large the corner ends up once the transform and the
    /// pen have had their say.
    pub fn rounded_rect_varying(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        rad_top_left: f32,
        rad_top_right: f32,
        rad_bottom_right: f32,
        rad_bottom_left: f32,
    ) {
        // An infinite radius stands in for the largest one there is, so that the
        // reduction below brings it down to what fits rather than the shape
        // losing its corners entirely. Anything not positive, NaN included, is
        // not a corner at all.
        let usable = |r: f32| {
            if r.is_nan() || r <= 0.0 {
                0.0
            } else if r.is_infinite() {
                f32::MAX
            } else {
                r
            }
        };

        let mut tl = usable(rad_top_left);
        let mut tr = usable(rad_top_right);
        let mut br = usable(rad_bottom_right);
        let mut bl = usable(rad_bottom_left);

        // Only a shape with no corners at all is a plain rectangle. nanovg
        // squared off anything under 0.1 here, which is a threshold in path
        // units and so blind to both the transform and the line width: a 0.05
        // radius is five pixels under a scale of 100, and stroking a 0.01
        // corner 50 wide should give an outer edge of radius 25.01 rather than
        // a mitre spike (slint-ui/slint#1988).
        if tl == 0.0 && tr == 0.0 && br == 0.0 && bl == 0.0 {
            self.rect(x, y, w, h);
        } else {
            let (width, height) = (f64::from(w.abs()), f64::from(h.abs()));
            let (tl64, tr64) = (f64::from(tl), f64::from(tr));
            let (br64, bl64) = (f64::from(br), f64::from(bl));

            // One factor for every radius, taken from whichever side overflows
            // the most. Clamping the axes separately instead would turn a corner
            // into an ellipse. A side whose radii are both zero cannot overflow,
            // so it is left out of the comparison.
            //
            // The sums are taken at double precision, as Skia and Gecko also do.
            // Two large radii overflow to infinity when added in single
            // precision, which makes the factor zero and squares off every corner
            // of a shape that should merely have been reduced.
            let scale = [
                (width, tl64 + tr64),
                (width, bl64 + br64),
                (height, tl64 + bl64),
                (height, tr64 + br64),
            ]
            .into_iter()
            .filter(|&(_, sum)| sum > 0.0)
            .map(|(side, sum)| side / sum)
            .fold(1.0f64, f64::min);

            if scale < 1.0 {
                tl = (tl64 * scale) as f32;
                tr = (tr64 * scale) as f32;
                br = (br64 * scale) as f32;
                bl = (bl64 * scale) as f32;
            }

            let (sign_x, sign_y) = (w.signum(), h.signum());

            let rx_bl = bl * sign_x;
            let ry_bl = bl * sign_y;

            let rx_br = br * sign_x;
            let ry_br = br * sign_y;

            let rx_tr = tr * sign_x;
            let ry_tr = tr * sign_y;

            let rx_tl = tl * sign_x;
            let ry_tl = tl * sign_y;

            self.append(
                &[
                    PackedVerb::MoveTo,
                    PackedVerb::LineTo,
                    PackedVerb::BezierTo,
                    PackedVerb::LineTo,
                    PackedVerb::BezierTo,
                    PackedVerb::LineTo,
                    PackedVerb::BezierTo,
                    PackedVerb::LineTo,
                    PackedVerb::BezierTo,
                    PackedVerb::Close,
                ],
                &[
                    Position { x, y: y + ry_tl },
                    Position {
                        x,
                        y: y + h - ry_bl,
                    },
                    //
                    Position {
                        x,
                        y: y + h - ry_bl * (1.0 - KAPPA90),
                    },
                    Position {
                        x: x + rx_bl * (1.0 - KAPPA90),
                        y: y + h,
                    },
                    Position {
                        x: x + rx_bl,
                        y: y + h,
                    },
                    //
                    Position {
                        x: x + w - rx_br,
                        y: y + h,
                    },
                    //
                    Position {
                        x: x + w - rx_br * (1.0 - KAPPA90),
                        y: y + h,
                    },
                    Position {
                        x: x + w,
                        y: y + h - ry_br * (1.0 - KAPPA90),
                    },
                    Position {
                        x: x + w,
                        y: y + h - ry_br,
                    },
                    //
                    Position {
                        x: x + w,
                        y: y + ry_tr,
                    },
                    //
                    Position {
                        x: x + w,
                        y: y + ry_tr * (1.0 - KAPPA90),
                    },
                    Position {
                        x: x + w - rx_tr * (1.0 - KAPPA90),
                        y,
                    },
                    Position {
                        x: x + w - rx_tr,
                        y,
                    },
                    //
                    Position { x: x + rx_tl, y },
                    //
                    Position {
                        x: x + rx_tl * (1.0 - KAPPA90),
                        y,
                    },
                    Position {
                        x,
                        y: y + ry_tl * (1.0 - KAPPA90),
                    },
                    Position { x, y: y + ry_tl },
                ],
            );
        }
    }

    /// Creates a new ellipse shaped sub-path.
    pub fn ellipse(&mut self, cx: f32, cy: f32, rx: f32, ry: f32) {
        self.append(
            &[
                PackedVerb::MoveTo,
                PackedVerb::BezierTo,
                PackedVerb::BezierTo,
                PackedVerb::BezierTo,
                PackedVerb::BezierTo,
                PackedVerb::Close,
            ],
            &{
                let cpos = Position { x: cx, y: cy };
                let hoffset = Vector::x(rx);
                let voffset = Vector::y(ry);
                [
                    cpos - hoffset,
                    cpos - hoffset + voffset * KAPPA90,
                    cpos - hoffset * KAPPA90 + voffset,
                    cpos + voffset,
                    cpos + hoffset * KAPPA90 + voffset,
                    cpos + hoffset + voffset * KAPPA90,
                    cpos + hoffset,
                    cpos + hoffset - voffset * KAPPA90,
                    cpos + hoffset * KAPPA90 - voffset,
                    cpos - voffset,
                    cpos - hoffset * KAPPA90 - voffset,
                    cpos - hoffset - voffset * KAPPA90,
                    cpos - hoffset,
                ]
            },
        );
    }

    /// Creates a new circle shaped sub-path.
    pub fn circle(&mut self, cx: f32, cy: f32, r: f32) {
        self.ellipse(cx, cy, r, r);
    }

    /// Appends a slice of verbs and coordinates to the path.
    fn append(&mut self, verbs: &[PackedVerb], coords: &[Position]) {
        if !coords.is_empty() {
            self.last_pos = coords[coords.len() - 1];
        }

        self.verbs.extend_from_slice(verbs);
        self.coords.extend_from_slice(coords);
        *self.cache.get_mut() = None;
    }
}

#[derive(Default)]
struct FlattenedContour {
    points: Vec<Position>,
    closed: bool,
}

/// An unbroken visible part of an authored stroke edge, in drawing coordinates.
#[doc(hidden)]
#[derive(Debug)]
pub struct ClippedDashSegment {
    pub endpoints: [[f32; 2]; 2],
    pub length: f64,
    pub phase: f64,
    pub joins_previous: bool,
}

#[derive(Default)]
struct DashedContour {
    points: Vec<Position>,
    dots: Vec<StrokeDot>,
    starts: Vec<usize>,
    open: bool,
    starts_at_origin: bool,
}

impl DashedContour {
    fn add(&mut self, start: Position, end: Position, at_origin: bool) {
        if start.x == end.x && start.y == end.y {
            return;
        }
        if !self.open {
            if self.starts.is_empty() {
                self.starts_at_origin = at_origin;
            }
            self.starts.push(self.points.len());
            self.points.push(start);
            self.open = true;
        }
        self.points.push(end);
    }

    fn emit(&mut self, path: &mut Path, closed: bool) {
        let join_seam = closed && self.starts_at_origin && self.open;
        let mut runs = 0..self.starts.len();
        if join_seam && let Some(first) = runs.next() {
            let first = self.run(first);
            if let Some(last) = runs.next_back() {
                let last = self.run(last);
                // Reorder the two sides around the seam without duplicating
                // the original start point or introducing two caps there.
                let start = last[0];
                path.move_to(start.x, start.y);
                for point in last.iter().skip(1).chain(first.iter().skip(1)) {
                    path.line_to(point.x, point.y);
                }
            } else if let Some((_, points)) = first.split_last() {
                emit_dash_run(path, points);
                path.close();
            }
        }
        for index in runs {
            emit_dash_run(path, self.run(index));
        }
        path.stroke_dots.append(&mut self.dots);
        self.points.clear();
        self.starts.clear();
        self.open = false;
        self.starts_at_origin = false;
    }

    fn run(&self, index: usize) -> &[Position] {
        let end = self
            .starts
            .get(index + 1)
            .copied()
            .unwrap_or(self.points.len());
        &self.points[self.starts[index]..end]
    }
}

fn emit_dash_run(path: &mut Path, points: &[Position]) {
    if let Some((first, rest)) = points.split_first() {
        path.move_to(first.x, first.y);
        for point in rest {
            path.line_to(point.x, point.y);
        }
    }
}

#[derive(Clone)]
struct DashCursor<'a> {
    dash: &'a [f32],
    index: usize,
    remaining: f64,
    starts_at_cut: bool,
}

impl<'a> DashCursor<'a> {
    fn new(dash: &'a [f32], offset: f64) -> Self {
        let total = dash.iter().map(|&length| f64::from(length)).sum::<f64>();
        let mut phase = if offset.is_finite() {
            offset.rem_euclid(total)
        } else {
            0.0
        };
        if phase == total {
            phase = total.next_down();
        }
        let within_pattern = phase > 0.0;
        let mut index = 0;
        for &interval in dash {
            let interval = f64::from(interval);
            if phase == 0.0 || phase < interval || index + 1 == dash.len() {
                break;
            }
            phase -= interval;
            index += 1;
        }
        Self {
            dash,
            index,
            remaining: (f64::from(dash[index]) - phase).max(0.0),
            starts_at_cut: within_pattern && phase == 0.0,
        }
    }

    fn drawing(&self) -> bool {
        self.index % 2 == 0
    }

    fn draws_dot(&self) -> bool {
        self.drawing() && self.dash[self.index] == 0.0 && self.dash[self.index + 1] > 0.0
    }

    fn advance(&mut self) {
        self.index = (self.index + 1) % self.dash.len();
        self.remaining = f64::from(self.dash[self.index]);
    }
}

/// Signed angle between vectors `(ux, uy)` and `(vx, vy)` as defined by the W3C
/// SVG implementation notes F.6.5.4: `±arccos((u·v)/(|u||v|))` where the sign is
/// `+` when `ux*vy − uy*vx ≥ 0` and `−` otherwise.
///
/// The cross product is treated as a strict two-way sign so that a zero cross
/// product takes the positive branch. For collinear-opposite vectors the cross
/// product is zero and F.6.5.4 requires `+π` (not 0). `signum()` is unsuitable
/// here: it never returns 0 but returns `-1.0` for a `-0.0` input, and the cross
/// product of e.g. `(-1, 0)` and `(1, 0)` evaluates to `-0.0`, which would give
/// `-π` and violate the spec for that semicircle. The `< 0.0 → -1 else +1` rule
/// treats both `+0.0` and `-0.0` as positive, yielding `+π`; the F.6.5.6
/// sweep-modulo rule downstream then flips `+π` to `−π` when the sweep flag is
/// unset, so both semicircle directions render correctly.
///
/// Operates in f64 like the rest of the endpoint-to-center conversion.
fn svg_arc_angle(ux: f64, uy: f64, vx: f64, vy: f64) -> f64 {
    let dot = ux * vx + uy * vy;
    let len = (ux * ux + uy * uy).sqrt() * (vx * vx + vy * vy).sqrt();
    let mut cos = if len == 0.0 { 0.0 } else { dot / len };
    cos = cos.clamp(-1.0, 1.0);
    let sign = if (ux * vy - uy * vx) < 0.0 { -1.0 } else { 1.0 };
    sign * cos.acos()
}

fn normalize_dash_pattern(dash: &[f32]) -> Vec<f32> {
    if dash.is_empty() || dash.iter().any(|value| !value.is_finite() || *value < 0.0) {
        return Vec::new();
    }

    if dash.iter().map(|&length| f64::from(length)).sum::<f64>() <= f64::from(f32::EPSILON) {
        return Vec::new();
    }

    let mut normalized = dash.to_vec();
    if normalized.len() % 2 == 1 {
        normalized.extend_from_slice(dash);
    }

    normalized
}

fn push_flattened_point(points: &mut Vec<Position>, point: Position, dist_tol: f32) {
    if points
        .last()
        .is_some_and(|last| Position::equals(*last, point, dist_tol))
    {
        return;
    }

    points.push(point);
}

#[allow(clippy::too_many_arguments)]
fn flatten_bezier(
    points: &mut Vec<Position>,
    p0: Position,
    p1: Position,
    p2: Position,
    p3: Position,
    level: usize,
    tess_tol: f32,
    dist_tol: f32,
) {
    if level > 10 {
        push_flattened_point(points, p3, dist_tol);
        return;
    }

    let p01 = Position {
        x: (p0.x + p1.x) * 0.5,
        y: (p0.y + p1.y) * 0.5,
    };
    let p12 = Position {
        x: (p1.x + p2.x) * 0.5,
        y: (p1.y + p2.y) * 0.5,
    };
    let p23 = Position {
        x: (p2.x + p3.x) * 0.5,
        y: (p2.y + p3.y) * 0.5,
    };
    let p012 = Position {
        x: (p01.x + p12.x) * 0.5,
        y: (p01.y + p12.y) * 0.5,
    };
    let p123 = Position {
        x: (p12.x + p23.x) * 0.5,
        y: (p12.y + p23.y) * 0.5,
    };
    let p0123 = Position {
        x: (p012.x + p123.x) * 0.5,
        y: (p012.y + p123.y) * 0.5,
    };

    let dx = p3.x - p0.x;
    let dy = p3.y - p0.y;
    let d1 = ((p1.x - p3.x) * dy - (p1.y - p3.y) * dx).abs();
    let d2 = ((p2.x - p3.x) * dy - (p2.y - p3.y) * dx).abs();

    if (d1 + d2) * (d1 + d2) < tess_tol * (dx * dx + dy * dy) {
        push_flattened_point(points, p3, dist_tol);
        return;
    }

    flatten_bezier(points, p0, p01, p012, p0123, level + 1, tess_tol, dist_tol);
    flatten_bezier(points, p0123, p123, p23, p3, level + 1, tess_tol, dist_tol);
}

fn dash_segment_length(start: Position, end: Position) -> f64 {
    (f64::from(end.x) - f64::from(start.x)).hypot(f64::from(end.y) - f64::from(start.y))
}

fn dash_line_segment(
    ink: &mut DashedContour,
    [start, end]: [Position; 2],
    length: f64,
    cursor: &mut DashCursor<'_>,
    at_origin: bool,
    include_end: bool,
) {
    if !length.is_finite() || length <= 0.0 {
        return;
    }
    let x = f64::from(start.x);
    let y = f64::from(start.y);
    let dx = f64::from(end.x) - x;
    let dy = f64::from(end.y) - y;
    let point_at = |distance| {
        if distance == 0.0 {
            start
        } else if distance == length {
            end
        } else {
            let t = distance / length;
            Position {
                x: dx.mul_add(t, x) as f32,
                y: dy.mul_add(t, y) as f32,
            }
        }
    };
    let norm = dx.hypot(dy);
    let mut travelled = 0.0;
    loop {
        if travelled == length && (!include_end || cursor.remaining > 0.0) {
            break;
        }
        if cursor.remaining == 0.0 {
            if cursor.draws_dot() && norm > 0.0 && norm.is_finite() {
                let position = point_at(travelled);
                ink.dots.push(StrokeDot {
                    position: [position.x, position.y],
                    tangent: [(dx / norm) as f32, (dy / norm) as f32],
                });
            }
            ink.open = false;
            cursor.advance();
            continue;
        }
        let left = length - travelled;
        let step = cursor.remaining.min(left);
        let next = if step == left {
            length
        } else {
            travelled + step
        };
        if next <= travelled {
            // This pattern is below the precision of the path position.
            ink.open = false;
            return;
        }

        if cursor.drawing() {
            ink.add(
                point_at(travelled),
                point_at(next),
                at_origin && travelled == 0.0,
            );
        } else {
            ink.open = false;
        }
        if step == cursor.remaining {
            // A dash ending exactly at a vertex still has a cap there, even
            // when the following gap has zero length.
            ink.open = false;
            cursor.advance();
        } else {
            cursor.remaining -= step;
        }
        travelled = next;
    }
}

/// An iterator over the verbs and coordinates of a path.
#[derive(Debug)]
pub struct PathIter<'a> {
    verbs: slice::Iter<'a, PackedVerb>,
    coords: &'a [Position],
}

impl Iterator for PathIter<'_> {
    type Item = Verb;

    fn next(&mut self) -> Option<Self::Item> {
        if let Some(verb) = self.verbs.next() {
            let verb = Verb::from_packed(verb, self.coords);
            let num_coords = verb.num_coordinates();
            self.coords = &self.coords[num_coords..];
            Some(verb)
        } else {
            None
        }
    }
}

impl ttf_parser::OutlineBuilder for Path {
    fn move_to(&mut self, x: f32, y: f32) {
        self.move_to(x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.line_to(x, y);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.quad_to(x1, y1, x, y);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.bezier_to(x1, y1, x2, y2, x, y);
    }

    fn close(&mut self) {
        self.close();
    }
}
