use super::{
    TileCells, TileGrid, TileSurfaces, move_tile_box_with_surfaces, tile_contact_cell_with_surfaces,
};
use crate::{Length, Point2D, Vector2D};

/// Slope IDs describe solid right triangles in Y-down tile coordinates.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct TileTerrain<'a> {
    pub surfaces: TileSurfaces<'a>,
    pub rise_right: TileCells<'a>,
    pub rise_left: TileCells<'a>,
}

impl TileTerrain<'_> {
    fn has_slopes(self) -> bool {
        self.rise_right.len() > 0 || self.rise_left.len() > 0
    }
}

const EPSILON: f64 = 1e-7;
const TIME_EPSILON: f64 = 32.0 * f64::EPSILON;

type Pair = [f64; 2];

fn dot(a: Pair, b: Pair) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn offset(start: Pair, delta: Pair, amount: f64) -> Pair {
    [start[0] + delta[0] * amount, start[1] + delta[1] * amount]
}

fn point([x, y]: Pair) -> Point2D {
    Point2D::new(Length(x), Length(y))
}

#[derive(Clone, Copy)]
struct Plane {
    normal: Pair,
    offset: f64,
}

impl Plane {
    fn gap(self, point: Pair) -> f64 {
        self.offset - dot(self.normal, point)
    }
}

struct Shape {
    min: Pair,
    max: Pair,
    incline: Option<Plane>,
    slope_bottom: f64,
    platform: bool,
}

impl Shape {
    fn planes(&self) -> impl Iterator<Item = Plane> {
        [
            Plane {
                normal: [-1.0, 0.0],
                offset: -self.min[0],
            },
            Plane {
                normal: [1.0, 0.0],
                offset: self.max[0],
            },
            Plane {
                normal: [0.0, -1.0],
                offset: -self.min[1],
            },
            Plane {
                normal: [0.0, 1.0],
                offset: self.max[1],
            },
        ]
        .into_iter()
        .chain(self.incline)
    }

    fn spans(&self, axis: usize, coordinate: f64) -> bool {
        coordinate > self.min[axis] + EPSILON && coordinate < self.max[axis] - EPSILON
    }

    fn touches(&self, position: Pair, axis: usize, direction: f64) -> bool {
        if !self.spans(1 - axis, position[1 - axis]) {
            return false;
        }
        if self.platform {
            return axis == 1 && direction > 0.0 && (position[1] - self.min[1]).abs() <= EPSILON;
        }
        self.planes().all(|plane| plane.gap(position) >= -EPSILON)
            && self.planes().any(|plane| {
                plane.normal[axis] * direction < 0.0
                    && (axis == 1 && direction > 0.0 || plane.normal[1 - axis] == 0.0)
                    && plane.gap(position).abs() <= EPSILON
            })
    }

    fn cast(&self, origin: Pair, motion: Pair) -> Option<Hit> {
        if self.platform {
            let distance = self.min[1] - origin[1];
            if motion[1] <= 0.0 || distance < -EPSILON || distance > motion[1] {
                return None;
            }
            let time = (distance / motion[1]).max(0.0);
            return self.spans(0, origin[0] + motion[0] * time).then_some(Hit {
                time,
                normal: [0.0, -1.0],
                slope_range: None,
            });
        }

        // A box swept against a tile is a point swept against the expanded tile.
        // Clip its movement interval against each outward face of that convex shape.
        let mut entry = f64::NEG_INFINITY;
        let mut exit = f64::INFINITY;
        let mut normal = [0.0; 2];
        for plane in self.planes() {
            let gap = plane.gap(origin);
            let gap = if gap.abs() <= EPSILON { 0.0 } else { gap };
            let speed = dot(plane.normal, motion);
            if speed < -EPSILON {
                let time = gap / speed;
                if time > entry + TIME_EPSILON
                    || ((time - entry).abs() <= TIME_EPSILON && plane.normal[1] < normal[1])
                {
                    normal = plane.normal;
                }
                entry = entry.max(time);
            } else if speed > EPSILON {
                exit = exit.min(gap / speed);
            } else if gap <= EPSILON {
                // A path running along an edge never enters the solid interior.
                return None;
            }
        }
        let time = entry.max(0.0);
        if time > 1.0 || exit <= time + TIME_EPSILON || entry < -EPSILON {
            return None;
        }
        Some(Hit {
            time,
            normal,
            slope_range: (normal[0] != 0.0 && normal[1] < 0.0)
                .then_some([self.min[1], self.slope_bottom]),
        })
    }
}

struct Hit {
    time: f64,
    normal: Pair,
    slope_range: Option<Pair>,
}

struct Terrain<'a> {
    grid: TileGrid<'a>,
    step: Pair,
    half: Pair,
    kinds: TileTerrain<'a>,
}

impl<'a> Terrain<'a> {
    fn new(
        cells: TileCells<'a>,
        columns: i64,
        size: [Length; 2],
        half_size: Vector2D,
        kinds: TileTerrain<'a>,
    ) -> Option<Self> {
        let step = size.map(|value| value.0);
        let half = [half_size.x.0, half_size.y.0];
        if !step
            .into_iter()
            .chain(half)
            .all(|value| value.is_finite() && value > 0.0)
        {
            return None;
        }
        Some(Self {
            grid: TileGrid::new(cells, columns)?,
            step,
            half,
            kinds,
        })
    }

    fn shape(&self, cell: [usize; 2]) -> Option<Shape> {
        let value = self.grid.tile(cell)?;
        let solid = self.kinds.surfaces.blocking.contains(value);
        let right = !solid && self.kinds.rise_right.contains(value);
        let left = !solid && !right && self.kinds.rise_left.contains(value);
        let platform = !solid
            && !right
            && !left
            && self.kinds.surfaces.permits_platform_at(cell[1])
            && self.kinds.surfaces.one_way.contains(value);
        if !(solid || right || left || platform) {
            return None;
        }

        let [width, height] = self.step;
        let x = cell[0] as f64 * width;
        let y = cell[1] as f64 * height;
        let min = [x - self.half[0], y - self.half[1]];
        let max = [x + width + self.half[0], y + height + self.half[1]];
        if !min.into_iter().chain(max).all(f64::is_finite) {
            return None;
        }
        let incline = (right || left).then(|| {
            let scale = width.max(height);
            let run = width / scale;
            let rise = height / scale;
            let length = run.hypot(rise);
            let normal = [
                if right { -rise / length } else { rise / length },
                -run / length,
            ];
            let corner = [if right { x } else { x + width }, y + height];
            let expansion = normal[0].abs() * self.half[0] + normal[1].abs() * self.half[1];
            Plane {
                normal,
                offset: dot(normal, corner) + expansion,
            }
        });
        Some(Shape {
            min,
            max,
            incline,
            slope_bottom: y + height - self.half[1],
            platform,
        })
    }

    fn nearby(&self, from: Pair, to: Pair) -> impl Iterator<Item = (usize, Shape)> + '_ {
        let range = |axis: usize| {
            self.grid.span(
                axis,
                from[axis].min(to[axis]) - self.half[axis] - EPSILON,
                from[axis].max(to[axis]) + self.half[axis] + EPSILON,
                self.step[axis],
            )
        };
        let cols = range(0);
        range(1).flat_map(move |row| {
            cols.clone().filter_map(move |col| {
                let cell = [col, row];
                Some((self.grid.index(cell)?, self.shape(cell)?))
            })
        })
    }

    fn contact(&self, position: Pair, axis: usize, direction: f64) -> Option<(usize, Shape)> {
        // Keep the existing preference for a solid on a shared boundary.
        self.nearby(position, position)
            .filter(|(_, shape)| shape.touches(position, axis, direction))
            .min_by_key(|(index, shape)| (shape.platform, *index))
    }

    fn cast(&self, origin: Pair, motion: Pair) -> Option<Hit> {
        self.nearby(origin, offset(origin, motion, 1.0))
            .filter_map(|(_, shape)| shape.cast(origin, motion))
            .min_by(|a, b| a.time.total_cmp(&b.time))
    }
}

#[doc(hidden)]
pub fn tile_box_clear(
    cells: TileCells<'_>,
    columns: i64,
    size: [Length; 2],
    center: Point2D,
    half_size: Vector2D,
    kinds: TileTerrain<'_>,
) -> bool {
    let position = [center.x.0, center.y.0];
    position.into_iter().all(f64::is_finite)
        && Terrain::new(cells, columns, size, half_size, kinds).is_some_and(|terrain| {
            !terrain.nearby(position, position).any(|(_, shape)| {
                !shape.platform && shape.planes().all(|plane| plane.gap(position) > EPSILON)
            })
        })
}

#[doc(hidden)]
pub fn tile_terrain_contact_cell(
    cells: TileCells<'_>,
    columns: i64,
    size: [Length; 2],
    center: Point2D,
    half_size: Vector2D,
    face: Vector2D,
    kinds: TileTerrain<'_>,
) -> i64 {
    if !kinds.has_slopes() {
        return tile_contact_cell_with_surfaces(
            cells,
            columns,
            size,
            center,
            half_size,
            face,
            kinds.surfaces,
        );
    }
    let get = || {
        let position = [center.x.0, center.y.0];
        let direction = [face.x.0, face.y.0];
        if !position.into_iter().chain(direction).all(f64::is_finite) {
            return None;
        }
        let axis = match (direction[0] != 0.0, direction[1] != 0.0) {
            (true, false) => 0,
            (false, true) => 1,
            _ => return None,
        };
        let terrain = Terrain::new(cells, columns, size, half_size, kinds)?;
        let (index, _) = terrain.contact(position, axis, direction[axis].signum())?;
        i64::try_from(index).ok()
    };
    get().unwrap_or(-1)
}

#[doc(hidden)]
pub fn move_tile_terrain_box(
    cells: TileCells<'_>,
    columns: i64,
    size: [Length; 2],
    center: Point2D,
    half_size: Vector2D,
    displacement: Vector2D,
    kinds: TileTerrain<'_>,
) -> Point2D {
    if !kinds.has_slopes() {
        return move_tile_box_with_surfaces(
            cells,
            columns,
            size,
            center,
            half_size,
            displacement,
            kinds.surfaces,
        );
    }
    let start = [center.x.0, center.y.0];
    let delta = [displacement.x.0, displacement.y.0];
    let Some(terrain) = Terrain::new(cells, columns, size, half_size, kinds) else {
        return center;
    };
    if !start
        .into_iter()
        .zip(delta)
        .zip(terrain.half)
        .all(|((start, delta), half)| (start.abs() + delta.abs() + half).is_finite())
    {
        return center;
    }

    let mut position = start;
    let mut remaining = delta;
    for _ in 0..6 {
        if remaining.into_iter().all(|value| value.abs() <= EPSILON) {
            break;
        }
        let Some(hit) = terrain.cast(position, remaining) else {
            position = offset(position, remaining, 1.0);
            break;
        };
        position = offset(position, remaining, hit.time);
        remaining = offset([0.0, 0.0], remaining, 1.0 - hit.time);
        if let Some([top, bottom]) = hit.slope_range {
            // Follow the tangent only as far as the finite incline. Continue
            // the unused motion on the other side of the seam.
            let climb = -hit.normal[0] * remaining[0] / hit.normal[1];
            let y = (position[1] + climb).clamp(top, bottom);
            let fraction = if climb == 0.0 {
                1.0
            } else {
                ((y - position[1]) / climb).clamp(0.0, 1.0)
            };
            let travel = [remaining[0] * fraction, y - position[1]];
            if let Some(blocker) = terrain.cast(position, travel)
                && blocker.time < 1.0 - TIME_EPSILON
            {
                position = offset(position, travel, blocker.time);
                break;
            }
            position = [position[0] + travel[0], y];
            remaining = offset([0.0, 0.0], remaining, 1.0 - fraction);
        } else {
            remaining[usize::from(hit.normal[1] != 0.0)] = 0.0;
        }
    }

    // Descending takes the box away from its supporting normal. Follow an incline
    // only from existing support and only by the height implied by the actual run.
    let run = (position[0] - start[0]).abs();
    if run > EPSILON
        && delta[1] >= 0.0
        && let Some((_, support)) = terrain.contact(start, 1, 1.0)
    {
        let drop = terrain.step[1] * (run / terrain.step[0]).min(1.0);
        if let Some(hit) = terrain.cast(position, [0.0, drop])
            && (hit.slope_range.is_some() || support.incline.is_some())
        {
            position[1] += drop * hit.time;
        }
    }
    point(position)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: [Length; 2] = [Length(40.0), Length(32.0)];
    const HALF: Vector2D = Vector2D::new(Length(4.0), Length(6.0));
    const HILL: &[i64] = &[-1, -1, -1, -1, -1, -1, 3, 1, 4, -1, 1, 1, 1, 1, 1];
    const KINDS: TileTerrain<'static> = TileTerrain {
        surfaces: TileSurfaces {
            blocking: TileCells::Slice(&[1]),
            one_way: TileCells::Slice(&[2]),
            ignored_platform_row: -1,
        },
        rise_right: TileCells::Slice(&[3]),
        rise_left: TileCells::Slice(&[4]),
    };

    fn motion(dx: f64, dy: f64) -> Vector2D {
        Vector2D::new(Length(dx), Length(dy))
    }

    fn near(actual: Point2D, expected: Pair) {
        assert!(
            (actual.x.0 - expected[0]).abs() <= EPSILON
                && (actual.y.0 - expected[1]).abs() <= EPSILON,
            "{actual:?} vs {expected:?}"
        );
    }

    #[test]
    fn walking_crosses_the_two_seams_and_follows_the_slope_down() {
        let cells = TileCells::Slice(HILL);
        let mut at = point([20.0, 58.0]);
        for step in 1..=32 {
            at = move_tile_terrain_box(cells, 5, SIZE, at, HALF, motion(5.0, 0.5), KINDS);
            let x = 20.0 + 5.0 * f64::from(step);
            let right = 58.0 - ((x + 4.0 - 40.0) * 0.8).clamp(0.0, 32.0);
            let left = 26.0 + ((x - 4.0 - 120.0) * 0.8).clamp(0.0, 32.0);
            near(at, [x, if x < 100.0 { right } else { left }]);
            assert!(
                tile_terrain_contact_cell(cells, 5, SIZE, at, HALF, motion(0.0, 1.0), KINDS) >= 0
            );
            assert!(tile_box_clear(cells, 5, SIZE, at, HALF, KINDS));
        }
        for _ in 1..=32 {
            at = move_tile_terrain_box(cells, 5, SIZE, at, HALF, motion(-5.0, 0.5), KINDS);
            assert!(
                tile_terrain_contact_cell(cells, 5, SIZE, at, HALF, motion(0.0, 1.0), KINDS) >= 0
            );
        }
        near(at, [20.0, 58.0]);
    }

    #[test]
    fn fast_descents_land_and_the_high_side_and_underside_remain_solid() {
        let cells = TileCells::Slice(&[-1, -1, -1, -1, -1, -1, 3, -1, 4, -1]);
        let landed = move_tile_terrain_box(
            cells,
            5,
            SIZE,
            point([60.0, 0.0]),
            HALF,
            motion(0.0, 200.0),
            KINDS,
        );
        near(landed, [60.0, 38.8]);
        assert!(tile_box_clear(cells, 5, SIZE, landed, HALF, KINDS));
        assert!(!tile_box_clear(
            cells,
            5,
            SIZE,
            point([60.0, 40.0]),
            HALF,
            KINDS
        ));
        let wall = move_tile_terrain_box(
            cells,
            5,
            SIZE,
            point([104.0, 56.0]),
            HALF,
            motion(-80.0, 0.0),
            KINDS,
        );
        near(wall, [84.0, 56.0]);
        let ceiling = move_tile_terrain_box(
            cells,
            5,
            SIZE,
            point([60.0, 90.0]),
            HALF,
            motion(0.0, -90.0),
            KINDS,
        );
        near(ceiling, [60.0, 70.0]);
    }

    #[test]
    fn one_way_decks_still_allow_rising_and_dropping_over_a_slope() {
        let cells = TileCells::Slice(&[-1, 2, 3]);
        let from = point([20.0, 0.0]);
        let landed = move_tile_terrain_box(cells, 1, SIZE, from, HALF, motion(0.0, 120.0), KINDS);
        near(landed, [20.0, 26.0]);
        let drop = TileTerrain {
            surfaces: TileSurfaces {
                ignored_platform_row: 1,
                ..KINDS.surfaces
            },
            ..KINDS
        };
        let lower = move_tile_terrain_box(cells, 1, SIZE, landed, HALF, motion(0.0, 120.0), drop);
        near(lower, [20.0, 70.8]);
        let jumped = move_tile_terrain_box(
            cells,
            1,
            SIZE,
            point([20.0, 50.0]),
            HALF,
            motion(0.0, -40.0),
            KINDS,
        );
        near(jumped, [20.0, 10.0]);
    }
}
