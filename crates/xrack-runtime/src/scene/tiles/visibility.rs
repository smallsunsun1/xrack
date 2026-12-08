use std::{f64::consts::TAU, fmt::Write};

use super::{TileCells, TileGrid};
use crate::{Color, Length, Point2D, TextureData2D, VecModel};

const MAX_LIGHT_SIDE: usize = 128;
const MAX_LIGHT_CELLS: usize = 4096;
const MAX_EXPLORATION_CELLS: usize = 65_536;
const MAX_FOG_DIMENSION: usize = 4096;
const CORNER_ANGLE: f64 = 1e-7;

/// A clipped portion of the tile grid. Work in cell units so the same
/// traversal applies to square and rectangular tiles.
struct OcclusionGrid {
    lower: [f64; 2],
    upper: [f64; 2],
    first: [i64; 2],
    size: [usize; 2],
    opaque: Vec<bool>,
}

struct RayStop {
    distance: f64,
    blocker: Option<[i64; 2]>,
}

struct TileVisibility<'a> {
    grid: TileGrid<'a>,
    occlusion: OcclusionGrid,
    origin: [f64; 2],
    sides: [f64; 2],
}

impl<'a> TileVisibility<'a> {
    fn new(
        cells: TileCells<'a>,
        columns: i64,
        cell_size: [Length; 2],
        source: Point2D,
        radius: Length,
        blocking: TileCells<'_>,
    ) -> Option<Self> {
        let sides = cell_size.map(|length| length.0);
        if !sides.iter().all(|size| size.is_finite() && *size > 0.0)
            || !radius.0.is_finite()
            || radius.0 <= 0.0
        {
            return None;
        }
        let grid = TileGrid::new(cells, columns)?;
        if grid.size().iter().any(|&side| side > i32::MAX as usize) {
            return None;
        }
        let origin = [source.x.0 / sides[0], source.y.0 / sides[1]];
        let extent = grid.size().map(|side| side as f64);
        if !(0..2).all(|axis| origin[axis] >= 0.0 && origin[axis] < extent[axis]) {
            return None;
        }
        let lower = [0, 1].map(|axis| (origin[axis] - radius.0 / sides[axis]).max(0.0));
        let upper = [0, 1].map(|axis| (origin[axis] + radius.0 / sides[axis]).min(extent[axis]));
        if (0..2).any(|axis| lower[axis] >= upper[axis]) {
            return None;
        }
        let occlusion = OcclusionGrid::new(cells, &grid, lower, upper, blocking)?;
        if occlusion.solid(origin.map(|value| value.floor() as i64)) {
            return None;
        }
        Some(Self {
            grid,
            occlusion,
            origin,
            sides,
        })
    }
}

impl OcclusionGrid {
    fn new(
        cells: TileCells<'_>,
        grid: &TileGrid<'_>,
        lower: [f64; 2],
        upper: [f64; 2],
        blocking: TileCells<'_>,
    ) -> Option<Self> {
        let first = lower.map(|value| value.floor() as i64);
        let last = upper.map(|value| value.ceil() as i64);
        let size = [
            usize::try_from(last[0] - first[0]).ok()?,
            usize::try_from(last[1] - first[1]).ok()?,
        ];
        if size
            .into_iter()
            .any(|side| side == 0 || side > MAX_LIGHT_SIDE)
            || size[0] * size[1] > MAX_LIGHT_CELLS
        {
            return None;
        }
        let blocking = blocking.as_set();
        let mut opaque = Vec::with_capacity(size[0] * size[1]);
        for row in first[1]..last[1] {
            for column in first[0]..last[0] {
                let tile = grid
                    .index([column as usize, row as usize])
                    .and_then(|index| cells.get(index));
                opaque.push(tile.is_none_or(|tile| blocking.contains(&tile)));
            }
        }
        Some(Self {
            lower,
            upper,
            first,
            size,
            opaque,
        })
    }

    fn solid(&self, cell: [i64; 2]) -> bool {
        let [x, y] = [cell[0] - self.first[0], cell[1] - self.first[1]];
        if x < 0 || y < 0 || x as usize >= self.size[0] || y as usize >= self.size[1] {
            return true;
        }
        self.opaque[y as usize * self.size[0] + x as usize]
    }

    fn angles(&self, origin: [f64; 2]) -> Vec<f64> {
        let mut angles = Vec::new();
        for row in 0..=self.size[1] {
            for column in 0..=self.size[0] {
                let [x, y] = [self.first[0] + column as i64, self.first[1] + row as i64];
                let pattern = u8::from(self.solid([x - 1, y - 1]))
                    | u8::from(self.solid([x, y - 1])) << 1
                    | u8::from(self.solid([x - 1, y])) << 2
                    | u8::from(self.solid([x, y])) << 3;
                // Straight runs have no angular event. Diagonal neighbors
                // still have a corner that closes their seam.
                if !matches!(pattern.count_ones(), 1 | 3) && !matches!(pattern, 0b0110 | 0b1001) {
                    continue;
                }
                let dx = (x as f64).clamp(self.lower[0], self.upper[0]) - origin[0];
                let dy = (y as f64).clamp(self.lower[1], self.upper[1]) - origin[1];
                if dx != 0.0 || dy != 0.0 {
                    let angle = dy.atan2(dx);
                    angles.push((angle - CORNER_ANGLE).rem_euclid(TAU));
                    angles.push((angle + CORNER_ANGLE).rem_euclid(TAU));
                }
            }
        }
        angles.sort_unstable_by(f64::total_cmp);
        angles.dedup_by(|a, b| (*a - *b).abs() < 1e-12);
        angles
    }

    fn trace(&self, origin: [f64; 2], direction: [f64; 2], limit: f64) -> RayStop {
        let mut cell = origin.map(|value| value.floor() as i64);
        let steps = direction.map(|value| if value < 0.0 { -1 } else { 1 });
        let interval = direction.map(|value| value.abs().recip());
        let mut next = [0, 1].map(|axis| {
            let boundary = cell[axis] + i64::from(steps[axis] > 0);
            if direction[axis] == 0.0 {
                f64::INFINITY
            } else {
                (boundary as f64 - origin[axis]) / direction[axis]
            }
        });
        loop {
            let hit = next[0].min(next[1]);
            if hit >= limit {
                return RayStop {
                    distance: limit,
                    blocker: None,
                };
            }
            if (next[0] - next[1]).abs() <= 1e-10 {
                let side_cells = [[cell[0] + steps[0], cell[1]], [cell[0], cell[1] + steps[1]]];
                if let Some(blocker) = side_cells.into_iter().find(|&side| self.solid(side)) {
                    return RayStop {
                        distance: hit,
                        blocker: Some(blocker),
                    };
                }
                cell = [cell[0] + steps[0], cell[1] + steps[1]];
                next = [next[0] + interval[0], next[1] + interval[1]];
            } else {
                let axis = usize::from(next[1] < next[0]);
                cell[axis] += steps[axis];
                next[axis] += interval[axis];
            }
            if self.solid(cell) {
                return RayStop {
                    distance: hit,
                    blocker: Some(cell),
                };
            }
        }
    }

    fn cast(&self, origin: [f64; 2], direction: [f64; 2]) -> [f64; 2] {
        let limit = [0, 1].map(|axis| match direction[axis] {
            value if value > 0.0 => (self.upper[axis] - origin[axis]) / value,
            value if value < 0.0 => (self.lower[axis] - origin[axis]) / value,
            _ => f64::INFINITY,
        });
        let distance = self
            .trace(origin, direction, limit[0].min(limit[1]))
            .distance;
        [
            origin[0] + direction[0] * distance,
            origin[1] + direction[1] * distance,
        ]
    }
}

/// Find the polygon visible from a map-local point, clipped to a square radius.
#[doc(hidden)]
pub fn tile_visibility_path(
    cells: TileCells<'_>,
    columns: i64,
    cell_size: [Length; 2],
    source: Point2D,
    radius: Length,
    blocking: TileCells<'_>,
) -> String {
    let path = || {
        let TileVisibility {
            occlusion,
            origin,
            sides,
            ..
        } = TileVisibility::new(cells, columns, cell_size, source, radius, blocking)?;
        let angles = occlusion.angles(origin);
        if angles.len() < 3 {
            return None;
        }
        let mut path = String::new();
        for (index, angle) in angles.into_iter().enumerate() {
            let (sin, cos) = angle.sin_cos();
            let [x, y] = occlusion.cast(origin, [cos, sin]);
            let command = if index == 0 { 'M' } else { 'L' };
            let [x, y] = [x * sides[0], y * sides[1]];
            if !x.is_finite() || !y.is_finite() {
                return None;
            }
            write!(path, "{command}{x:.6} {y:.6} ").ok()?;
        }
        path.push('Z');
        Some(path)
    };
    path().unwrap_or_default()
}

/// Visible cells in row-major order, including the first opaque tile along each ray.
#[doc(hidden)]
pub fn tile_visible_cells(
    cells: TileCells<'_>,
    columns: i64,
    cell_size: [Length; 2],
    source: Point2D,
    radius: Length,
    blocking: TileCells<'_>,
) -> VecModel<i64> {
    let Some(TileVisibility {
        grid,
        occlusion,
        origin,
        sides,
    }) = TileVisibility::new(cells, columns, cell_size, source, radius, blocking)
    else {
        return VecModel::default();
    };
    let count = cells.len();
    let source_cell = origin.map(|value| value.floor() as i64);
    let mut visible = Vec::new();
    for row in occlusion.first[1]..occlusion.first[1] + occlusion.size[1] as i64 {
        for column in occlusion.first[0]..occlusion.first[0] + occlusion.size[0] as i64 {
            let Some(index) = grid
                .index([column as usize, row as usize])
                .filter(|&index| index < count)
            else {
                continue;
            };
            let cell = [column, row];
            let delta = [
                column as f64 + 0.5 - origin[0],
                row as f64 + 0.5 - origin[1],
            ];
            let distance = (delta[0] * sides[0]).hypot(delta[1] * sides[1]);
            if cell == source_cell
                || (distance <= radius.0
                    && occlusion
                        .trace(origin, delta, 1.0)
                        .blocker
                        .is_none_or(|wall| wall == cell))
            {
                visible.push(index as i64);
            }
        }
    }
    visible.into()
}

/// Pack a hidden, remembered, or visible state grid into one RGBA texture.
#[doc(hidden)]
pub fn tile_fog_texture(
    states: TileCells<'_>,
    columns: i64,
    hidden: Color,
    remembered: Color,
) -> TextureData2D {
    let Some(grid) = TileGrid::new(states, columns) else {
        return TextureData2D::default();
    };
    let [width, height] = grid.size();
    if width > MAX_FOG_DIMENSION
        || height > MAX_FOG_DIMENSION
        || width * height > MAX_EXPLORATION_CELLS
    {
        return TextureData2D::default();
    }
    let hidden = hidden.0.to_be_bytes();
    let remembered = remembered.0.to_be_bytes();
    let mut rgba = Vec::with_capacity(width * height * 4);
    for index in 0..width * height {
        rgba.extend_from_slice(&match states.get(index) {
            Some(1) => remembered,
            Some(2) => [0; 4],
            _ => hidden,
        });
    }
    TextureData2D::from_rgba8(width as i64, height as i64, rgba)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(x: f64, y: f64) -> Point2D {
        Point2D::new(Length(x), Length(y))
    }

    #[test]
    fn an_edited_wall_changes_visibility_in_rectangular_tiles() {
        let mut tiles = [0; 25];
        tiles[12] = 1;
        let visibility = |tiles: &[i64]| {
            tile_visibility_path(
                TileCells::Slice(tiles),
                5,
                [Length(20.0), Length(12.0)],
                point(30.0, 30.0),
                Length(80.0),
                TileCells::Slice(&[1]),
            )
        };
        let shadow = visibility(&tiles);
        assert!(crate::canvas_path_contains(
            &shadow,
            point(30.0, 30.0),
            false
        ));
        assert!(!crate::canvas_path_contains(
            &shadow,
            point(70.0, 30.0),
            false
        ));
        assert!(crate::canvas_path_contains(
            &shadow,
            point(70.0, 4.0),
            false
        ));
        tiles[12] = 0;
        assert!(crate::canvas_path_contains(
            &visibility(&tiles),
            point(70.0, 30.0),
            false
        ));
    }

    #[test]
    fn diagonal_walls_close_the_seam_and_an_opaque_origin_is_empty() {
        let tiles = TileCells::Slice(&[-1, 1, 1, -1]);
        let visibility = |origin| {
            tile_visibility_path(
                tiles,
                2,
                [Length(20.0); 2],
                origin,
                Length(64.0),
                TileCells::Slice(&[1]),
            )
        };
        let path = visibility(point(10.0, 10.0));
        assert!(crate::canvas_path_contains(&path, point(12.0, 12.0), false));
        assert!(!crate::canvas_path_contains(
            &path,
            point(30.0, 30.0),
            false
        ));
        assert!(visibility(point(30.0, 10.0)).is_empty());
    }

    #[test]
    fn visible_cells_include_wall_faces_but_omit_the_cells_behind_them() {
        let tiles = TileCells::Slice(&[0, 1, 0, 0, 0, 0, 0, 0]);
        let visible = tile_visible_cells(
            tiles,
            3,
            [Length(20.0); 2],
            point(10.0, 10.0),
            Length(46.0),
            TileCells::Slice(&[1]),
        )
        .snapshot();
        assert_eq!(visible, [0, 1, 3, 6, 7]);

        let diagonal = tile_visible_cells(
            TileCells::Slice(&[-1, 1, 1, 0]),
            2,
            [Length(20.0); 2],
            point(10.0, 10.0),
            Length(64.0),
            TileCells::Slice(&[1]),
        )
        .snapshot();
        assert_eq!(diagonal, [0, 1, 2]);
    }

    #[test]
    fn fog_texture_maps_three_states_and_pads_an_incomplete_row() {
        let fog = tile_fog_texture(
            TileCells::Slice(&[0, 1, 2]),
            2,
            Color(0x07101fee),
            Color(0x12243a88),
        );
        assert_eq!(
            fog.rgba_bytes().snapshot(),
            [7, 16, 31, 238, 18, 36, 58, 136, 0, 0, 0, 0, 7, 16, 31, 238]
        );
    }
}
