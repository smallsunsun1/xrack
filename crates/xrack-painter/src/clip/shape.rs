//! Clips the fragment shader can evaluate: a path that outlines a
//! parallelogram, a rounded rectangle or an ellipse is a box with elliptical
//! corners in a frame of its own, and its coverage is a few lines of
//! arithmetic per fragment - no stencil work, and an antialiased edge.

use crate::{
    Path, Verb,
    geometry::{Bounds, Transform2D},
};

/// How far an outline may stray from the box it is taken for, as a share of
/// the corner radius (the box's smaller half-size on a straight side). A
/// circle of four cubics is 0.03 % off the true one and one of eight
/// quadratics, as tiny-skia builds it, 0.31 %; a share keeps the answer the
/// same at every zoom.
const FIT_TOLERANCE: f32 = 0.005;

/// How far a polygon's corners may be from a parallelogram's, as a share of
/// its size: rounding in the coordinates, no more - straight sides are not
/// approximations of anything.
const CORNER_TOLERANCE: f32 = 1e-4;

/// The cubic handle length of a quarter circle of radius one.
const KAPPA90: f32 = 0.552_284_8;

/// Interior points sampled on each curve when checking a fit.
const CURVE_SAMPLES: usize = 7;

/// The cosine and sine of the angles a corner's arc is sampled at when
/// asking whether a box lies in another: a quarter turn in eight steps.
const CORNER_ARC: [[f32; 2]; 9] = [
    [1.0, 0.0],
    [0.980_785_3, 0.195_090_3],
    [0.923_879_5, 0.382_683_4],
    [0.831_469_6, 0.555_570_2],
    [
        std::f32::consts::FRAC_1_SQRT_2,
        std::f32::consts::FRAC_1_SQRT_2,
    ],
    [0.555_570_2, 0.831_469_6],
    [0.382_683_4, 0.923_879_5],
    [0.195_090_3, 0.980_785_3],
    [0.0, 1.0],
];

/// How far, in fringe widths, the one box nested clips are combined into
/// may stray from what they cover together: half a pixel, no further than
/// the stencil the pair would otherwise go to resolves an edge.
const CONTAINMENT_SLACK: f32 = 0.5;

/// How far past the clip's edge, in fringe widths, a draw may reach and
/// still be inside it, and how far the one box a clip and a scissor make may
/// stray from what the two leave: the rounding of two outlines given in
/// different coordinates, and on a pixel four steps of 255 at most.
const DRAW_SLACK: f32 = 1.0 / 64.0;

/// The verbs past which a path is not asked, each time it is filled under a
/// clip, whether it outlines a rect: one with its closing side spelled out
/// has six.
const MAX_FILL_VERBS: usize = 8;

/// The corner radius, in fringe widths, under which a corner is taken as
/// square: a distance no longer stands in for coverage that tight (it is
/// off by up to a fifth of a pixel, the square corner by a sixteenth).
/// Skia's analytic clips square off at the same radius (`kRadiusMin`).
const SQUARE_CORNER_BELOW: f32 = 0.5;

/// How close to parallel a frame's axes may come, as the squared sine of the
/// angle between them: under half a degree apart the box is a sliver whose
/// inverse map loses the precision the shader needs, and goes to the stencil.
const MIN_AXIS_SPREAD: f32 = 1e-4;

/// The half extent, in fringe widths, under which a box goes to the stencil:
/// thinner than a pixel, its two sides no longer cover a pixel one at a time.
const MIN_HALF_EXTENT: f32 = 0.5;

/// Where the uniform rows put the corners' centers of a box with square
/// corners: so far out that no fragment is past them, yet inside the range
/// GLSL ES guarantees a highp float (2^62).
const NO_CORNERS: f32 = 1e18;

/// A box's corners in order around it, as the signs of their coordinates.
const CORNERS: [[f32; 2]; 4] = [[1.0, 1.0], [-1.0, 1.0], [-1.0, -1.0], [1.0, -1.0]];

/// The side between corner `i` and corner `i + 1` of [`CORNERS`], as the
/// direction it faces.
const SIDES: [[f32; 2]; 4] = [[0.0, 1.0], [-1.0, 0.0], [0.0, -1.0], [1.0, 0.0]];

/// A box with elliptical corners: zero radii make a rectangle, radii equal
/// to the extent an ellipse.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct RoundedBox {
    /// Maps the box - centered on the origin, sides along the axes - to the
    /// space its outline was given in.
    pub(crate) frame: Transform2D,
    pub(crate) extent: [f32; 2],
    pub(crate) radii: [f32; 2],
}

/// What an upright rect filled under a clip is drawn as in its place
/// ([`RoundedBox::rect_fill`]).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum RectFill {
    /// The rect the fill shares with a rect clip, antialiased by its own
    /// fringe, with no clip.
    Shared(RoundedBox),
    /// A rect a fringe width around the clip the fill covers, with no fringe
    /// of its own, under the clip's coverage.
    Covered(RoundedBox),
}

/// A [`RoundedBox`] as a draw's fragment shader takes it: the map from
/// device pixels to the box's frame scaled so that one unit is one fringe
/// width across each side, and the box in those units - its corners square
/// when they are too tight to tell from square ([`SQUARE_CORNER_BELOW`]).
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub(crate) struct ClipCoverage {
    /// Rows of the linear part.
    pub(crate) linear: [f32; 4],
    pub(crate) offset: [f32; 2],
    pub(crate) extent: [f32; 2],
    pub(crate) radii: [f32; 2],
    /// How far outside the box's round corners, in fringe widths, the
    /// outline it was fitted to strays ([`RoundedBox::fit_outline`]): a
    /// draw that goes no further there is inside the clip as it was given.
    pub(crate) strays: f32,
}

enum Segment {
    Line([f32; 2]),
    Cubic([f32; 2], [f32; 2], [f32; 2]),
}

impl RoundedBox {
    /// The box `path` outlines, if it is one: a single contour that goes
    /// once around a parallelogram, or around an axis-aligned rounded
    /// rectangle or ellipse within [`FIT_TOLERANCE`].
    pub(crate) fn fit(path: &Path) -> Option<Self> {
        Self::fit_outline(path).map(|(shape, _)| shape)
    }

    /// The box `path` outlines ([`Self::fit`]), and how far outside the box
    /// the outline strays, in the path's units: nothing for straight sides,
    /// and for corners drawn as Bezier curves what those are off an ellipse
    /// by - 0.03 % of the radius for the usual cubic, 0.3 % for a quadratic
    /// an eighth of the way around.
    pub(crate) fn fit_outline(path: &Path) -> Option<(Self, f32)> {
        match Self::fit_with_cut(path)? {
            (shape, strays, None) => Some((shape, strays)),
            _ => None,
        }
    }

    /// The box `path` outlines and how far the outline strays outside it
    /// ([`Self::fit_outline`]), or for an axis-aligned rectangle rounded at
    /// the two corners of one side only - a tab, a sheet, a window's title
    /// bar - a rounded box that runs on past the square side and the
    /// rectangle with square corners that cuts it there.
    pub(crate) fn fit_with_cut(path: &Path) -> Option<(Self, f32, Option<Self>)> {
        let (start, segments) = contour(path)?;
        if segments
            .iter()
            .all(|segment| matches!(segment, Segment::Line(_)))
        {
            return Self::parallelogram(start, &segments).map(|shape| (shape, 0.0, None));
        }
        Self::rounded(start, &segments)
    }

    fn parallelogram(start: [f32; 2], segments: &[Segment]) -> Option<Self> {
        // The contour is closed: the last segment ends on the start again.
        let mut points = Vec::with_capacity(segments.len());
        points.push(start);
        for segment in &segments[..segments.len() - 1] {
            if let Segment::Line(end) = segment {
                points.push(*end);
            }
        }
        let size = points
            .iter()
            .map(|p| (p[0] - start[0]).abs().max((p[1] - start[1]).abs()))
            .fold(0.0, f32::max);
        // Corners only: a point on the line through its neighbours adds nothing.
        let n = points.len();
        let mut turns = (0..n).filter(|&i| {
            let (a, b, c) = (points[(i + n - 1) % n], points[i], points[(i + 1) % n]);
            let cross = (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]);
            cross.abs() > CORNER_TOLERANCE * size * size
        });
        let [p0, p1, p2, p3] =
            [turns.next()?, turns.next()?, turns.next()?, turns.next()?].map(|i| points[i]);
        if turns.next().is_some() {
            return None;
        }
        let close = |a: f32, b: f32| (a - b).abs() <= CORNER_TOLERANCE * size;
        if !close(p0[0] + p2[0], p1[0] + p3[0]) || !close(p0[1] + p2[1], p1[1] + p3[1]) {
            return None;
        }
        let u = [(p1[0] - p0[0]) * 0.5, (p1[1] - p0[1]) * 0.5];
        let v = [(p3[0] - p0[0]) * 0.5, (p3[1] - p0[1]) * 0.5];
        let extent = [u[0].hypot(u[1]), v[0].hypot(v[1])];
        Some(Self {
            frame: Transform2D::new(
                u[0] / extent[0],
                u[1] / extent[0],
                v[0] / extent[1],
                v[1] / extent[1],
                (p0[0] + p2[0]) * 0.5,
                (p0[1] + p2[1]) * 0.5,
            ),
            extent,
            radii: [0.0, 0.0],
        })
    }

    fn rounded(start: [f32; 2], segments: &[Segment]) -> Option<(Self, f32, Option<Self>)> {
        // The outline in order - each segment's interior samples, then its
        // end - and the segment ends alone, where straight sides meet corners.
        let mut outline = vec![start];
        let mut anchors = vec![start];
        let mut from = start;
        for segment in segments {
            match *segment {
                Segment::Line(end) => {
                    outline.push([(from[0] + end[0]) * 0.5, (from[1] + end[1]) * 0.5]);
                    outline.push(end);
                    from = end;
                }
                Segment::Cubic(c1, c2, end) => {
                    for i in 1..=CURVE_SAMPLES {
                        let t = i as f32 / (CURVE_SAMPLES + 1) as f32;
                        let s = 1.0 - t;
                        let at = |k: usize| {
                            s * s * s * from[k]
                                + 3.0 * s * s * t * c1[k]
                                + 3.0 * s * t * t * c2[k]
                                + t * t * t * end[k]
                        };
                        outline.push([at(0), at(1)]);
                    }
                    outline.push(end);
                    from = end;
                }
            }
            anchors.push(from);
        }

        let bound = |k: usize, pick: fn(f32, f32) -> f32, seed: f32| {
            outline.iter().map(|p| p[k]).fold(seed, pick)
        };
        let (min, max) = (
            [
                bound(0, f32::min, f32::INFINITY),
                bound(1, f32::min, f32::INFINITY),
            ],
            [
                bound(0, f32::max, f32::NEG_INFINITY),
                bound(1, f32::max, f32::NEG_INFINITY),
            ],
        );
        let center = [(min[0] + max[0]) * 0.5, (min[1] + max[1]) * 0.5];
        let extent = [(max[0] - min[0]) * 0.5, (max[1] - min[1]) * 0.5];
        let sized = extent.iter().all(|half| *half > 0.0 && half.is_finite());
        if !sized {
            return None;
        }
        let slack = FIT_TOLERANCE * extent[0].min(extent[1]);

        // A corner's radius along an axis is what the straight side on the
        // other axis leaves of the extent on the corner's half: the side ends
        // where its farthest anchor there is. No anchor on a side means no
        // straight side - an ellipse.
        // One pass over the anchors: for each corner and axis, how far along
        // that axis the straight side next to it reaches.
        let mut reach = [[None::<f32>; 2]; 4];
        for p in &anchors {
            for across in 0..2 {
                let side = p[across] - center[across];
                if (side.abs() - extent[across]).abs() > slack {
                    continue;
                }
                let along = 1 - across;
                let at = p[along] - center[along];
                for (corner, sign) in CORNERS.iter().zip(&mut reach) {
                    if side * corner[across] > 0.0 && at * corner[along] >= 0.0 {
                        let far = &mut sign[along];
                        *far = Some(far.map_or(at.abs(), |far: f32| far.max(at.abs())));
                    }
                }
            }
        }
        let radius = |corner: usize, along: usize| {
            let radius = reach[corner][along]
                .map_or(extent[along], |reach| extent[along] - reach)
                .max(0.0);
            if extent[along] - radius <= slack {
                extent[along]
            } else if radius <= slack {
                0.0
            } else {
                radius
            }
        };
        let corners = [0, 1, 2, 3].map(|corner| [radius(corner, 0), radius(corner, 1)]);
        let same =
            |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() <= slack && (a[1] - b[1]).abs() <= slack;
        let square = |r: [f32; 2]| r == [0.0, 0.0];
        let round = |r: [f32; 2]| r[0] > 0.0 && r[1] > 0.0;
        // The same corners all round, or one side's two square and the
        // other two the same: that side is cut. Any other mix is no box.
        let (radii, cut) = if corners.iter().all(|&r| same(r, corners[0])) {
            (corners[0], None)
        } else {
            let side = (0..4).find(|&i| {
                let (a, b, c, d) = (
                    corners[i],
                    corners[(i + 1) % 4],
                    corners[(i + 2) % 4],
                    corners[(i + 3) % 4],
                );
                square(a) && square(b) && round(c) && same(c, d)
            })?;
            (corners[(side + 2) % 4], Some(side))
        };
        if !square(radii) && !round(radii) {
            return None;
        }
        let corner_radii = |p: &[f32; 2]| {
            let Some(side) = cut else {
                return radii;
            };
            let quadrant = match (p[0] >= center[0], p[1] >= center[1]) {
                (true, true) => 0,
                (false, true) => 1,
                (false, false) => 2,
                (true, false) => 3,
            };
            if quadrant == side || quadrant == (side + 1) % 4 {
                [0.0, 0.0]
            } else {
                radii
            }
        };

        // How far outside the box the outline's samples lie, to first order
        // at a corner; the curve between two samples may reach a little
        // further, which the tenth on top allows for.
        let mut strays = 0.0f32;
        let on_box = outline.iter().all(|p| {
            let side = [
                (p[0] - center[0]).abs() - extent[0],
                (p[1] - center[1]).abs() - extent[1],
            ];
            let radii = corner_radii(p);
            let corner = [side[0] + radii[0], side[1] + radii[1]];
            if radii[0] > 0.0 && corner[0] > 0.0 && corner[1] > 0.0 {
                let k = [corner[0] / radii[0], corner[1] / radii[1]];
                let k1 = k[0].hypot(k[1]);
                strays = strays.max((k1 - 1.0) * k1 / (k[0] / radii[0]).hypot(k[1] / radii[1]));
                (k1 - 1.0).abs() <= FIT_TOLERANCE
            } else {
                strays = strays.max(side[0].max(side[1]));
                side[0].max(side[1]).abs() <= slack
            }
        });
        // Once around, never turning back: twice around is another region
        // under even-odd, and a doubled-back outline is not the box's.
        let angle =
            |p: &[f32; 2]| ((p[1] - center[1]) / extent[1]).atan2((p[0] - center[0]) / extent[0]);
        let mut turned = 0.0;
        let mut forward = 0usize;
        let mut backward = 0usize;
        for pair in outline.windows(2) {
            let mut step = angle(&pair[1]) - angle(&pair[0]);
            if step > std::f32::consts::PI {
                step -= std::f32::consts::TAU;
            } else if step < -std::f32::consts::PI {
                step += std::f32::consts::TAU;
            }
            turned += step;
            forward += usize::from(step > 1e-4);
            backward += usize::from(step < -1e-4);
        }
        let once =
            (turned.abs() - std::f32::consts::TAU).abs() < 0.01 && (forward == 0 || backward == 0);
        if !(on_box && once) {
            return None;
        }
        let shape = Self {
            frame: Transform2D::translation(center[0], center[1]),
            extent,
            radii,
        };
        let Some(side) = cut else {
            return Some((shape, strays * 1.1, None));
        };
        // The rounded box runs on past the square side by twice its radius
        // there, so that its far corners lie well outside the cut.
        let [sx, sy] = SIDES[side];
        let run = [2.0 * radii[0] * sx.abs(), 2.0 * radii[1] * sy.abs()];
        let rounded = Self {
            frame: Transform2D::translation(
                center[0] + sx * run[0] * 0.5,
                center[1] + sy * run[1] * 0.5,
            ),
            extent: [extent[0] + run[0] * 0.5, extent[1] + run[1] * 0.5],
            radii,
        };
        let cut = Self {
            radii: [0.0, 0.0],
            ..shape
        };
        Some((rounded, strays * 1.1, Some(cut)))
    }

    /// The box under `transform`: its frame carried along.
    pub(crate) fn transformed(self, transform: &Transform2D) -> Self {
        Self {
            frame: self.frame * *transform,
            ..self
        }
    }

    /// The box for a fragment shader whose positions are in the space the
    /// frame maps to; `None` when the frame collapses that space or all but
    /// does ([`MIN_AXIS_SPREAD`]), or the box is thinner than a pixel there.
    pub(crate) fn coverage(&self, fringe_width: f32) -> Option<ClipCoverage> {
        let Transform2D([a, b, c, d, ..]) = self.frame;
        let determinant = a * d - c * b;
        let spans = (a * a + b * b) * (c * c + d * d);
        let invertible = determinant * determinant > MIN_AXIS_SPREAD * spans && spans.is_finite();
        if !invertible || fringe_width <= 0.0 {
            return None;
        }
        // Each row of the inverse is the gradient of one box coordinate, so
        // dividing by its length makes that coordinate count device pixels
        // across the side it measures - under a skew too.
        let Transform2D([ia, ib, ic, id, ix, iy]) = self.frame.inverse();
        let per_unit = [ia.hypot(ic) * fringe_width, ib.hypot(id) * fringe_width];
        let extent = [self.extent[0] / per_unit[0], self.extent[1] / per_unit[1]];
        if extent[0] < MIN_HALF_EXTENT || extent[1] < MIN_HALF_EXTENT {
            return None;
        }
        let mut radii = [self.radii[0] / per_unit[0], self.radii[1] / per_unit[1]];
        if radii[0] < SQUARE_CORNER_BELOW || radii[1] < SQUARE_CORNER_BELOW {
            radii = [0.0, 0.0];
        }
        Some(ClipCoverage {
            linear: [
                ia / per_unit[0],
                ic / per_unit[0],
                ib / per_unit[1],
                id / per_unit[1],
            ],
            offset: [ix / per_unit[0], iy / per_unit[1]],
            extent,
            radii,
            strays: 0.0,
        })
    }

    /// `other` in this box's frame when the two have parallel sides: its
    /// center, and its half sides and radii along this frame's axes.
    fn alongside(&self, other: &Self) -> Option<([f32; 2], [f32; 2], [f32; 2])> {
        let Transform2D([a, b, c, d, x, y]) = other.frame / self.frame;
        let scale = a.abs().max(b.abs()).max(c.abs()).max(d.abs());
        let aligned = |along: f32, across: f32| across.abs() <= 1e-4 * scale && along.abs() > 0.0;
        if aligned(a, b) && aligned(d, c) {
            Some((
                [x, y],
                [a.abs() * other.extent[0], d.abs() * other.extent[1]],
                [a.abs() * other.radii[0], d.abs() * other.radii[1]],
            ))
        } else if aligned(b, a) && aligned(c, d) {
            Some((
                [x, y],
                [c.abs() * other.extent[1], b.abs() * other.extent[0]],
                [c.abs() * other.radii[1], b.abs() * other.radii[0]],
            ))
        } else {
            None
        }
    }

    /// Whether the box's sides lie along the device axes.
    fn upright(&self) -> bool {
        let Transform2D([a, b, c, d, ..]) = self.frame;
        let scale = a.abs().max(b.abs()).max(c.abs()).max(d.abs());
        let none = |v: f32| v.abs() <= 1e-4 * scale;
        (none(b) && none(c)) || (none(a) && none(d))
    }

    /// One fringe width in the box's own coordinates, across each pair of
    /// its sides.
    fn per_fringe(&self, fringe_width: f32) -> [f32; 2] {
        let Transform2D([ia, ib, ic, id, ..]) = self.frame.inverse();
        [ia.hypot(ic) * fringe_width, ib.hypot(id) * fringe_width]
    }

    /// The upright rect `path` fills under `transform`, if it is one.
    pub(crate) fn upright_rect(path: &Path, transform: &Transform2D) -> Option<Self> {
        if path.verb_count() > MAX_FILL_VERBS {
            return None;
        }
        let fill = Self::fit(path)?.transformed(transform);
        (fill.upright() && fill.radii == [0.0, 0.0]).then_some(fill)
    }

    /// What an upright rect ([`Self::upright_rect`]) filled under this clip
    /// is drawn as, so that an edge the two have in common is antialiased
    /// once: under an upright rect clip, the rect the two share, when it is
    /// at least a pixel thick; under an upright box with round corners that
    /// the rect covers whole, the box itself. `None` for any other fill,
    /// which keeps its outline under the clip's coverage.
    pub(crate) fn rect_fill(&self, fill: &Self, fringe_width: f32) -> Option<RectFill> {
        if !self.upright() {
            return None;
        }
        let fill = *fill;
        if self.radii == [0.0, 0.0] {
            let both = self.intersection_within(&fill, fringe_width, DRAW_SLACK)?;
            return both.coverage(fringe_width).map(|_| RectFill::Shared(both));
        }
        // The rect covers the box when each of its sides lies at or past
        // the box's.
        let ([x, y], half, _) = self.alongside(&fill)?;
        let per_fringe = self.per_fringe(fringe_width);
        let covers = [(x, half[0], 0), (y, half[1], 1)]
            .into_iter()
            .all(|(center, half, axis)| {
                let reach = self.extent[axis] - DRAW_SLACK * per_fringe[axis];
                center - half <= -reach && center + half >= reach
            });
        covers.then(|| {
            RectFill::Covered(Self {
                frame: self.frame,
                extent: [
                    self.extent[0] + per_fringe[0],
                    self.extent[1] + per_fringe[1],
                ],
                radii: [0.0, 0.0],
            })
        })
    }

    /// What both this box and `other` cover, as one box, when their sides
    /// are parallel: exactly for two parallelograms; with round corners, the
    /// box with the nearer of each pair of sides and the corners of one of
    /// the two, when its outline stays within `slack` fringe widths of the
    /// real intersection's - one box inside the other, or two that all but
    /// coincide. `None` for any other overlap, or none.
    fn intersection_within(&self, other: &Self, fringe_width: f32, slack: f32) -> Option<Self> {
        let ([x, y], half, radii) = self.alongside(other)?;
        let low = [
            (x - half[0]).max(-self.extent[0]),
            (y - half[1]).max(-self.extent[1]),
        ];
        let high = [
            (x + half[0]).min(self.extent[0]),
            (y + half[1]).min(self.extent[1]),
        ];
        if low[0] >= high[0] || low[1] >= high[1] {
            return None;
        }
        let center = Transform2D::translation((low[0] + high[0]) * 0.5, (low[1] + high[1]) * 0.5);
        let extent = [(high[0] - low[0]) * 0.5, (high[1] - low[1]) * 0.5];
        let with_corners = |radii: [f32; 2]| Self {
            frame: center * self.frame,
            extent,
            radii: [radii[0].min(extent[0]), radii[1].min(extent[1])],
        };
        if self.radii == [0.0, 0.0] && other.radii == [0.0, 0.0] {
            return Some(with_corners([0.0, 0.0]));
        }
        // A rect whose sides all lie at or past the other box's leaves that
        // box as it is.
        if other.radii == [0.0, 0.0]
            && low == [-self.extent[0], -self.extent[1]]
            && high == self.extent
        {
            return Some(*self);
        }
        if self.radii == [0.0, 0.0]
            && low == [x - half[0], y - half[1]]
            && high == [x + half[0], y + half[1]]
        {
            return Some(with_corners(radii));
        }
        // On the real intersection's outline the further of the two boxes'
        // edges is the one a point is on.
        let (mine, theirs) = (self.coverage(fringe_width)?, other.coverage(fringe_width)?);
        [radii, self.radii]
            .into_iter()
            .map(with_corners)
            .find(|both| {
                both.outline()
                    .all(|point| mine.distance(point).max(theirs.distance(point)).abs() <= slack)
            })
    }

    /// What this clip and `other`, nested in it, clip to together, as one
    /// box within [`CONTAINMENT_SLACK`] ([`Self::intersection_within`]).
    pub(crate) fn intersection(&self, other: &Self, fringe_width: f32) -> Option<Self> {
        self.intersection_within(other, fringe_width, CONTAINMENT_SLACK)
    }

    /// This clip and a scissor - a box of its own, `scissor` - as the one
    /// box and its coverage that draws under both carry in place of the two,
    /// when they make one within [`DRAW_SLACK`]: an edge the two share then
    /// takes coverage once, not the scissor's over the clip's.
    pub(crate) fn with_scissor(
        &self,
        scissor: &Self,
        fringe_width: f32,
    ) -> Option<(Self, ClipCoverage)> {
        let both = self.intersection_within(scissor, fringe_width, DRAW_SLACK)?;
        Some((both, both.coverage(fringe_width)?))
    }

    /// What of `scissor` - a box with square corners - still clips a draw
    /// under this box too: each side of the scissor that this box lies
    /// within, to [`DRAW_SLACK`], moves out past this box's reach, so that
    /// an edge the two share is cut once, by this box. `None` when this box
    /// lies within all four; the scissor as it is when its corners are round
    /// or its sides are not parallel to this box's.
    pub(crate) fn trimmed_scissor(&self, scissor: &Self, fringe_width: f32) -> Option<Self> {
        let Some(([x, y], half, _)) = scissor
            .alongside(self)
            .filter(|_| scissor.radii == [0.0, 0.0])
        else {
            return Some(*scissor);
        };
        let per_fringe = scissor.per_fringe(fringe_width);
        let mut low = [-scissor.extent[0], -scissor.extent[1]];
        let mut high = scissor.extent;
        let mut cuts = false;
        for (axis, (center, half)) in [(x, half[0]), (y, half[1])].into_iter().enumerate() {
            let slack = DRAW_SLACK * per_fringe[axis];
            // This box's coverage ends half a fringe past its side, and the
            // scissor's ramp is half a fringe wide either side of its own.
            let past = 2.0 * per_fringe[axis];
            if low[axis] <= center - half + slack {
                low[axis] = center - half - past;
            } else {
                cuts = true;
            }
            if high[axis] >= center + half - slack {
                high[axis] = center + half + past;
            } else {
                cuts = true;
            }
        }
        cuts.then(|| Self {
            frame: Transform2D::translation((low[0] + high[0]) * 0.5, (low[1] + high[1]) * 0.5)
                * scissor.frame,
            extent: [(high[0] - low[0]) * 0.5, (high[1] - low[1]) * 0.5],
            radii: [0.0, 0.0],
        })
    }

    /// What two boxes with square corners and parallel sides both cover,
    /// exactly; `None` when their sides are not parallel, and a box with no
    /// extent where they do not overlap.
    pub(crate) fn rect_intersection(&self, other: &Self) -> Option<Self> {
        if self.radii != [0.0, 0.0] || other.radii != [0.0, 0.0] {
            return None;
        }
        let ([x, y], half, _) = self.alongside(other)?;
        let low = [
            (x - half[0]).max(-self.extent[0]),
            (y - half[1]).max(-self.extent[1]),
        ];
        let high = [
            (x + half[0]).min(self.extent[0]),
            (y + half[1]).min(self.extent[1]),
        ];
        let high = [high[0].max(low[0]), high[1].max(low[1])];
        Some(Self {
            frame: Transform2D::translation((low[0] + high[0]) * 0.5, (low[1] + high[1]) * 0.5)
                * self.frame,
            extent: [(high[0] - low[0]) * 0.5, (high[1] - low[1]) * 0.5],
            radii: [0.0, 0.0],
        })
    }

    /// Whether this box's sides are parallel to `other`'s.
    pub(crate) fn parallel(&self, other: &Self) -> bool {
        self.alongside(other).is_some()
    }

    /// The part of an outline - `points` in winding order,
    /// in the space this box's frame maps to - that lies inside this box
    /// with square corners: each side drops what lies beyond it, which
    /// leaves the resulting outline (Sutherland and Hodgman). For a concave
    /// outline, any edges bridging separate pieces cancel on the clip sides.
    pub(crate) fn cut_outline(&self, points: impl Iterator<Item = [f32; 2]>) -> Vec<[f32; 2]> {
        let inverse = self.frame.inverse();
        let mut outline: Vec<([f32; 2], [f32; 2])> = points
            .map(|point| {
                let (x, y) = inverse.transform_point(point[0], point[1]);
                (point, [x, y])
            })
            .collect();
        for (axis, sign) in [(0, 1.0), (0, -1.0), (1, 1.0), (1, -1.0)] {
            let beyond = |at: &[f32; 2]| sign * at[axis] - self.extent[axis];
            let mut kept = Vec::with_capacity(outline.len() + 1);
            for (i, &(point, at)) in outline.iter().enumerate() {
                let (next, next_at) = outline[(i + 1) % outline.len()];
                let (here, there) = (beyond(&at), beyond(&next_at));
                if here <= 0.0 {
                    kept.push((point, at));
                }
                if (here <= 0.0) != (there <= 0.0) {
                    let t = here / (here - there);
                    let lerp = |a: [f32; 2], b: [f32; 2]| {
                        [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
                    };
                    kept.push((lerp(point, next), lerp(at, next_at)));
                }
            }
            outline = kept;
            if outline.is_empty() {
                break;
            }
        }
        outline.into_iter().map(|(point, _)| point).collect()
    }

    /// The device rectangle a box's corners span, as a path's bounds are.
    pub(crate) fn bounds(&self) -> Bounds {
        Bounds::from_points(
            [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]].map(|[x, y]| {
                self.frame
                    .transform_point(x * self.extent[0], y * self.extent[1])
            }),
        )
    }

    pub(crate) fn pixel_aligned_rect(&self) -> bool {
        let Transform2D([a, b, c, d, ..]) = self.frame;
        if self.radii != [0.0, 0.0] || !((b == 0.0 && c == 0.0) || (a == 0.0 && d == 0.0)) {
            return false;
        }
        let b = self.bounds();
        // Device-aligned capture bounds pass through logical coordinates.
        // Ignore rounding below a quarter of the coverage mask's grid step.
        [b.minx, b.miny, b.maxx, b.maxy]
            .into_iter()
            .all(|edge| (edge - edge.round()).abs() <= 1.0 / 1024.0)
    }

    /// The box as a path in its own frame, for the stencil.
    pub(crate) fn path(&self) -> Path {
        let ([ex, ey], [rx, ry]) = (self.extent, self.radii);
        let mut path = Path::new();
        if rx <= 0.0 {
            path.rect(-ex, -ey, 2.0 * ex, 2.0 * ey);
            return path;
        }
        // A quarter ellipse as one cubic: handles this far short of the corner.
        let (hx, hy) = (rx * (1.0 - KAPPA90), ry * (1.0 - KAPPA90));
        path.move_to(-ex + rx, -ey);
        path.line_to(ex - rx, -ey);
        path.bezier_to(ex - hx, -ey, ex, -ey + hy, ex, -ey + ry);
        path.line_to(ex, ey - ry);
        path.bezier_to(ex, ey - hy, ex - hx, ey, ex - rx, ey);
        path.line_to(-ex + rx, ey);
        path.bezier_to(-ex + hx, ey, -ex, ey - hy, -ex, ey - ry);
        path.line_to(-ex, -ey + ry);
        path.bezier_to(-ex, -ey + hy, -ex + hx, -ey, -ex + rx, -ey);
        path.close();
        path
    }

    /// Points along the box's outline in the space its frame maps to: each
    /// corner's arc from one side to the next, which for a sharp corner is
    /// the corner itself.
    fn outline(&self) -> impl Iterator<Item = [f32; 2]> + '_ {
        [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]]
            .into_iter()
            .flat_map(move |[sx, sy]: [f32; 2]| {
                CORNER_ARC.into_iter().map(move |[cos, sin]| {
                    let x = self.extent[0] - self.radii[0] * (1.0 - cos);
                    let y = self.extent[1] - self.radii[1] * (1.0 - sin);
                    let (x, y) = self.frame.transform_point(x * sx, y * sy);
                    [x, y]
                })
            })
    }
}

impl ClipCoverage {
    /// A coverage of one at every position: a box no fragment is outside.
    pub(crate) const EVERYWHERE: Self = Self {
        linear: [0.0; 4],
        offset: [0.0; 2],
        extent: [1.0; 2],
        radii: [0.0; 2],
        strays: 0.0,
    };

    /// The coverage of a box whose fitted outline strays `strays` fringe
    /// widths outside its round corners.
    pub(crate) fn straying(self, strays: f32) -> Self {
        Self { strays, ..self }
    }

    /// The ten floats both backends' shaders read (`clipMask`): where the
    /// corners' ellipses are centered, the linear part by rows, the offset,
    /// and the half extents grown by the half fringe a side's ramp reaches.
    pub(crate) fn uniform_rows(&self) -> [f32; 10] {
        let inner = if self.radii[0] > 0.0 {
            [
                self.extent[0] - self.radii[0],
                self.extent[1] - self.radii[1],
            ]
        } else {
            [NO_CORNERS; 2]
        };
        let [a, b, c, d] = self.linear;
        let outer = [self.extent[0] + 0.5, self.extent[1] + 0.5];
        [
            inner[0],
            inner[1],
            a,
            b,
            c,
            d,
            self.offset[0],
            self.offset[1],
            outer[0],
            outer[1],
        ]
    }

    /// Signed distance from the box's edge at a device position, in fringe
    /// widths and negative inside: what the fragment shaders' coverage is
    /// half a fringe minus.
    pub(crate) fn distance(&self, point: [f32; 2]) -> f32 {
        self.locate(point).0
    }

    /// A position's [`Self::distance`], and whether it lies off one of the
    /// box's round corners - the ends of the arc with it - or off a side.
    fn locate(&self, [x, y]: [f32; 2]) -> (f32, bool) {
        let u = [
            self.linear[0] * x + self.linear[1] * y + self.offset[0],
            self.linear[2] * x + self.linear[3] * y + self.offset[1],
        ];
        let side = [u[0].abs() - self.extent[0], u[1].abs() - self.extent[1]];
        let corner = [side[0] + self.radii[0], side[1] + self.radii[1]];
        let round = self.radii[0] > 0.0 && corner[0] >= 0.0 && corner[1] >= 0.0;
        if round && corner[0] > 0.0 && corner[1] > 0.0 {
            // k1 is one on the corner's ellipse; its gradient in device
            // pixels is g along the frame's rows, which are unit vectors but
            // stand at a right angle only without a skew.
            let k = [corner[0] / self.radii[0], corner[1] / self.radii[1]];
            let k1 = k[0].hypot(k[1]);
            let g = [k[0] / self.radii[0], k[1] / self.radii[1]];
            let lean = (self.linear[0] * self.linear[2] + self.linear[1] * self.linear[3])
                * u[0].signum()
                * u[1].signum();
            let distance =
                (k1 - 1.0) * k1 / (g[0] * g[0] + g[1] * g[1] + 2.0 * g[0] * g[1] * lean).sqrt();
            (distance, true)
        } else {
            (side[0].max(side[1]), round)
        }
    }

    /// How far a device position is outside the clip as it was given, in
    /// fringe widths: its [`Self::distance`] from the box, less off a round
    /// corner what the outline the box was fitted to strays outside it and
    /// the `straddle` the point may stand off its curve.
    fn outside(&self, point: [f32; 2], straddle: f32) -> f32 {
        let (distance, round) = self.locate(point);
        if round {
            distance - self.strays - straddle
        } else {
            distance
        }
    }

    /// The device rectangle outside which the coverage is zero - the box out
    /// to where its sides' ramps end - or `None` for a coverage of one
    /// everywhere.
    pub(crate) fn reach(&self) -> Option<Bounds> {
        self.bounds(0.5)
    }

    /// The device bounds of the box with each side `margin` fringe widths
    /// further out; `None` for a coverage of one everywhere.
    fn bounds(&self, margin: f32) -> Option<Bounds> {
        let [a, b, c, d] = self.linear;
        let determinant = a * d - b * c;
        if determinant == 0.0 {
            return None;
        }
        // The inverse of the linear part takes the box's half sides back
        // to device pixels.
        let outer = [self.extent[0] + margin, self.extent[1] + margin];
        let half = [
            (d.abs() * outer[0] + b.abs() * outer[1]) / determinant.abs(),
            (c.abs() * outer[0] + a.abs() * outer[1]) / determinant.abs(),
        ];
        let center = [
            (b * self.offset[1] - d * self.offset[0]) / determinant,
            (c * self.offset[0] - a * self.offset[1]) / determinant,
        ];
        Some(Bounds {
            minx: center[0] - half[0],
            miny: center[1] - half[1],
            maxx: center[0] + half[0],
            maxy: center[1] + half[1],
        })
    }

    /// Whether the clip as it was given ([`Self::outside`]) holds a
    /// rectangle of device pixels whole, within [`DRAW_SLACK`]: a draw that
    /// stays inside it has nothing clipped, and along an edge it shares
    /// with the box its own antialiasing is its coverage.
    pub(crate) fn holds(&self, bounds: &Bounds) -> bool {
        if self.radii == [0.0; 2] {
            // Between two parallel sides the rectangle's corners reach as
            // far from its center as its half sides do along the row.
            let center = [
                (bounds.minx + bounds.maxx) * 0.5,
                (bounds.miny + bounds.maxy) * 0.5,
            ];
            let half = [
                (bounds.maxx - bounds.minx) * 0.5,
                (bounds.maxy - bounds.miny) * 0.5,
            ];
            return [0, 1].into_iter().all(|axis| {
                let [a, b] = [self.linear[2 * axis], self.linear[2 * axis + 1]];
                let at = a * center[0] + b * center[1] + self.offset[axis];
                at.abs() + a.abs() * half[0] + b.abs() * half[1] - self.extent[axis] <= DRAW_SLACK
            });
        }
        [
            [bounds.minx, bounds.miny],
            [bounds.maxx, bounds.miny],
            [bounds.maxx, bounds.maxy],
            [bounds.minx, bounds.maxy],
        ]
        .into_iter()
        .all(|corner| self.outside(corner, 0.0) <= DRAW_SLACK)
    }

    /// Whether the clip as it was given holds a draw whole, within
    /// [`DRAW_SLACK`], by the points of its outline: each one inside, with
    /// the `spread` - in fringe widths - the draw reaches around it, a
    /// stroke's half width, and off a round corner with the `straddle` a
    /// point between two chords may stand off its curve. The box is convex,
    /// so what lies between the points is inside with them; a rounded rect
    /// filled under its own outline as a clip is held where its bounds,
    /// which stand past the corners, are not. The points
    /// are looked at only where they can tell more than `bounds`, the
    /// draw's, do: not for a draw that reaches past the box's own bounds,
    /// nor under an upright box with square corners, which holds the points
    /// when it holds the bounds. Around a point the distance must be exact,
    /// which it is with square or circular corners and no skew: no other
    /// box holds a stroke this way.
    pub(crate) fn holds_outline(
        &self,
        bounds: &Bounds,
        points: impl Iterator<Item = ([f32; 2], bool)>,
        spread: f32,
        straddle: f32,
    ) -> bool {
        // The draw's bounds come from its points, so they stand out as far.
        let Some(own) = self.bounds(DRAW_SLACK + self.strays + straddle) else {
            return true;
        };
        let [a, b, c, d] = self.linear;
        let upright = (b == 0.0 && c == 0.0) || (a == 0.0 && d == 0.0);
        let square = self.radii == [0.0; 2];
        let past = bounds.minx < own.minx
            || bounds.miny < own.miny
            || bounds.maxx > own.maxx
            || bounds.maxy > own.maxy;
        if past || (upright && square) {
            return false;
        }
        let exact = square || (self.radii[0] == self.radii[1] && (a * c + b * d).abs() <= 1e-4);
        if spread > 0.0 && !exact {
            return false;
        }
        let mut points = points.peekable();
        points.peek().is_some()
            && points.all(|(point, between_chords)| {
                self.outside(point, if between_chords { straddle } else { 0.0 }) + spread
                    <= DRAW_SLACK
            })
    }

    /// Whether `other` lies inside this box, within [`CONTAINMENT_SLACK`],
    /// so that clipping to both is clipping to `other`.
    pub(crate) fn contains(&self, other: &RoundedBox) -> bool {
        other
            .outline()
            .all(|point| self.distance(point) <= CONTAINMENT_SLACK)
    }
}

/// The path's single contour as its start and its segments, closed; `None`
/// for an empty path or one with a second contour.
fn contour(path: &Path) -> Option<([f32; 2], Vec<Segment>)> {
    let mut start: Option<[f32; 2]> = None;
    let mut last = [0.0, 0.0];
    let mut segments = Vec::with_capacity(path.verb_count());
    let mut closed = false;
    for verb in path.verbs() {
        match verb {
            Verb::MoveTo(x, y) => {
                if !segments.is_empty() {
                    return None;
                }
                start = Some([x, y]);
                last = [x, y];
            }
            Verb::LineTo(x, y) => {
                if closed || start.is_none() {
                    return None;
                }
                if [x, y] != last {
                    segments.push(Segment::Line([x, y]));
                    last = [x, y];
                }
            }
            Verb::BezierTo(c1x, c1y, c2x, c2y, x, y) => {
                if closed || start.is_none() {
                    return None;
                }
                segments.push(Segment::Cubic([c1x, c1y], [c2x, c2y], [x, y]));
                last = [x, y];
            }
            Verb::Close => closed = true,
            Verb::Solid | Verb::Hole => {}
        }
    }
    let start = start?;
    if last != start {
        segments.push(Segment::Line(start));
    }
    (!segments.is_empty()).then_some((start, segments))
}
